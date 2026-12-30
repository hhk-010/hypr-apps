//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rToday: the defaults
//! stand in, and the bottom line says what was wrong.

use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

/// Todoist allows about one call a second; nothing here changes that fast.
const LEAST_SECONDS: u64 = 10;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub tasks: Tasks,
    pub disks: Disks,
    pub refresh: Refresh,
    pub open: Open,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tasks {
    pub query: String,
    pub token: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Disks {
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Refresh {
    pub seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Open {
    pub task: String,
    pub servers: String,
}

impl Default for Tasks {
    fn default() -> Self {
        Self { query: "(overdue | today) & !assigned to: others".to_owned(), token: "Todoist API token".to_owned() }
    }
}

impl Default for Refresh {
    fn default() -> Self {
        Self { seconds: 60 }
    }
}

impl Refresh {
    pub fn every(&self) -> Duration {
        Duration::from_secs(self.seconds.max(LEAST_SECONDS))
    }
}

impl Default for Open {
    fn default() -> Self {
        Self { task: "~/.local/bin/rTasks --task {id}".to_owned(), servers: "~/.local/bin/rServers".to_owned() }
    }
}

pub fn load(path: &Path) -> (Config, Option<String>) {
    settings::load(path, DEFAULT_FILE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_file_matches_the_defaults() {
        assert_eq!(settings::parse::<Config>(DEFAULT_FILE).unwrap(), Config::default());
    }

    #[test]
    fn a_refresh_too_often_for_todoist_is_slowed_down() {
        assert_eq!(
            settings::parse::<Config>("[refresh]\nseconds = 0").unwrap().refresh.every().as_secs(),
            LEAST_SECONDS
        );
    }
}
