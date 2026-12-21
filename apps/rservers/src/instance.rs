//! One running copy per home. Starting rServers again (a click on the bar's
//! server icons, the app menu) hands the start to the copy already running,
//! through a socket in the runtime folder, and exits: the running copy shows
//! its window through Hyprland, wherever the dotfiles' popup key left it, and
//! asks every server again. This is rTasks' `instance.rs`, with its one call.

use std::path::Path;
use std::thread;
use std::time::Duration;

/// What a later start sends: there is only the one thing to ask.
const SHOW: &[u8] = b"show";
/// How long to wait for a copy that is starting at the same moment.
const TRIES: u32 = 40;
const PAUSE: Duration = Duration::from_millis(50);

pub enum Start {
    /// A running copy took the start: this one exits.
    HandedOver,
    /// This is the running copy; a unit arrives for each later start, once
    /// its window has been shown. Dropping the `Resident` gives up the
    /// socket, so a start after that opens a window of its own.
    Running(resident::Resident, async_channel::Receiver<()>),
    /// No socket could be had: this copy runs on its own.
    Alone,
}

pub fn take_over(socket: &Path) -> Start {
    if resident::send(socket, SHOW).is_ok() {
        return Start::HandedOver;
    }
    match resident::Resident::claim(socket) {
        Ok(Some(mut resident)) => {
            let shown = listen(&mut resident);
            Start::Running(resident, shown)
        }
        // Another copy holds the lock and is about to listen.
        Ok(None) => {
            for _ in 0..TRIES {
                thread::sleep(PAUSE);
                if resident::send(socket, SHOW).is_ok() {
                    return Start::HandedOver;
                }
            }
            Start::Alone
        }
        Err(_) => Start::Alone,
    }
}

/// The window is shown from this thread, which needs nothing from the window:
/// a hidden one gets no frames, so it could not do it itself.
fn listen(resident: &mut resident::Resident) -> async_channel::Receiver<()> {
    let messages = resident.messages(16);
    let (shown, received) = async_channel::unbounded();
    thread::spawn(move || {
        for message in messages {
            if message.trim_ascii() != SHOW {
                continue;
            }
            if let Ok(hyprland) = hyprland::Hyprland::connect() {
                let _ = hyprland.show_window_of(std::process::id());
            }
            if shown.send_blocking(()).is_err() {
                break;
            }
        }
    });
    received
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_start_hands_over_to_the_first() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("rServers.sock");
        let Start::Running(_resident, shown) = take_over(&socket) else { panic!("the first copy did not run") };
        assert!(matches!(take_over(&socket), Start::HandedOver));
        assert!(matches!(take_over(&socket), Start::HandedOver));
        assert_eq!((shown.recv_blocking(), shown.recv_blocking()), (Ok(()), Ok(())));
    }

    #[test]
    fn anything_but_show_is_ignored() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("rServers.sock");
        let Start::Running(_resident, shown) = take_over(&socket) else { panic!("the first copy did not run") };
        resident::send(&socket, b"stop").unwrap();
        resident::send(&socket, b"show\n").unwrap();
        assert_eq!(shown.recv_blocking(), Ok(()));
        assert!(shown.try_recv().is_err());
    }

    #[test]
    fn a_copy_that_gave_up_its_socket_is_not_handed_starts() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("rServers.sock");
        let Start::Running(resident, _shown) = take_over(&socket) else { panic!("the first copy did not run") };
        drop(resident);
        assert!(matches!(take_over(&socket), Start::Running(..)));
    }
}
