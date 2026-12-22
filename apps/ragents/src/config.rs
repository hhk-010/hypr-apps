//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rAgents: the defaults
//! stand in and the problem is said (by the popup; the running copy has no
//! window, so it writes it into the state file).

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::paths;

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub chimes: Chimes,
    pub sessions: Sessions,
    pub popup: Popup,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Chimes {
    pub play: bool,
    pub folder: String,
    pub done: String,
    pub waiting: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sessions {
    pub working_stale_minutes: u64,
    pub waiting_stale_minutes: u64,
    pub done_for_seconds: u64,
    pub forget_after_hours: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Popup {
    pub open: String,
    pub terminal_class: String,
}

impl Default for Chimes {
    fn default() -> Self {
        Self {
            play: true,
            folder: "~/.local/share/sounds/claude".to_owned(),
            done: "claude-done.wav".to_owned(),
            waiting: "claude-waiting.wav".to_owned(),
        }
    }
}

impl Default for Sessions {
    fn default() -> Self {
        Self { working_stale_minutes: 30, waiting_stale_minutes: 60, done_for_seconds: 10, forget_after_hours: 24 }
    }
}

impl Default for Popup {
    fn default() -> Self {
        Self { open: "tmux-project open {session} {folder}".to_owned(), terminal_class: "tui.code".to_owned() }
    }
}

impl Chimes {
    pub fn done_file(&self) -> PathBuf {
        paths::expand(&self.folder).join(&self.done)
    }

    pub fn waiting_file(&self) -> PathBuf {
        paths::expand(&self.folder).join(&self.waiting)
    }
}

/// The config in `path`, written there first if missing, and what was wrong
/// with it, line and all, if it could not be read.
pub fn load(path: &Path) -> (Config, Option<String>) {
    settings::load(path, DEFAULT_FILE)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_default_file_matches_the_defaults() {
        assert_eq!(settings::parse::<Config>(DEFAULT_FILE).unwrap(), Config::default());
    }

    #[test]
    fn a_missing_file_is_written_and_a_broken_one_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rAgents").join("config.toml");
        assert_eq!(load(&path), (Config::default(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_FILE);
        fs::write(&path, "[chimes]\nplya = false\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(config, Config::default());
        assert!(problem.unwrap().contains("plya"));
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[chimes]\nplay = false\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!((config.chimes.play, config.chimes.done.as_str(), problem), (false, "claude-done.wav", None));
        assert_eq!((config.sessions, config.popup), (Sessions::default(), Popup::default()));
    }

    #[test]
    fn the_chimes_are_found_under_home() {
        let home = settings::home_folder();
        assert_eq!(Chimes::default().done_file(), home.join(".local/share/sounds/claude/claude-done.wav"));
    }
}
