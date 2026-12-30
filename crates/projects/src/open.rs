//! What Enter, `a` and `x` do, run on the pool's action thread because each
//! waits on other programs. Enter opens a project as the dotfiles' leader keys do
//! (`projects.lua`'s `P.open`): go to the Code workspace, run `tmux-project
//! open <session> <folder>`, and then focus the Code window, which hides the
//! popup. A Claude Code session is gone to by choosing its tmux window and
//! pane, then opening that pane's tmux session the same way. `x` has rAgents
//! forget one, as only rAgents' running copy writes its state file.

use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use hyprland::{Hyprland, window_selector};

use crate::config::Open;
use crate::git::within;
use agents::{Pane, Session};

/// A Code window that tmux-project has only just started takes a moment to map.
const TERMINAL_WAIT: Duration = Duration::from_secs(2);

/// How long the open command may take. Every Enter and `a` waits in line on
/// the one action thread, so a tmux-project stuck on a wedged tmux server
/// must not hold the ones after it for good. Its own wait for a new server
/// is fifteen seconds.
const OPEN_LIMIT: Duration = Duration::from_secs(20);

/// How long one tmux call may take, for the same reason.
const TMUX_LIMIT: Duration = Duration::from_secs(5);

/// And rAgents, which may have its running copy to start first.
const FORGET_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// A project's tmux session, by name, in its folder.
    Open { session: String, folder: String },
    /// A Claude Code session's pane.
    GoTo(Session),
    /// A session that ended without saying so, taken off the list.
    Forget(Session),
}

/// Does `act`, and says what was done or what went wrong. `hyprland` is
/// `None` outside Hyprland, where only tmux is asked.
pub fn run(act: &Act, config: &Open, hyprland: Option<&Hyprland>) -> Result<String, String> {
    match act {
        Act::Open { session, folder } => {
            open(session, folder, config, hyprland)?;
            Ok(format!("Opened {session} in tmux"))
        }
        Act::GoTo(agent) => {
            let Some(pane) = &agent.pane else {
                return Err(format!("{} does not run in tmux ({})", agent.name, agent.folder));
            };
            if !tmux(pane, &["select-window", "-t", &pane.pane]) || !tmux(pane, &["select-pane", "-t", &pane.pane]) {
                return Err(format!("tmux has no pane {} for {} any more", pane.pane, agent.name));
            }
            let session = describe(pane, "#{session_name}").unwrap_or_default();
            let folder = describe(pane, "#{pane_current_path}").unwrap_or_else(|| agent.folder.clone());
            open(&session, &folder, config, hyprland)?;
            Ok(format!("Went to {} in tmux session {session}", agent.name))
        }
        Act::Forget(agent) => {
            let program = agents_program();
            forget(&program.to_string_lossy(), &agent.key)
                .map_err(|problem| format!("Could not forget {}: {problem}", agent.name))?;
            Ok(format!("Forgot {}", agent.name))
        }
    }
}

fn open(session: &str, folder: &str, config: &Open, hyprland: Option<&Hyprland>) -> Result<(), String> {
    if let Some(hyprland) = hyprland
        && config.workspace > 0
    {
        let _ = hyprland.dispatch(&format!("hl.dsp.focus({{ workspace = {} }})", config.workspace));
    }
    run_shell(&command(&config.command, session, folder), OPEN_LIMIT)
        .map_err(|problem| format!("Could not open tmux session {session}: {problem}"))?;
    if let Some(hyprland) = hyprland
        && !config.terminal_class.is_empty()
    {
        focus_class(hyprland, &config.terminal_class);
    }
    Ok(())
}

/// rAgents where its install.sh links it. By its whole path, because Hyprland
/// starts rProjects and its PATH need not have `~/.local/bin`.
fn agents_program() -> PathBuf {
    settings::expand("~/.local/bin/rAgents")
}

/// Has `program`, which is rAgents outside the tests, forget the session with
/// this key. The list follows once rAgents has written its state file again.
fn forget(program: &str, key: &str) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(["--forget", key]);
    let finished = within(command, FORGET_LIMIT).map_err(|problem| format!("{program}: {problem}"))?;
    match finished {
        Some(finished) if finished.status.success() => Ok(()),
        Some(finished) => Err(last_words(&finished.said)),
        None => Err(format!("{program} took longer than {} s", FORGET_LIMIT.as_secs())),
    }
}

