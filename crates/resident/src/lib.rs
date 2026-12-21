//! One running copy per user, reached through a Unix socket. A short-lived
//! command sends one message and exits, and nothing comes back, so it is done
//! in a millisecond; the first one to find no copy starts it, so the first use
//! after a login or an update brings it up. A lock beside the socket keeps a
//! second copy from starting while the first is still binding.
//!
//! rAgents, rDictate and rTasks share this. It is Unix only: on other systems the
//! crate is empty, so the workspace still builds for Windows.
#![cfg(unix)]

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

/// How long a command waits for a copy it started to answer.
const START_TRIES: u32 = 40;
const START_PAUSE: Duration = Duration::from_millis(50);

/// Sends one message to the copy listening on `socket`.
pub fn send(socket: &Path, message: &[u8]) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(message)?;
    stream.shutdown(std::net::Shutdown::Write)
}

/// Sends `message`, starting this program with `serve_flag` first if no copy
/// answers.
pub fn deliver(socket: &Path, message: &[u8], serve_flag: &str) -> io::Result<()> {
    if send(socket, message).is_ok() {
        return Ok(());
    }
    start(serve_flag)?;
    let mut last = Err(io::Error::other("the running copy did not answer"));
    for _ in 0..START_TRIES {
        thread::sleep(START_PAUSE);
        last = send(socket, message);
        if last.is_ok() {
            break;
        }
    }
    last
}

/// In a process group of its own, so it outlives the command that started it
/// even when whatever ran that command stops its group.
fn start(serve_flag: &str) -> io::Result<()> {
    Command::new(std::env::current_exe()?)
        .arg(serve_flag)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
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
                for stream in listener.incoming().flatten() {
                    let mut message = Vec::new();
                    if stream.take(longest).read_to_end(&mut message).is_ok() && sender.send(message).is_err() {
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
    fn a_long_message_is_cut_at_the_limit() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        let mut resident = Resident::claim(&socket).unwrap().unwrap();
        let messages = resident.messages(4);
        send(&socket, b"abcdefgh").unwrap();
        assert_eq!(messages.recv().unwrap(), b"abcd");
    }
}
