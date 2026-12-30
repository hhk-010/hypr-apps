//! The built program in a terminal of the test's own: what it draws, that the
//! keys reach it, and that the terminal is left as it was. Its `PATH` is an
//! empty folder but for git, so it can reach no secret, no server and no tmux.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{LocalModes, Winsize, tcgetattr, tcsetwinsize};
use tempfile::TempDir;

const TAKEN: &str = "\x1b[?1049h";
const GIVEN_BACK: &str = "\x1b[?1049l";

struct Terminal {
    ours: File,
    theirs: File,
    said: Receiver<Vec<u8>>,
    seen: String,
    program: Child,
    _home: TempDir,
}

impl Terminal {
    fn start(config: &str) -> Terminal {
        Terminal::start_with(config, None)
    }

    fn start_with(config: &str, saved_tasks: Option<&str>) -> Terminal {
        let ours = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&ours).unwrap();
        unlockpt(&ours).unwrap();
        let name = ptsname(&ours, Vec::new()).unwrap().into_string().unwrap();
        let theirs = File::options().read(true).write(true).open(name).unwrap();
        tcsetwinsize(&theirs, Winsize { ws_row: 30, ws_col: 90, ws_xpixel: 0, ws_ypixel: 0 }).unwrap();

        let home = TempDir::new().unwrap();
        let folder = |name: &str| {
            let path = home.path().join(name);
            fs::create_dir_all(&path).unwrap();
            path
        };
        fs::write(folder("today").join("config.toml"), config).unwrap();
        if let Some(saved) = saved_tasks {
            fs::write(folder("today").join("tasks.json"), saved).unwrap();
        }
        projects::git::testing::init(&folder("projects").join("garden"));
        let roots = format!("[projects]\nroots = [\"{}\"]\n", home.path().join("projects").display());
        fs::write(folder("rprojects").join("config.toml"), roots).unwrap();
        let git = Command::new("sh").args(["-c", "command -v git"]).output().unwrap();
        let git = String::from_utf8(git.stdout).unwrap();
        std::os::unix::fs::symlink(git.trim(), folder("bin").join("git")).unwrap();

        let program = Command::new(env!("CARGO_BIN_EXE_rToday"))
            .env_clear()
            .env("TERM", "xterm-256color")
            .env("PATH", home.path().join("bin"))
            .env("HOME", home.path())
            .env("RTODAY_HOME", home.path().join("today"))
            .env("RPROJECTS_HOME", home.path().join("rprojects"))
            .env("RSERVERS_HOME", folder("rservers"))
            .env("RAGENTS_HOME", folder("ragents"))
            .stdin(theirs.try_clone().unwrap())
            .stdout(theirs.try_clone().unwrap())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        let ours = File::from(ours);
        let mut reading = ours.try_clone().unwrap();
        let (say, said) = channel();
        thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(length) = reading.read(&mut bytes) {
                if say.send(bytes[..length].to_vec()).is_err() {
                    break;
                }
            }
        });
        Terminal { ours, theirs, said, seen: String::new(), program, _home: home }
    }

    fn type_in(&mut self, bytes: &[u8]) {
        self.ours.write_all(bytes).unwrap();
    }

    /// Reads on until `text` has been seen, and drops all up to it.
    fn wait_for(&mut self, text: &str) {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(at) = self.seen.find(text) {
                self.seen.drain(..at + text.len());
                return;
            }
            let left = until.saturating_duration_since(Instant::now());
            let said = self.said.recv_timeout(left).unwrap_or_else(|_| panic!("{text:?} never came: {:?}", self.seen));
            self.seen.push_str(&String::from_utf8_lossy(&said));
        }
    }

    /// It ended well, and the terminal is as it was.
    fn check_the_end(mut self) {
        self.wait_for(GIVEN_BACK);
        assert!(self.program.wait().unwrap().success());
        let modes = tcgetattr(&self.theirs).unwrap().local_modes;
        assert!(modes.contains(LocalModes::ICANON | LocalModes::ECHO | LocalModes::ISIG));
    }
}

/// A test that failed leaves no copy running.
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

#[test]
fn a_project_is_found_the_keys_work_and_q_puts_the_terminal_back() {
    let mut terminal = Terminal::start("");
    terminal.wait_for(TAKEN);
    terminal.wait_for("garden");
    terminal.type_in(b"?");
    // One word: only the cells that changed are sent, so blanks may be left out.
    terminal.wait_for("everything");
    // Escape closes the help only, and a second key the program.
    terminal.type_in(b"\x1b");
    thread::sleep(Duration::from_millis(200));
    assert!(terminal.program.try_wait().unwrap().is_none());
    terminal.type_in(b"q");
    terminal.check_the_end();
}

#[test]
fn without_the_token_the_tasks_say_why_and_the_saved_ones_stay() {
    let saved = r#"{"tasks": [{"id": "1", "content": "Water the plants", "project_id": "p",
        "due": {"date": "2020-01-01"}}], "projects": {"p": "Home"}}"#;
    let mut terminal = Terminal::start_with("", Some(saved));
    terminal.wait_for("Water the plants");
    terminal.wait_for("isn't installed");
    terminal.type_in(b"r");
    terminal.wait_for("Asking");
    terminal.type_in(b"q");
    terminal.check_the_end();
}

#[test]
fn a_mistake_in_the_config_is_said() {
    let mut terminal = Terminal::start("[refresh]\nsecond = 5\n");
    terminal.wait_for("config.toml: line 2");
    terminal.type_in(b"q");
    terminal.check_the_end();
}

#[test]
fn a_kill_puts_the_terminal_back() {
    let mut terminal = Terminal::start("");
    terminal.wait_for(TAKEN);
    terminal.wait_for("Projects");
    kill_process(Pid::from_child(&terminal.program), Signal::TERM).unwrap();
    terminal.check_the_end();
}

#[test]
fn without_a_terminal_it_says_so() {
    let run = Command::new(env!("CARGO_BIN_EXE_rToday")).stdin(Stdio::null()).output().unwrap();
    assert!(!run.status.success());
    assert!(String::from_utf8_lossy(&run.stderr).contains("needs a terminal"));
}
