//! One running copy per home, on Linux. Starting rTasks again (the app menu,
//! rLauncher's `todo` keyword running `rTasks --task <id>`) hands the start to
//! the copy already running, through a socket in the runtime folder, and
//! exits: the running copy shows its window through Hyprland, wherever the
//! dotfiles' popup key left it, and opens the task asked for.
//!
//! `rTasks --add` stays a window of its own each time. Windows keeps one
//! process per start, as before.

/// What a later start asks of the running copy. Windows has no running copy
/// to ask, so there it is never made.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum Call {
    Show,
    /// Show, with this task selected.
    Task(String),
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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

#[cfg(target_os = "linux")]
pub use resident::popup::Start;

/// The longest call read: a word and a task id.
#[cfg(target_os = "linux")]
const LONGEST: u64 = 256;

/// Hands `call` to the running copy, or becomes it (`resident::popup`).
#[cfg(target_os = "linux")]
pub fn take_over(socket: &std::path::Path, call: &Call) -> Start<Call> {
    resident::popup::take_over(socket, call.word().as_bytes(), LONGEST, Call::of)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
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
