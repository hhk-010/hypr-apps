//! The running copy (`rAgents --serve`): it takes in the messages on the
//! socket one at a time, in the order they came, so a session's hooks are
//! applied in the order Claude sent them. Each change of state sets the tmux
//! mark and plays its chime, and every change is written into the state file.
//!
//! One copy runs per home: a lock beside the socket keeps a second from
//! starting when two hooks find none at once. A copy started while another
//! is stopping waits for it to go and takes over.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::board::{Board, Usage};
use crate::client::{LONGEST, Message};
use crate::config::{self, Config};
use crate::sessions::{Change, Pane, Sessions, State};
use crate::titles::Titles;
use crate::tmux;

/// How often the state file is brought up to date when no message comes: a
/// finished session stops showing as done, a quiet one turns idle.
const TICK: Duration = Duration::from_secs(1);
/// How long a stopping copy waits for the hooks that reached its socket
/// before it went.
const LAST_CALL: Duration = Duration::from_millis(100);
/// How long a copy that finds the lock held waits for it to be let go. A copy
/// that is stopping holds it while it takes in its last hooks, and the hook
/// that started this copy reaches it only if this one then takes over.
const TAKE_OVER: Duration = Duration::from_millis(500);

/// What a change does outside rAgents, apart for the tests.
pub trait Effects {
    fn chime(&mut self, sound: &Path);
    fn mark(&mut self, pane: &Pane, state: Option<State>);
}

/// The real ones: pw-play and tmux.
pub struct System;

