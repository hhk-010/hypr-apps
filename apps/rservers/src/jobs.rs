//! The commands rServers runs: media-stack's start, stop, restart and check for
//! the download stack, and Moonshine's unit through systemctl. Which one a
//! key means depends on the row it is pressed on. Moonshine's is a system
//! service, so polkit's dialog asks for the password. Tailscale and Jellyfin are
//! system services too, but stay up: they are left to a terminal.

use std::path::{Path, PathBuf};

use servers::board::Server;
use servers::config::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Start,
    Stop,
    Restart,
    /// media-stack check: traffic leaves through the VPN, and nowhere while
    /// the tunnel is down.
    Check,
}

impl Verb {
    fn word(self) -> &'static str {
        match self {
            Verb::Start => "start",
            Verb::Stop => "stop",
            Verb::Restart => "restart",
            Verb::Check => "check",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// What the status line calls it while it runs, such as `media-stack check`.
    pub label: String,
    pub program: PathBuf,
    pub arguments: Vec<String>,
}

/// The command `verb` means on `server`'s row, or why there is none.
pub fn job(verb: Verb, server: Server, config: &Config, home: &Path) -> Result<Job, String> {
    if verb == Verb::Check || server.in_stack() {
        return Ok(Job {
            label: format!("media-stack {}", verb.word()),
            program: settings::expand_in(&config.stack.command, home),
            arguments: vec![verb.word().to_owned()],
        });
    }
    match server {
        Server::Moonshine => Ok(Job {
            label: format!("Moonshine {}", verb.word()),
            program: "systemctl".into(),
            arguments: vec![verb.word().into(), config.moonshine.unit_name()],
        }),
        _ => Err(format!("{} is a system service: sudo systemctl {} it in a terminal", server.name(), verb.word())),
    }
}

/// A line as a person reads it: without the colours media-stack prints, and
/// without the space around it.
pub fn plain(line: &str) -> String {
    let mut text = String::with_capacity(line.len());
    let mut characters = line.chars();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' {
            // ESC [ parameters, ended by a letter.
            if characters.next() == Some('[') {
                for ended in characters.by_ref() {
                    if ended.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else if character == '\r' {
            text.clear();
        } else if !character.is_control() {
            text.push(character);
        }
    }
    text.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stacks_rows_run_media_stack() {
        let job = job(Verb::Restart, Server::Sonarr, &Config::default(), Path::new("/home/me")).unwrap();
        assert_eq!(job.label, "media-stack restart");
        assert_eq!(job.program, Path::new("/home/me/.local/bin/media-stack"));
        assert_eq!(job.arguments, ["restart"]);
    }

    #[test]
    fn check_is_media_stacks_on_any_row() {
        let job = job(Verb::Check, Server::Tailscale, &Config::default(), Path::new("/home/me")).unwrap();
        assert_eq!((job.label.as_str(), job.arguments.clone()), ("media-stack check", vec!["check".to_owned()]));
    }

    #[test]
    fn moonshines_row_runs_its_system_unit() {
        let job = job(Verb::Stop, Server::Moonshine, &Config::default(), Path::new("/home/me")).unwrap();
        assert_eq!(job.program, Path::new("systemctl"));
        assert_eq!(job.arguments, ["stop", &Config::default().moonshine.unit_name()]);
    }

    #[test]
    fn system_services_are_left_to_a_terminal() {
        let refused = job(Verb::Start, Server::Jellyfin, &Config::default(), Path::new("/home/me")).unwrap_err();
        assert!(refused.contains("sudo systemctl start"));
    }

    #[test]
    fn colours_and_carriage_returns_are_left_out() {
        assert_eq!(plain("\u{1b}[1;32mok\u{1b}[0m forwarded port 51413\n"), "ok forwarded port 51413");
        assert_eq!(plain("Pulling 10%\rPulling 90%"), "Pulling 90%");
        assert_eq!(plain("   "), "");
    }
}
