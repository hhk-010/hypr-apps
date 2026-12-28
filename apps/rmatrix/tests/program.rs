//! The built program in a terminal of the test's own, which answers it as a
//! real one would and looks at what is left behind.

use std::fs::File;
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
const ANSWERS: &[u8] =
    b"\x1b]4;2;rgb:c8c8/6464/0000\x1b\\\x1b]10;rgb:ffff/ffff/ffff\x1b\\\x1b]11;rgb:0000/0000/0000\x1b\\\x1b[?62c";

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
        let ours = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&ours).unwrap();
        unlockpt(&ours).unwrap();
        let name = ptsname(&ours, Vec::new()).unwrap().into_string().unwrap();
        let theirs = File::options().read(true).write(true).open(name).unwrap();
        tcsetwinsize(&theirs, Winsize { ws_row: 20, ws_col: 50, ws_xpixel: 0, ws_ypixel: 0 }).unwrap();

        let home = TempDir::new().unwrap();
        std::fs::write(home.path().join("config.toml"), config).unwrap();
        let program = Command::new(env!("CARGO_BIN_EXE_rMatrix"))
            .env("RMATRIX_HOME", home.path())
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
        let until = Instant::now() + Duration::from_secs(10);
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

#[test]
fn it_rains_in_the_terminals_green_until_q() {
    let mut terminal = Terminal::start("[rain]\nspeed = 10\ndensity = 10\ncharacters = \"custom\"\ncustom = \"Z\"");
    terminal.wait_for(TAKEN);
    terminal.wait_for("\x1b[c");
    terminal.type_in(ANSWERS);
    // The answer's green over its black, partly faded, on the only character there is.
    terminal.wait_for("\x1b[0;38;2;184;92;0m");
    terminal.wait_for("Z");
    terminal.type_in(b"k");
    terminal.wait_for("speed 10");
    terminal.type_in(b"q");
    terminal.check_the_end();
}

#[test]
fn a_kill_puts_the_terminal_back() {
    let mut terminal = Terminal::start("");
    terminal.wait_for("\x1b[c");
    terminal.type_in(ANSWERS);
    kill_process(Pid::from_child(&terminal.program), Signal::TERM).unwrap();
    terminal.check_the_end();
}

#[test]
fn a_terminal_that_answers_nothing_still_gets_the_films_green() {
    let mut terminal = Terminal::start("[rain]\nspeed = 10");
    terminal.wait_for("\x1b[0;38;2;0;235;60m");
    terminal.type_in(b"\x1b");
    terminal.check_the_end();
}

#[test]
fn a_mistake_in_the_config_is_said_on_screen() {
    let mut terminal = Terminal::start("[rain]\nspeed = 50");
    terminal.wait_for("speed is from 1 to 10");
    terminal.type_in(b"\x03");
    terminal.check_the_end();
}

#[test]
fn without_a_terminal_it_says_so() {
    let home = TempDir::new().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rMatrix"))
        .env("RMATRIX_HOME", home.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("needs a terminal"));
}
