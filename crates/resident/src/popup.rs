//! A popup's one running copy per home. Starting it again (the app menu, the
//! launcher, a click on the bar) hands the start to the copy already running
//! and exits: the running copy shows its window through Hyprland, wherever the
//! dotfiles' popup key left it, and tells the window, which may read again
//! what it shows.

use std::path::Path;
use std::thread;

use crate::{Claim, Resident};

pub enum Start<T> {
    /// A running copy took the start: this one exits.
    HandedOver,
    /// This is the running copy; what each later start asked arrives on the
    /// channel once its window has been shown. Dropping the `Resident` gives
    /// up the socket, so a start after that opens a window of its own: keep
    /// it for as long as the window is open.
    Running(Resident, async_channel::Receiver<T>),
    /// No socket could be had: this copy runs on its own.
    Alone,
}

/// Sends `message` to the running copy, or becomes it. In the running copy,
/// each message up to `longest` bytes that `read` makes sense of shows the
/// window and arrives on the channel; any other is dropped.
pub fn take_over<T: Send + 'static>(
    socket: &Path,
    message: &[u8],
    longest: u64,
    read: fn(&[u8]) -> Option<T>,
) -> Start<T> {
    match crate::take_over(socket, message) {
        Claim::HandedOver => Start::HandedOver,
        Claim::Claimed(mut resident) => {
            let received = listen(&mut resident, longest, read);
            Start::Running(resident, received)
        }
        Claim::Alone => Start::Alone,
    }
}

/// The window is shown from this thread, which needs nothing from the window:
/// a hidden one gets no frames, so it could not do it itself.
fn listen<T: Send + 'static>(
    resident: &mut Resident,
    longest: u64,
    read: fn(&[u8]) -> Option<T>,
) -> async_channel::Receiver<T> {
    let messages = resident.messages(longest);
    let (sender, received) = async_channel::unbounded();
    thread::spawn(move || {
        for message in messages {
            let Some(asked) = read(&message) else { continue };
            if let Ok(hyprland) = hyprland::Hyprland::connect() {
                let _ = hyprland.show_window_of(std::process::id());
            }
            if sender.send_blocking(asked).is_err() {
                break;
            }
        }
    });
    received
}

/// The message most popups send: only "show", and nothing else to ask.
pub fn show(message: &[u8]) -> Option<()> {
    (message.trim_ascii() == b"show").then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_start_hands_over_to_the_first() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        let Start::Running(_resident, shown) = take_over(&socket, b"show", 16, show) else {
            panic!("the first copy did not run")
        };
        assert!(matches!(take_over(&socket, b"show", 16, show), Start::HandedOver));
        assert!(matches!(take_over(&socket, b"show", 16, show), Start::HandedOver));
        assert_eq!((shown.recv_blocking(), shown.recv_blocking()), (Ok(()), Ok(())));
    }

    #[test]
    fn a_message_it_cannot_read_is_dropped() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        let Start::Running(_resident, shown) = take_over(&socket, b"show", 16, show) else {
            panic!("the first copy did not run")
        };
        crate::send(&socket, b"stop").unwrap();
        crate::send(&socket, b"show\n").unwrap();
        assert_eq!(shown.recv_blocking(), Ok(()));
        assert!(shown.try_recv().is_err());
    }

    #[test]
    fn a_copy_that_gave_up_its_socket_is_not_handed_starts() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("app.sock");
        let Start::Running(resident, _shown) = take_over(&socket, b"show", 16, show) else {
            panic!("the first copy did not run")
        };
        drop(resident);
        assert!(matches!(take_over(&socket, b"show", 16, show), Start::Running(..)));
    }
}
