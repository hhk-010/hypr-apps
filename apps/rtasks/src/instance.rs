//! One running copy per home. Starting rTasks again (the app menu,
//! rLauncher's `todo` keyword running `rTasks --task <id>`) hands the start to
//! the copy already running, through a socket in the runtime folder, and
//! exits: the running copy shows its window through Hyprland, wherever the
//! dotfiles' popup key left it, and opens the task asked for.
//!
//! `rTasks --add` stays a window of its own each time.

use std::path::Path;

pub use resident::popup::Start;

/// What a later start asks of the running copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Show,
    /// Show, with this task selected.
    Task(String),
}

impl Call {
    pub fn word(&self) -> String {
        match self {
            Call::Show => "show".to_owned(),
            Call::Task(id) => format!("task {id}"),
        }
    }

    pub fn of(message: &[u8]) -> Option<Call> {
        match std::str::from_utf8(message).ok()?.trim() {
            "show" => Some(Call::Show),
            text => text
                .strip_prefix("task ")
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(|id| Call::Task(id.to_owned())),
        }
    }
}

/// The longest call read: a word and a task id.
const LONGEST: u64 = 256;

/// Hands `call` to the running copy, or becomes it (`resident::popup`).
pub fn take_over(socket: &Path, call: &Call) -> Start<Call> {
    resident::popup::take_over(socket, call.word().as_bytes(), LONGEST, Call::of)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_start_hands_its_call_to_the_first() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("rTasks.sock");
        let Start::Running(_resident, calls) = take_over(&socket, &Call::Show) else {
            panic!("the first copy did not run")
        };
        assert!(matches!(take_over(&socket, &Call::Task("8".to_owned())), Start::HandedOver));
        assert!(matches!(take_over(&socket, &Call::Show), Start::HandedOver));
        assert_eq!(calls.recv_blocking().unwrap(), Call::Task("8".to_owned()));
        assert_eq!(calls.recv_blocking().unwrap(), Call::Show);
    }

    #[test]
    fn calls_are_words() {
        for call in [Call::Show, Call::Task("6X7rM8997g3RQmvh".to_owned())] {
            assert_eq!(Call::of(call.word().as_bytes()), Some(call));
        }
        assert_eq!(Call::of(b"task "), None);
        assert_eq!(Call::of(b"open"), None);
    }
}
