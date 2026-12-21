//! Messages from the background threads to the window, and the handle the
//! threads use to send them.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use crate::icons::IconPixels;
use crate::item::Item;
use crate::system_theme::SystemTheme;

/// Which of the two views the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Launcher,
    Clipboard,
}

impl Mode {
    pub const ALL: [Self; 2] = [Self::Launcher, Self::Clipboard];

    /// The number that stands for this mode in hotkey ids and messages.
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.index() == index)
    }

    pub fn other(self) -> Self {
        match self {
            Self::Launcher => Self::Clipboard,
            Self::Clipboard => Self::Launcher,
        }
    }
}

pub enum UiEvent {
    /// Show `mode`, or hide the window if it already shows it.
    /// `previous_window` had the focus when this was asked for.
    Toggle {
        mode: Mode,
        previous_window: isize,
    },
    Quit,
    /// Replaces any earlier hotkey problems; empty when all hotkeys work.
    HotkeyProblems(Vec<String>),
    Apps(Vec<Item>),
    Files(Vec<Item>),
    ClipboardChanged,
    /// The system's colours, read again as the window opens.
    SystemTheme(Option<SystemTheme>),
    /// What a list keyword's command printed, or why it printed nothing;
    /// `listing` tells it from an older list.
    Listed {
        listing: u64,
        lines: Result<Vec<String>, String>,
    },
    /// What a hand keyword's command made of `text`: the last line it
    /// printed, or why it failed.
    HandedOver {
        text: String,
        outcome: Result<String, String>,
    },
    /// What the Bitwarden and Todoist thread answered.
    Accounts(crate::accounts::Reply),
    /// `pixels` is `None` when the shell has no icon for `key`.
    Icon {
        key: String,
        pixels: Option<IconPixels>,
    },
}

/// Sends an event and wakes the window so it is handled at once, even while
/// the window is hidden.
#[derive(Clone)]
pub struct UiSender {
    sender: Sender<UiEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl UiSender {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> (Self, Receiver<UiEvent>) {
        let (sender, receiver) = channel();
        (Self { sender, wake: Arc::new(wake) }, receiver)
    }

    /// The window is gone once sending fails, so the error means nothing.
    pub fn send(&self, event: UiEvent) {
        if self.sender.send(event).is_ok() {
            (self.wake)();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn modes_round_trip_through_their_index() {
        for mode in Mode::ALL {
            assert_eq!(Mode::from_index(mode.index()), Some(mode));
        }
        assert_eq!(Mode::from_index(7), None);
    }

    #[test]
    fn other_mode_flips_back_and_forth() {
        assert_eq!(Mode::Launcher.other(), Mode::Clipboard);
        assert_eq!(Mode::Launcher.other().other(), Mode::Launcher);
    }

    #[test]
    fn sending_delivers_the_event_and_wakes_the_window() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&wakes);
        let (sender, receiver) = UiSender::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        sender.clone().send(UiEvent::Quit);
        assert!(matches!(receiver.try_recv(), Ok(UiEvent::Quit)));
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn sending_after_the_window_is_gone_does_nothing() {
        let (sender, receiver) = UiSender::new(|| panic!("nothing left to wake"));
        drop(receiver);
        sender.send(UiEvent::Quit);
    }
}