/// The command with `{session}` and `{folder}` put in, each quoted for the shell.
pub fn command(template: &str, session: &str, folder: &str) -> String {
    template.replace("{session}", &quoted(session)).replace("{folder}", &quoted(folder))
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Runs the command and waits for it: tmux-project only switches a tmux
/// client or starts a terminal, so it is quick, and its error is worth showing.
fn run_shell(command: &str, limit: Duration) -> Result<(), String> {
    let mut shell = Command::new("sh");
    shell.args(["-c", command]);
    let Some(finished) = within(shell, limit)? else {
        return Err(format!("it took longer than {} s", limit.as_secs()));
    };
    if finished.status.success() {
        return Ok(());
    }
    Err(last_words(&finished.said))
}

/// The last line of what a failed command said.
fn last_words(said: &str) -> String {
    said.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("it failed").trim().to_owned()
}

/// Focuses the first window of `class`, waiting a little for one that is
/// still opening.
fn focus_class(hyprland: &Hyprland, class: &str) {
    let started = Instant::now();
    loop {
        let address = hyprland.json("clients").ok().and_then(|clients| address_of(&clients, class));
        if let Some(address) = address {
            let _ = hyprland.dispatch(&format!("hl.dsp.focus({{ window = {} }})", window_selector(&address)));
            return;
        }
        if started.elapsed() >= TERMINAL_WAIT {
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn address_of(clients: &serde_json::Value, class: &str) -> Option<String> {
    let window = clients.as_array()?.iter().find(|client| client["class"].as_str() == Some(class))?;
    Some(window["address"].as_str()?.to_owned())
}

fn tmux(pane: &Pane, arguments: &[&str]) -> bool {
    let mut tmux = Command::new("tmux");
    tmux.args(["-S", &pane.socket]).args(arguments);
    within(tmux, TMUX_LIMIT).is_ok_and(|finished| finished.is_some_and(|finished| finished.status.success()))
}

/// What tmux says of a pane, in `format`, such as `#{session_name}`.
fn describe(pane: &Pane, format: &str) -> Option<String> {
    let mut tmux = Command::new("tmux");
    tmux.args(["-S", &pane.socket, "display-message", "-p", "-t", &pane.pane, format]);
    let finished = within(tmux, TMUX_LIMIT).ok()??;
    let text = finished.printed.trim_end_matches('\n').to_owned();
    (finished.status.success() && !text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use hyprland::fake::FakeHyprland;

    use super::*;
    use agents::Activity;

    /// A stand-in for tmux-project that writes down what it was asked.
    fn stand_in(folder: &Path) -> String {
        let script = folder.join("tmux-project");
        let log = folder.join("asked");
        fs::write(&script, format!("#!/bin/sh\nprintf '%s|' \"$@\" >> '{}'\n", log.display())).unwrap();
        Command::new("chmod").arg("+x").arg(&script).status().unwrap();
        format!("'{}' open {{session}} {{folder}}", script.display())
    }

    fn config(command: String) -> Open {
        Open { command, workspace: 0, terminal_class: String::new() }
    }

    #[test]
    fn the_command_gets_the_session_and_folder_quoted() {
        let command = command("tmux-project open {session} {folder}", "hypr-apps", "/home/me/it's here");
        assert_eq!(command, r"tmux-project open 'hypr-apps' '/home/me/it'\''s here'");
    }

    #[test]
    fn enter_runs_tmux_project_open_with_the_session_and_folder() {
        let folder = tempfile::tempdir().unwrap();
        let act = Act::Open { session: "site_github_io".into(), folder: "/p/site.github.io".into() };
        assert_eq!(run(&act, &config(stand_in(folder.path())), None), Ok("Opened site_github_io in tmux".into()));
        assert_eq!(fs::read_to_string(folder.path().join("asked")).unwrap(), "open|site_github_io|/p/site.github.io|");
    }

    #[test]
    fn a_failing_command_says_its_last_words() {
        let problem = run(
            &Act::Open { session: "s".into(), folder: "/f".into() },
            &config("echo a >&2; echo 'no folder' >&2; exit 1".into()),
            None,
        );
        assert_eq!(problem, Err("Could not open tmux session s: no folder".into()));
    }

    #[test]
    fn an_open_command_past_its_time_is_stopped_and_said_so() {
        let started = Instant::now();
        let problem = run_shell("sleep 5", Duration::from_millis(200));
        assert_eq!(problem, Err("it took longer than 0 s".into()));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn an_open_command_that_leaves_something_holding_its_output_is_not_waited_for_past_its_time() {
        let started = Instant::now();
        let problem = run_shell("sleep 5 & exit 0", Duration::from_millis(200));
        assert_eq!(problem, Err("it took longer than 0 s".into()));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn hyprland_goes_to_the_code_workspace_first_and_focuses_the_terminal_after() {
        let folder = tempfile::tempdir().unwrap();
        let fake = FakeHyprland::start(|request| {
            if request == "j/clients" {
                r#"[{"class": "rProjects", "address": "0x1"}, {"class": "tui.code", "address": "0x2a"}]"#.to_owned()
            } else {
                "ok".to_owned()
            }
        });
        let config = Open { workspace: 1, terminal_class: "tui.code".into(), ..config(stand_in(folder.path())) };
        let act = Act::Open { session: "app".into(), folder: "/p/app".into() };
        run(&act, &config, Some(&fake.hyprland)).unwrap();
        assert_eq!(
            fake.requests(),
            [
                "dispatch hl.dsp.focus({ workspace = 1 })",
                "j/clients",
                "dispatch hl.dsp.focus({ window = 'address:0x2a' })"
            ]
        );
    }

    #[test]
    fn a_session_outside_tmux_cannot_be_gone_to() {
        let agent = Session {
            key: "k".into(),
            name: "notes".into(),
            folder: "/home/me/notes".into(),
            state: Activity::Waiting,
            at: 0,
            prompt: None,
            pane: None,
        };
        let problem = run(&Act::GoTo(agent), &config("true".into()), None).unwrap_err();
        assert_eq!(problem, "notes does not run in tmux (/home/me/notes)");
    }

    #[test]
    fn a_session_is_forgotten_by_its_key_and_a_refusal_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("rAgents");
        let script = |body: &str| {
            fs::write(&program, format!("#!/bin/sh\n{body}\n")).unwrap();
            Command::new("chmod").arg("+x").arg(&program).status().unwrap();
            forget(&program.to_string_lossy(), "it's app-1")
        };
        let asked = folder.path().join("asked");
        assert_eq!(script(&format!("printf '%s|' \"$@\" > '{}'", asked.display())), Ok(()));
        assert_eq!(fs::read_to_string(asked).unwrap(), "--forget|it's app-1|");
        assert_eq!(script("echo 'not running' >&2; exit 1"), Err("not running".into()));
        assert!(forget("/nowhere/rAgents", "k").unwrap_err().starts_with("/nowhere/rAgents: "));
    }

    /// A tmux server of its own, on a socket in a scratch folder.
    #[test]
    #[ignore = "starts a tmux server; needs tmux"]
    fn a_sessions_pane_is_chosen_and_its_tmux_session_opened() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("tmux").to_string_lossy().into_owned();
        let server = |arguments: &[&str]| {
            let output = Command::new("tmux").args(["-S", &socket]).args(arguments).output().unwrap();
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        };
        let start = folder.path().to_string_lossy().into_owned();
        server(&["-f", "/dev/null", "new-session", "-d", "-s", "app", "-c", &start, "-x", "80", "-y", "20"]);
        server(&["new-window", "-t", "app", "-c", &start]);
        server(&["select-window", "-t", "app:0"]);
        let pane = server(&["list-panes", "-t", "app:1", "-F", "#{pane_id}"]);
        let agent = Session {
            key: "app-1".into(),
            name: "app-1".into(),
            folder: start.clone(),
            state: Activity::Waiting,
            at: 0,
            prompt: None,
            pane: Some(Pane { socket: socket.clone(), pane }),
        };
        let note = run(&Act::GoTo(agent), &config(stand_in(folder.path())), None).unwrap();
        assert_eq!(note, "Went to app-1 in tmux session app");
        assert_eq!(server(&["display-message", "-p", "-t", "app", "#{window_index}"]), "1");
        let asked = fs::read_to_string(folder.path().join("asked")).unwrap();
        server(&["kill-server"]);
        assert_eq!(asked, format!("open|app|{}|", fs::canonicalize(&start).unwrap().display()));
    }
}
