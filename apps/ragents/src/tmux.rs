//! The mark tmux shows on a Claude window (`@claude`, read by
//! `window-status-format` in `~/.tmux.conf`): each pane keeps its own Claude's
//! state in `@claude_pane`, and the window shows the most urgent of its panes,
//! since a project's two Claudes can share one window.
//!
//! Every call names the tmux server's socket, from the hook's `$TMUX`, so the
//! running copy reaches the server the session runs in.

use std::process::{Command, Stdio};

use crate::sessions::{Pane, State};

/// The mark for `state`, `None` to clear it.
pub fn mark(pane: &Pane, state: Option<State>) {
    let (target, socket) = (pane.pane.as_str(), pane.socket.as_str());
    match state {
        Some(state) => run(socket, &["set", "-p", "-t", target, "@claude_pane", state.name()]),
        None => run(socket, &["set", "-pu", "-t", target, "@claude_pane"]),
    };
    let marks = output(socket, &["list-panes", "-t", target, "-F", "#{@claude_pane}"]).unwrap_or_default();
    match window_mark(&marks) {
        Some(mark) => run(socket, &["set", "-w", "-t", target, "@claude", mark]),
        None => run(socket, &["set", "-wu", "-t", target, "@claude"]),
    };
}

/// The most urgent of a window's pane marks, one a line.
pub fn window_mark(marks: &str) -> Option<&'static str> {
    let marks: Vec<&str> = marks.lines().map(str::trim).collect();
    ["waiting", "working", "done"].into_iter().find(|mark| marks.contains(mark))
}

/// What tmux says of a pane, in `format`, such as `#{session_name}`.
pub fn describe(pane: &Pane, format: &str) -> Option<String> {
    output(&pane.socket, &["display-message", "-p", "-t", &pane.pane, format])
        .map(|text| text.trim_end_matches('\n').to_owned())
}

/// Chooses the pane's window and the pane in it, in its tmux session.
pub fn select(pane: &Pane) -> bool {
    run(&pane.socket, &["select-window", "-t", &pane.pane]) && run(&pane.socket, &["select-pane", "-t", &pane.pane])
}

/// Moves the most recently used tmux client to the pane's session.
pub fn switch_to(pane: &Pane) -> bool {
    run(&pane.socket, &["switch-client", "-t", &pane.pane])
}

fn run(socket: &str, arguments: &[&str]) -> bool {
    Command::new("tmux")
        .args(["-S", socket])
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn output(socket: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new("tmux").args(["-S", socket]).args(arguments).stdin(Stdio::null()).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_shows_its_most_urgent_pane() {
        assert_eq!(window_mark("done\nwaiting\n\nworking\n"), Some("waiting"));
        assert_eq!(window_mark("\ndone\n"), Some("done"));
        assert_eq!(window_mark("\n\n"), None);
    }

    /// A tmux server of its own, on a socket in a scratch folder.
    #[test]
    #[ignore = "starts a tmux server; needs tmux"]
    fn marks_are_set_on_the_pane_and_its_window() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("tmux").to_string_lossy().into_owned();
        assert!(run(&socket, &["-f", "/dev/null", "new-session", "-d", "-s", "t", "-x", "80", "-y", "20"]));
        assert!(run(&socket, &["split-window", "-t", "t"]));
        let panes = output(&socket, &["list-panes", "-t", "t", "-F", "#{pane_id}"]).unwrap();
        let panes: Vec<Pane> =
            panes.lines().map(|pane| Pane { socket: socket.clone(), pane: pane.to_owned() }).collect();
        let window = |pane: &Pane| describe(pane, "#{@claude}").unwrap();
        mark(&panes[0], Some(State::Done));
        mark(&panes[1], Some(State::Waiting));
        assert_eq!(window(&panes[0]), "waiting");
        mark(&panes[1], None);
        assert_eq!((window(&panes[0]), describe(&panes[1], "#{@claude_pane}").unwrap()), ("done".into(), "".into()));
        mark(&panes[0], None);
        assert_eq!(window(&panes[0]), "");
        assert_eq!(describe(&panes[0], "#{session_name}").as_deref(), Some("t"));
        run(&socket, &["kill-server"]);
    }
}
