//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rTasks: the defaults
//! stand in and the status line says what was wrong.

use std::fs;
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
    pub port: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lists {
    pub hidden_projects: Vec<String>,
}

impl Default for Bitwarden {
    fn default() -> Self {
        Self { item: "Todoist API token".to_owned(), port: 8087 }
    }
}

/// The config in `path`, written there first if missing, and what was wrong
/// with it if it could not be read.
pub fn load(path: &Path) -> (Config, Option<String>) {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let written = path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(path, DEFAULT_FILE));
            let problem = written.err().map(|error| format!("Could not write {}: {error}", path.display()));
            return (Config::default(), problem);
        }
        Err(error) => return (Config::default(), Some(format!("Could not read {}: {error}", path.display()))),
    };
    match toml::from_str(&text) {
        Ok(config) => (config, None),
        Err(error) => (Config::default(), Some(format!("config.toml: {}", error.message()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_file_matches_the_defaults() {
        assert_eq!(toml::from_str::<Config>(DEFAULT_FILE).unwrap(), Config::default());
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
        assert_eq!((config.lists.hidden_projects, config.bitwarden.port, problem), (vec!["abc".into()], 8087, None));
    }
}
