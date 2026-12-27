//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rTasks: the defaults
//! stand in and the status line says what was wrong.

use std::path::Path;

use serde::Deserialize;

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub bitwarden: Bitwarden,
    pub lists: Lists,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bitwarden {
    pub item: String,
    /// `bw serve`'s port, from before the token was in Secrets Manager. Not
    /// used, but a file that still has it must not be turned down.
    port: Option<u16>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lists {
    pub hidden_projects: Vec<String>,
}

impl Default for Bitwarden {
    fn default() -> Self {
        Self { item: "Todoist API token".to_owned(), port: None }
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
    fn a_missing_file_is_written_from_the_default() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rTasks").join("config.toml");
        assert_eq!(load(&path), (Config::default(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_FILE);
    }

    #[test]
    fn a_broken_file_falls_back_to_the_defaults_and_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[lists]\nhidden_project = []\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(config, Config::default());
        assert!(problem.unwrap().contains("hidden_project"));
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[lists]\nhidden_projects = [\"abc\"]\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(
            (config.lists.hidden_projects, config.bitwarden.item.as_str(), problem),
            (vec!["abc".into()], "Todoist API token", None)
        );
    }

    #[test]
    fn a_file_from_before_secrets_manager_is_still_read() {
        let old = "[bitwarden]\nitem = \"Mine\"\nport = 8087\n";
        assert_eq!(settings::parse::<Config>(old).unwrap().bitwarden.item, "Mine");
    }
}
