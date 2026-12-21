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
pub use linux::{Start, take_over};

#[cfg(target_os = "linux")]
mod linux {
    use std::path::Path;
    use std::thread;
    use std::time::Duration;

    use super::Call;

    /// The longest call read: a word and a task id.
    const LONGEST: u64 = 256;
    /// How long to wait for a copy that is starting at the same moment.
    const TRIES: u32 = 40;
    const PAUSE: Duration = Duration::from_millis(50);

    pub enum Start {
        /// A running copy took the call: this one exits.
        HandedOver,
        /// This is the running copy; later starts' calls arrive here.
        Running(async_channel::Receiver<Call>),
        /// No socket could be had: this copy runs on its own, as on Windows.
        Alone,
    }

    pub fn take_over(socket: &Path, call: &Call) -> Start {
        if resident::send(socket, call.word().as_bytes()).is_ok() {
            return Start::HandedOver;
        }
        match resident::Resident::claim(socket) {
            Ok(Some(resident)) => Start::Running(listen(resident)),
            // Another copy holds the lock and is about to listen.
            Ok(None) => {
                for _ in 0..TRIES {
                    thread::sleep(PAUSE);
                    if resident::send(socket, call.word().as_bytes()).is_ok() {
                        return Start::HandedOver;
                    }
                }
                Start::Alone
            }
            Err(_) => Start::Alone,
        }
    }

    /// The window is shown from this thread, which needs nothing from the
    /// window: a hidden one gets no frames, so it could not do it itself.
    fn listen(mut resident: resident::Resident) -> async_channel::Receiver<Call> {
        let messages = resident.messages(LONGEST);
        let (calls, received) = async_channel::unbounded();
        thread::spawn(move || {
            // Held for as long as the process runs; a socket left by a crash is
            // replaced by the next copy.
            let _resident = resident;
            for message in messages {
                let Some(call) = Call::of(&message) else { continue };
                if let Ok(hyprland) = hyprland::Hyprland::connect() {
                    let _ = hyprland.show_window_of(std::process::id());
                }
                if calls.send_blocking(call).is_err() {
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
        fn a_second_start_hands_its_call_to_the_first() {
            let folder = tempfile::tempdir().unwrap();
            let socket = folder.path().join("rTasks.sock");
            let Start::Running(calls) = take_over(&socket, &Call::Show) else { panic!("the first copy did not run") };
            assert!(matches!(take_over(&socket, &Call::Task("8".to_owned())), Start::HandedOver));
            assert!(matches!(take_over(&socket, &Call::Show), Start::HandedOver));
            assert_eq!(calls.recv_blocking().unwrap(), Call::Task("8".to_owned()));
            assert_eq!(calls.recv_blocking().unwrap(), Call::Show);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_words() {
        for call in [Call::Show, Call::Task("6X7rM8997g3RQmvh".to_owned())] {
            assert_eq!(Call::of(call.word().as_bytes()), Some(call));
        }
        assert_eq!(Call::of(b"task "), None);
        assert_eq!(Call::of(b"open"), None);
    }
}
