//! One running copy per user, reached through a Unix socket. A short-lived
//! command sends one message and exits, and nothing comes back, so it is done
//! in a millisecond; the first one to find no copy starts it, so the first use
//! after a login or an update brings it up. A lock beside the socket keeps a
//! second copy from starting while the first is still binding.
//!
//! A popup is not started by a command that sends: a second start of it is the
//! user asking for the window again. `take_over` is that start, and
//! `popup::take_over` (feature `popup`) adds the window's side, shown through
//! Hyprland.
//!
//! rAgents, rDictate, rTasks, rServers, rProjects, rKeys and rWalls share this
//! (`grep -l resident apps/*/Cargo.toml` lists them), so a change here needs all
//! their tests. It is Unix only: on other systems the crate is empty, so the
//! workspace still builds for Windows.
#![cfg(unix)]

#[cfg(feature = "popup")]
pub mod popup;

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

/// How long a command waits for a copy it started to answer.
const START_TRIES: u32 = 40;
const START_PAUSE: Duration = Duration::from_millis(50);
/// How long the running copy waits for a sender to finish its message: they
/// write it at once, so one that takes longer has stalled (stopped with
/// Ctrl+Z, say) and must not keep everyone after it waiting.
const READ_TIMEOUT: Duration = Duration::from_secs(1);
/// The pause after a failed accept, which may fail again at once (too many
/// open files) and would otherwise spin.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

/// Sends one message to the copy listening on `socket`.
pub fn send(socket: &Path, message: &[u8]) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(message)?;
    stream.shutdown(std::net::Shutdown::Write)
}

/// Sends `message`, starting this program with `serve_flag` first if no copy
/// answers.
pub fn deliver(socket: &Path, message: &[u8], serve_flag: &str) -> io::Result<()> {
    deliver_starting(socket, message, || start(serve_flag))
}

/// `deliver`, with the copy started by `start`. A copy that fails (it cannot
/// bind the socket, say) ends the wait at once rather than after every try,
/// since otherwise each hook or key press would sit out the whole wait. One
/// that ends well found another copy starting, so that one is waited for.
fn deliver_starting(socket: &Path, message: &[u8], start: impl FnOnce() -> io::Result<Child>) -> io::Result<()> {
    if send(socket, message).is_ok() {
        return Ok(());
    }
    let mut copy = Some(start()?);
    let mut last = Err(io::Error::other("the running copy did not answer"));
    for _ in 0..START_TRIES {
        thread::sleep(START_PAUSE);
        last = send(socket, message);
        if last.is_ok() {
            break;
        }
        if let Some(status) = copy.as_mut().map(Child::try_wait).transpose()?.flatten() {
            if !status.success() {
                return Err(io::Error::other(format!("the running copy could not start ({status})")));
            }
            copy = None;
        }
    }
    last
}

/// In a process group of its own, so it outlives the command that started it
/// even when whatever ran that command stops its group. It runs in `/`, so a
/// home given as a relative path must be made absolute before it gets here.
fn start(serve_flag: &str) -> io::Result<Child> {
    Command::new(std::env::current_exe()?)
        .arg(serve_flag)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
}

/// What a start that would be the running copy found.
pub enum Claim {
    /// A running copy took the message: this one exits.
    HandedOver,
    /// This is the running copy now; later starts' messages arrive here.
    Claimed(Resident),
    /// No socket could be had: this copy runs on its own.
    Alone,
}

/// Hands `message` to the copy running on `socket`, or becomes that copy.
/// When another copy holds the lock but is not listening yet (both were
/// started at once), the message is sent again until it is, for as long as a
/// starting copy is waited for; and the lock is tried again each time, since
/// a copy that ends before it binds lets go of it, and this one should then
/// run in its place rather than alone.
pub fn take_over(socket: &Path, message: &[u8]) -> Claim {
    if send(socket, message).is_ok() {
        return Claim::HandedOver;
    }
    for _ in 0..START_TRIES {
        match Resident::claim(socket) {
            Ok(Some(resident)) => return Claim::Claimed(resident),
            Ok(None) => {}
            Err(_) => return Claim::Alone,
        }
        thread::sleep(START_PAUSE);
        if send(socket, message).is_ok() {
            return Claim::HandedOver;
        }
    }
    Claim::Alone
}

/// The running copy's end: the lock and the socket. Dropping it removes the
/// socket, then frees the lock.
pub struct Resident {
    socket: PathBuf,
    listener: Option<UnixListener>,
    _lock: File,
}

