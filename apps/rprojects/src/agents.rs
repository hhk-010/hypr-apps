//! The Claude Code sessions, from the state file rAgents' running copy
//! rewrites on every change (rAgents' `board.rs`). Only its `rows` are read:
//! each is a session as rAgents' popup lists it, with the folder Claude was
//! started in and the tmux pane it runs in. A session belongs to the deepest
//! project whose folder holds that folder.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// What a session is doing, as rAgents shows it, most urgent first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Waiting,
    Working,
    Done,
    /// Quiet too long, most likely gone; also any state a later rAgents adds.
    #[serde(other)]
    Idle,
}

impl Activity {
    pub fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Working => "working",
            Self::Done => "done",
            Self::Idle => "idle",
        }
    }
}

/// The tmux pane a session runs in: the tmux server's socket and the pane's id.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Pane {
    pub socket: String,
    pub pane: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Session {
    pub key: String,
    pub name: String,
    pub folder: String,
    pub state: Activity,
    /// Unix milliseconds of its last news.
    #[serde(default)]
    pub at: u64,
    #[serde(default)]
    pub pane: Option<Pane>,
}

#[derive(Deserialize)]
struct StateFile {
    #[serde(default)]
    rows: Vec<Session>,
}

/// The sessions in rAgents' state file, most urgent first as rAgents orders
/// them. No file is no sessions: rAgents has not run yet.
pub fn read(path: &Path) -> Result<Vec<Session>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Could not read rAgents' {}: {error}", path.display())),
    };
    serde_json::from_str::<StateFile>(&text)
        .map(|state| state.rows)
        .map_err(|error| format!("rAgents' state file: {error}"))
}

/// Which of `folders` a session started in `folder` belongs to: the deepest
/// one that holds it, so a repository inside another keeps its own sessions.
pub fn owner(folders: &[&Path], folder: &str) -> Option<usize> {
    let folder = PathBuf::from(folder);
    folders
        .iter()
        .enumerate()
        .filter(|(_, project)| folder.starts_with(project))
        .max_by_key(|(_, project)| project.components().count())
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A state file as rAgents writes it, with the fields rProjects skips.
    const STATE: &str = r#"{
      "mode": "waiting",
      "rows": [
        {"key": "app-2", "name": "app-2", "project": "app", "folder": "/p/app", "state": "waiting",
         "at": 1700000000000, "prompt": "Allow Bash?", "pane": {"socket": "/tmp/tmux-1000/default", "pane": "%7"}},
        {"key": "x", "name": "notes", "project": "notes", "folder": "/home/me/notes", "state": "working", "at": 5},
        {"key": "y", "name": "y", "project": "y", "folder": "/p/y", "state": "sleeping", "at": 6}
      ],
      "usage": {"at": 0},
      "sessions": {}
    }"#;

    #[test]
    fn the_rows_of_ragents_state_file_are_read_with_their_panes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state.json");
        fs::write(&path, STATE).unwrap();
        let sessions = read(&path).unwrap();
        let states: Vec<(&str, Activity)> =
            sessions.iter().map(|session| (session.name.as_str(), session.state)).collect();
        assert_eq!(states, [("app-2", Activity::Waiting), ("notes", Activity::Working), ("y", Activity::Idle)]);
        assert_eq!(sessions[0].pane, Some(Pane { socket: "/tmp/tmux-1000/default".into(), pane: "%7".into() }));
        assert_eq!(sessions[1].pane, None);
    }

    #[test]
    fn no_state_file_is_no_sessions_and_a_broken_one_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state.json");
        assert_eq!(read(&path), Ok(Vec::new()));
        fs::write(&path, "{").unwrap();
        assert!(read(&path).unwrap_err().contains("state file"));
    }

    #[test]
    fn a_session_belongs_to_the_deepest_project_holding_its_folder() {
        let folders = [Path::new("/p/app"), Path::new("/p/app/vendor/lib"), Path::new("/p/apple")];
        assert_eq!(owner(&folders, "/p/app"), Some(0));
        assert_eq!(owner(&folders, "/p/app/src"), Some(0));
        assert_eq!(owner(&folders, "/p/app/vendor/lib/src"), Some(1));
        assert_eq!(owner(&folders, "/p/apple"), Some(2));
        assert_eq!(owner(&folders, "/p/other"), None);
    }
}
