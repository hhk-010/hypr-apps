//! rAgents: what every Claude Code session is doing, and how much of the
//! plan's limits is used. Claude Code's hooks and its status line hand their
//! JSON to `rAgents --hook` and `rAgents --status-line`, which pass it to the
//! running copy; that copy marks the session's tmux window, plays a chime and
//! writes the state file Noctalia's bar and rProjects read. It has no window:
//! rProjects lists the sessions under their projects.

mod board;
mod client;
mod config;
mod paths;
mod server;
mod sessions;
mod titles;
mod tmux;

use std::io::Write;
use std::process::ExitCode;

const USAGE: &str = "rAgents: Claude Code's sessions and usage.

  rAgents --hook          a Claude Code hook: the event's JSON on stdin
  rAgents --status-line   in Claude Code's statusLine command: keeps the plan's limits
                          and writes its input back out, for the next command in a pipe
  rAgents --forget KEY    drops a session that is gone without saying so, by its key
                          in the state file (rProjects' x)
  rAgents --serve         the running copy; the first hook starts it
  rAgents --stop          stops the running copy (the next hook starts the new build)

The sessions and the limits are shown in rProjects.
";

fn main() -> ExitCode {
    let argument = std::env::args().nth(1);
    match argument.as_deref() {
        Some("--hook") => {
            // A hook must never get in Claude's way: it says nothing and always succeeds.
            let input = client::read_stdin();
            let input = String::from_utf8_lossy(&input);
            if let Some(message) = client::hook_message(&input, |name| std::env::var(name).ok()) {
                let _ = client::deliver(&paths::socket(), &message);
            }
        }
        Some("--status-line") => {
            let input = client::read_stdin();
            hand_on(&input);
            if let Some(message) = client::usage_message(&input, server::now()) {
                let _ = client::deliver(&paths::socket(), &message);
            }
        }
        Some("--forget") => {
            let Some(key) = std::env::args().nth(2) else {
                eprintln!("rAgents: --forget needs a session's key");
                return ExitCode::from(2);
            };
            if let Err(error) = client::deliver(&paths::socket(), &client::Message::Forget { key }) {
                eprintln!("rAgents: its running copy could not be reached: {error}");
                return ExitCode::FAILURE;
            }
        }
        Some("--serve") => {
            if let Err(problem) = server::serve(&paths::socket(), paths::state_file(), &paths::config_file()) {
                eprintln!("rAgents: {problem}");
                return ExitCode::FAILURE;
            }
        }
        Some("--stop") => {
            if client::send(&paths::socket(), &client::Message::Stop).is_err() {
                println!("rAgents was not running.");
            }
        }
        None | Some("--help" | "-h") => print!("{USAGE}"),
        Some(other) => {
            eprint!("rAgents: unknown option {other}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

/// Writes the status line's input to the next command in the pipe and closes
/// the pipe, so that command can draw the line at once: it reads until the
/// pipe closes, and reaching the running copy can take seconds when one has to
/// be started.
fn hand_on(input: &[u8]) {
    use std::os::fd::{FromRawFd, OwnedFd};
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(input).and_then(|()| stdout.flush());
    // SAFETY: nothing writes to stdout after this, and the lock is held so
    // nothing else can. /dev/null then takes the lowest free number, 1, so no
    // socket opened later lands where stdout was.
    drop(unsafe { OwnedFd::from_raw_fd(1) });
    let _ = std::fs::OpenOptions::new().write(true).open("/dev/null").map(std::mem::forget);
}