impl Effects for System {
    fn chime(&mut self, sound: &Path) {
        let sound = sound.to_owned();
        // On a thread of its own, so a long chime never holds up the next hook.
        thread::spawn(move || {
            let _ = Command::new("pw-play")
                .arg(sound)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
    }

    fn mark(&mut self, pane: &Pane, state: Option<State>) {
        tmux::mark(pane, state);
    }
}

pub struct Server<E> {
    config: Config,
    problem: Option<String>,
    sessions: Sessions,
    usage: Usage,
    titles: Titles,
    effects: E,
    state_file: PathBuf,
    written: String,
}

impl<E: Effects> Server<E> {
    /// Carries on from the state file the last copy wrote, if any.
    pub fn new(state_file: PathBuf, config: Config, problem: Option<String>, effects: E) -> Self {
        let last: Board =
            fs::read_to_string(&state_file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        Self {
            config,
            problem,
            sessions: last.sessions,
            usage: last.usage,
            titles: Titles::default(),
            effects,
            state_file,
            written: String::new(),
        }
    }

    pub fn configure(&mut self, config: Config, problem: Option<String>) {
        self.config = config;
        self.problem = problem;
    }

    /// Takes in one message; false once asked to stop.
    pub fn take(&mut self, message: Message, now: u64) -> bool {
        match message {
            Message::Hook { event, place } => {
                let name = event.transcript_path.as_deref().and_then(|path| self.titles.of(Path::new(path)));
                if let Some(change) = self.sessions.apply(&event, &place, name, now) {
                    self.follow(&change);
                }
            }
            Message::Usage { usage } => {
                if usage.at >= self.usage.at {
                    self.usage = usage;
                }
            }
            Message::Forget { key } => {
                if let Some(change) = self.sessions.forget(&key) {
                    self.follow(&change);
                }
            }
            Message::Stop => return false,
        }
        true
    }

    fn follow(&mut self, change: &Change) {
        if let Some(left) = &change.left {
            self.effects.mark(left, None);
        }
        if change.from == change.to {
            return;
        }
        if let Some(pane) = &change.pane {
            self.effects.mark(pane, change.to);
        }
        let chimes = &self.config.chimes;
        let sound = match change.to {
            Some(State::Done) => Some(chimes.done_file()),
            Some(State::Waiting) => Some(chimes.waiting_file()),
            _ => None,
        };
        if let Some(sound) = sound.filter(|_| chimes.play) {
            self.effects.chime(&sound);
        }
    }

    /// Forgets the sessions gone quiet and writes the state file if what it
    /// says changed.
    pub fn settle(&mut self, now: u64) {
        let after = self.config.sessions.forget_after_hours * 3_600_000;
        for change in self.sessions.forget_quiet(now, after) {
            self.follow(&change);
        }
        let board = Board::of(&self.sessions, &self.usage, self.problem.clone(), now, &self.config.sessions);
        let Ok(text) = serde_json::to_string(&board) else { return };
        if text != self.written && write_atomically(&self.state_file, &text).is_ok() {
            self.written = text;
        }
    }
}

/// Written beside the file and renamed onto it, so the bar never reads half.
fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("json.new");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

/// Runs the copy for this home until `--stop`. Returns at once, with nothing
/// to say, when another copy already runs.
pub fn serve(socket: &Path, state_file: PathBuf, config_file: &Path) -> Result<(), String> {
    let Some(mut resident) = claim(socket)? else {
        return Ok(());
    };
    let (sender, messages) = mpsc::channel();
    let raw = resident.messages(LONGEST);
    thread::spawn(move || {
        for text in raw {
            if let Ok(message) = serde_json::from_slice::<Message>(&text)
                && sender.send(message).is_err()
            {
                break;
            }
        }
    });

    let (config, problem) = config::load(config_file);
    let mut config_changed = modified(config_file);
    let mut server = Server::new(state_file, config, problem, System);
    server.settle(now());
    loop {
        match messages.recv_timeout(TICK) {
            Ok(message) => {
                if !server.take(message, now()) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let changed = modified(config_file);
        if changed != config_changed {
            config_changed = changed;
            let (config, problem) = config::load(config_file);
            server.configure(config, problem);
        }
        server.settle(now());
    }
    // A hook that reached the socket before it went is still taken in, so a
    // session finishing during `--stop` is not left showing as working. The
    // lock is held until then, so a copy started for a later hook waits in
    // `claim` and reads the state file only once this one has written it.
    let _ = fs::remove_file(socket);
    while let Ok(message) = messages.recv_timeout(LAST_CALL) {
        server.take(message, now());
    }
    server.settle(now());
    drop(resident);
    Ok(())
}

/// The lock and the socket, once the lock is free; nothing when another copy
/// keeps it for longer than `TAKE_OVER`, since that one is running.
fn claim(socket: &Path) -> Result<Option<resident::Resident>, String> {
    let started = Instant::now();
    loop {
        match resident::Resident::claim(socket).map_err(|error| format!("{}: {error}", socket.display()))? {
            Some(resident) => return Ok(Some(resident)),
            None if started.elapsed() >= TAKE_OVER => return Ok(None),
            None => thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|metadata| metadata.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Mode;
    use crate::sessions::{HookEvent, Place};

    #[derive(Default)]
    struct Recorded {
        chimes: Vec<String>,
        marks: Vec<(String, Option<State>)>,
    }

    impl Effects for Recorded {
        fn chime(&mut self, sound: &Path) {
            self.chimes.push(sound.file_name().unwrap().to_string_lossy().into_owned());
        }

        fn mark(&mut self, pane: &Pane, state: Option<State>) {
            self.marks.push((pane.pane.clone(), state));
        }
    }

    /// A hook from outside tmux, for a real copy, whose marks would land on
    /// the real tmux.
    fn unplaced(name: &str) -> Message {
        let Message::Hook { event, .. } = hook(name, None) else { unreachable!() };
        Message::Hook { event, place: Place::default() }
    }

    fn hook(name: &str, notification: Option<&str>) -> Message {
        Message::Hook {
            event: Box::new(HookEvent {
                session_id: "s1".to_owned(),
                hook_event_name: name.to_owned(),
                notification_type: notification.map(str::to_owned),
                cwd: Some("/p/personal-apps".to_owned()),
                ..HookEvent::default()
            }),
            place: Place {
                tmux: Some("/tmp/tmux-1000/default,1,0".to_owned()),
                pane: Some("%4".to_owned()),
                project_dir: None,
            },
        }
    }

    fn board(path: &Path) -> Board {
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn a_change_marks_the_pane_and_chimes_once() {
        let folder = tempfile::tempdir().unwrap();
        let mut server = Server::new(folder.path().join("state.json"), Config::default(), None, Recorded::default());
        for message in [
            hook("UserPromptSubmit", None),
            hook("PostToolUse", None),
            hook("Notification", Some("permission_prompt")),
            hook("Notification", Some("permission_prompt")),
            hook("PostToolUse", None),
            hook("Stop", None),
            hook("SessionEnd", None),
        ] {
            assert!(server.take(message, 1));
        }
        assert_eq!(server.effects.chimes, ["claude-waiting.wav", "claude-done.wav"]);
        let marks: Vec<Option<State>> = server.effects.marks.iter().map(|(_, state)| *state).collect();
        assert_eq!(marks, [Some(State::Working), Some(State::Waiting), Some(State::Working), Some(State::Done), None]);
        assert!(server.effects.marks.iter().all(|(pane, _)| pane == "%4"));
    }

    #[test]
    fn chimes_can_be_turned_off() {
        let folder = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.chimes.play = false;
        let mut server = Server::new(folder.path().join("state.json"), config, None, Recorded::default());
        server.take(hook("Stop", None), 1);
        assert!(server.effects.chimes.is_empty());
        assert_eq!(server.effects.marks.len(), 1);
    }

    #[test]
    fn the_state_file_follows_and_a_new_copy_carries_on_from_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state").join("state.json");
        let mut server = Server::new(path.clone(), Config::default(), None, Recorded::default());
        server.take(hook("UserPromptSubmit", None), 1_000);
        let usage = r#"{"rate_limits":{"five_hour":{"used_percentage":12.5,"resets_at":9999999999}}}"#;
        server.take(crate::client::usage_message(usage.as_bytes(), 1_000).unwrap(), 1_000);
        server.settle(2_000);
        let written = board(&path);
        assert_eq!((written.mode, written.rows.len()), (Some(Mode::Working), 1));
        assert_eq!(written.usage.five_hour.unwrap().used_percentage, 12.5);
        drop(server);

        let mut server = Server::new(path.clone(), Config::default(), None, Recorded::default());
        server.take(hook("Stop", None), 3_000);
        assert_eq!(server.effects.chimes, ["claude-done.wav"], "it knew the session was working");
        server.settle(3_000);
        assert_eq!(board(&path).mode, Some(Mode::Done));
        server.settle(60_000);
        assert_eq!(board(&path).mode, Some(Mode::Idle));
    }

    #[test]
    fn the_same_limits_read_again_leave_the_state_file_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state.json");
        let mut server = Server::new(path.clone(), Config::default(), None, Recorded::default());
        let usage = br#"{"rate_limits":{"five_hour":{"used_percentage":12.5,"resets_at":9999999999}}}"#;
        server.take(crate::client::usage_message(usage, 1_000).unwrap(), 1_000);
        server.settle(1_000);
        let first = fs::read_to_string(&path).unwrap();
        server.take(crate::client::usage_message(usage, 1_300).unwrap(), 1_300);
        server.settle(1_300);
        assert_eq!(fs::read_to_string(&path).unwrap(), first);
    }

    #[test]
    fn a_forgotten_session_loses_its_mark() {
        let folder = tempfile::tempdir().unwrap();
        let mut server = Server::new(folder.path().join("state.json"), Config::default(), None, Recorded::default());
        server.take(hook("UserPromptSubmit", None), 1);
        server.take(Message::Forget { key: "s1".to_owned() }, 2);
        server.take(Message::Forget { key: "s1".to_owned() }, 3);
        assert_eq!(server.effects.marks.last(), Some(&("%4".to_owned(), None)));
        assert_eq!(server.effects.marks.len(), 2);
        assert!(!server.take(Message::Stop, 4));
    }

    #[test]
    fn the_running_copy_answers_on_its_socket_and_stops() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("rAgents.sock");
        let state = folder.path().join("state.json");
        let config = folder.path().join("config.toml");
        fs::write(&config, "[chimes]\nplay = false\n").unwrap();
        let running = {
            let (socket, state, config) = (socket.clone(), state.clone(), config.clone());
            thread::spawn(move || serve(&socket, state, &config))
        };
        let mut tries = 0;
        while crate::client::send(&socket, &unplaced("Stop")).is_err() {
            tries += 1;
            assert!(tries < 100, "the copy never answered");
            thread::sleep(Duration::from_millis(20));
        }
        // A second copy finds the lock kept and leaves.
        assert_eq!(serve(&socket, state.clone(), &config), Ok(()));
        crate::client::send(&socket, &Message::Stop).unwrap();
        // One that comes in while the copy stops is taken in all the same.
        let late = crate::client::send(&socket, &unplaced("UserPromptSubmit"));
        running.join().unwrap().unwrap();
        let shown = if late.is_ok() { crate::board::Shown::Working } else { crate::board::Shown::Done };
        assert_eq!(board(&state).rows[0].state, shown);
        assert!(!socket.exists());
    }

    #[test]
    fn a_copy_started_while_another_stops_takes_over_once_it_has_gone() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("rAgents.sock");
        let state = folder.path().join("state.json");
        let config = folder.path().join("config.toml");
        fs::write(&config, "[chimes]\nplay = false\n").unwrap();
        let start = || {
            let (socket, state, config) = (socket.clone(), state.clone(), config.clone());
            thread::spawn(move || serve(&socket, state, &config))
        };
        let first = start();
        let mut tries = 0;
        while crate::client::send(&socket, &unplaced("UserPromptSubmit")).is_err() {
            tries += 1;
            assert!(tries < 100, "the first copy never answered");
            thread::sleep(Duration::from_millis(20));
        }
        // Started for a hook that found no socket while the first was stopping.
        let second = start();
        crate::client::send(&socket, &Message::Stop).unwrap();
        first.join().unwrap().unwrap();
        let mut tries = 0;
        while crate::client::send(&socket, &unplaced("Stop")).is_err() {
            tries += 1;
            assert!(tries < 100, "the second copy never took over");
            thread::sleep(Duration::from_millis(20));
        }
        crate::client::send(&socket, &Message::Stop).unwrap();
        second.join().unwrap().unwrap();
        assert_eq!(board(&state).rows[0].state, crate::board::Shown::Done);
    }
}