impl Resident {
    /// Takes the lock and binds the socket, readable by this user only.
    /// `None` means another copy holds the lock, so this one should exit.
    pub fn claim(socket: &Path) -> io::Result<Option<Resident>> {
        if let Some(folder) = socket.parent() {
            fs::create_dir_all(folder)?;
        }
        let lock = File::create(socket.with_extension("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Ok(None),
            Err(fs::TryLockError::Error(error)) => return Err(error),
        }
        // Held, so no copy is listening: a socket left here is a crashed one's.
        match fs::remove_file(socket) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let listener = UnixListener::bind(socket)
            .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", socket.display())))?;
        let _ = fs::set_permissions(socket, fs::Permissions::from_mode(0o600));
        Ok(Some(Resident { socket: socket.to_owned(), listener: Some(listener), _lock: lock }))
    }

    /// The messages as they arrive, each read whole up to `longest` bytes, on
    /// a thread of their own. Call once.
    pub fn messages(&mut self, longest: u64) -> Receiver<Vec<u8>> {
        let (sender, messages) = mpsc::channel();
        if let Some(listener) = self.listener.take() {
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else {
                        thread::sleep(ACCEPT_PAUSE);
                        continue;
                    };
                    let mut message = Vec::new();
                    let read = stream
                        .set_read_timeout(Some(READ_TIMEOUT))
                        .and_then(|()| stream.take(longest).read_to_end(&mut message));
                    if read.is_ok() && sender.send(message).is_err() {
                        break;
                    }
                }
            });
        }
        messages
    }
}

impl Drop for Resident {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_arrives_whole() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        let mut resident = Resident::claim(&socket).unwrap().unwrap();
        let messages = resident.messages(1 << 10);
        send(&socket, b"{\"kind\":\"stop\"}").unwrap();
        send(&socket, b"second").unwrap();
        assert_eq!(messages.recv().unwrap(), b"{\"kind\":\"stop\"}");
        assert_eq!(messages.recv().unwrap(), b"second");
    }

    #[test]
    fn a_second_copy_finds_the_lock_taken() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        let first = Resident::claim(&socket).unwrap();
        assert!(first.is_some());
        assert!(Resident::claim(&socket).unwrap().is_none());
        drop(first);
        assert!(!socket.exists());
        assert!(Resident::claim(&socket).unwrap().is_some());
    }

    #[test]
    fn a_crashed_copys_socket_is_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        drop(UnixListener::bind(&socket).unwrap());
        assert!(send(&socket, b"x").is_err());
        let mut resident = Resident::claim(&socket).unwrap().unwrap();
        let messages = resident.messages(16);
        send(&socket, b"x").unwrap();
        assert_eq!(messages.recv().unwrap(), b"x");
    }

    #[test]
    fn a_sender_that_stalls_does_not_hold_up_the_next() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        let mut resident = Resident::claim(&socket).unwrap().unwrap();
        let messages = resident.messages(16);
        let stalled = UnixStream::connect(&socket).unwrap();
        send(&socket, b"next").unwrap();
        assert_eq!(messages.recv_timeout(READ_TIMEOUT * 5).unwrap(), b"next");
        drop(stalled);
    }

    #[test]
    fn a_copy_that_cannot_start_ends_the_wait_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        let started = std::time::Instant::now();
        let delivered = deliver_starting(&socket, b"x", || Command::new("false").spawn());
        assert!(delivered.is_err());
        assert!(started.elapsed() < START_PAUSE * START_TRIES / 2, "waited {:?}", started.elapsed());
    }

    #[test]
    fn a_second_start_hands_its_message_to_the_first() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        let Claim::Claimed(mut resident) = take_over(&socket, b"show") else { panic!("the first copy did not run") };
        let messages = resident.messages(16);
        assert!(matches!(take_over(&socket, b"task 8"), Claim::HandedOver));
        assert_eq!(messages.recv().unwrap(), b"task 8");
        drop(resident);
        assert!(matches!(take_over(&socket, b"show"), Claim::Claimed(_)));
    }

    #[test]
    fn a_copy_that_ends_before_binding_leaves_the_socket_to_the_next() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        // Held as a copy holds it between taking the lock and binding.
        let starting = File::create(socket.with_extension("lock")).unwrap();
        starting.try_lock().unwrap();
        let next = thread::spawn({
            let socket = socket.clone();
            move || take_over(&socket, b"show")
        });
        thread::sleep(START_PAUSE * 3);
        drop(starting);
        assert!(matches!(next.join().unwrap(), Claim::Claimed(_)));
    }

    #[test]
    fn a_long_message_is_cut_at_the_limit() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        let mut resident = Resident::claim(&socket).unwrap().unwrap();
        let messages = resident.messages(4);
        send(&socket, b"abcdefgh").unwrap();
        assert_eq!(messages.recv().unwrap(), b"abcd");
    }
}
