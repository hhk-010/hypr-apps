//! rAgents: what every Claude Code session is doing, and how much of the
//! plan's limits is used. Claude Code's hooks and its status line hand their
//! JSON to `rAgents --hook` and `rAgents --status-line`, which pass it to the
//! running copy; that copy marks the session's tmux window, plays a chime and
//! writes the state file Noctalia's bar reads. With no flag, rAgents opens the
//! popup that lists the sessions.

#[cfg(unix)]
mod app;
#[cfg(unix)]
mod board;
#[cfg(unix)]
mod client;
#[cfg(unix)]
mod config;
#[cfg(unix)]
mod footer;
#[cfg(unix)]
mod keys;
#[cfg(unix)]
mod paths;
#[cfg(unix)]
mod server;
#[cfg(unix)]
mod sessions;
#[cfg(unix)]
mod titles;
#[cfg(unix)]
mod tmux;

#[cfg(unix)]
use std::io::Write;
use std::process::ExitCode;

/// The workspace still builds for Windows, for the older apps, so rAgents
/// builds there too, as this.
#[cfg(not(unix))]
fn main() -> ExitCode {
    eprintln!("rAgents runs on Linux only.");
    ExitCode::FAILURE
}

#[cfg(unix)]
const USAGE: &str = "rAgents: Claude Code's sessions and usage.

  rAgents                 the popup that lists the sessions
  rAgents --hook          a Claude Code hook: the event's JSON on stdin
  rAgents --status-line   in Claude Code's statusLine command: keeps the plan's limits
                          and writes its input back out, for the next command in a pipe
  rAgents --serve         the running copy; the first hook starts it
  rAgents --stop          stops the running copy (the next hook starts the new build)
";

#[cfg(unix)]
fn main() -> ExitCode {
    let argument = std::env::args().nth(1);
    match argument.as_deref() {
        None => popup(),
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
        Some("--help" | "-h") => print!("{USAGE}"),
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
#[cfg(unix)]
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

#[cfg(unix)]
fn popup() {
    let (config, problem) = config::load(&paths::config_file());
    viewer::run("rAgents", [900.0, 560.0], move |_| {
        Box::new(app::Popup::new(config, problem, paths::state_file(), paths::socket()))
    });
}
