//! One running copy per home, as rTasks keeps one. Starting rProjects again
//! (the app menu, the launcher, a key that misses the popup) hands the start
//! to the copy already running, through a socket in the runtime folder, and
//! exits: the running copy shows its window through Hyprland, wherever the
//! dotfiles' popup key left it, and reads the projects again.

use std::path::Path;
use std::thread;
use std::time::Duration;

/// The one thing a later start asks.
const SHOW: &[u8] = b"show";
/// The longest message read.
const LONGEST: u64 = 64;
/// How long to wait for a copy that is starting at the same moment.
const TRIES: u32 = 40;
const PAUSE: Duration = Duration::from_millis(50);

pub enum Start {
    /// A running copy took the start: this one exits.
    HandedOver,
    /// This is the running copy; each later start arrives here.
    Running(async_channel::Receiver<()>),
    /// No socket could be had: this copy runs on its own.
    Alone,
}

pub fn take_over(socket: &Path) -> Start {
    if resident::send(socket, SHOW).is_ok() {
        return Start::HandedOver;
    }
    match resident::Resident::claim(socket) {
        Ok(Some(resident)) => Start::Running(listen(resident)),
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
fn listen(mut resident: resident::Resident) -> async_channel::Receiver<()> {
    let messages = resident.messages(LONGEST);
    let (shows, received) = async_channel::unbounded();
    thread::spawn(move || {
        // Held for as long as the process runs; a socket left by a crash is
        // replaced by the next copy.
        let _resident = resident;
        for message in messages {
            if message.trim_ascii() != SHOW {
                continue;
            }
            if let Ok(hyprland) = hyprland::Hyprland::connect() {
                let _ = hyprland.show_window_of(std::process::id());
            }
            if shows.send_blocking(()).is_err() {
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
        let socket = folder.path().join("rProjects.sock");
        let Start::Running(shows) = take_over(&socket) else { panic!("the first copy did not run") };
        assert!(matches!(take_over(&socket), Start::HandedOver));
        assert!(matches!(take_over(&socket), Start::HandedOver));
        assert_eq!((shows.recv_blocking(), shows.recv_blocking()), (Ok(()), Ok(())));
    }
}
