//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rShelf: the defaults
//! stand in and the status line says what was wrong.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub vault: String,
    pub anilist: AniList,
    pub bitwarden: Bitwarden,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AniList {
    pub user: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bitwarden {
    pub port: u16,
    pub anilist_item: String,
}

impl Default for Config {
    fn default() -> Self {
        Self { vault: "~/projects/hhk-vault".to_owned(), anilist: AniList::default(), bitwarden: Bitwarden::default() }
    }
}

impl Default for AniList {
    fn default() -> Self {
        Self { user: "hhk01".to_owned() }
    }
}

impl Default for Bitwarden {
    fn default() -> Self {
        Self { port: 8087, anilist_item: "AniList API token".to_owned() }
    }
}

impl Config {
    /// The vault's folder, with a leading `~` made the home folder.
    pub fn vault_folder(&self) -> PathBuf {
        match self.vault.strip_prefix("~/").or(if self.vault == "~" { Some("") } else { None }) {
            Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
            None => PathBuf::from(&self.vault),
        }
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
    fn a_missing_file_is_written_and_a_broken_one_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rShelf").join("config.toml");
        assert_eq!(load(&path), (Config::default(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_FILE);
        fs::write(&path, "valt = \"x\"\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(config, Config::default());
        assert!(problem.unwrap().contains("valt"));
    }

    #[test]
    fn a_vault_under_home_is_found_there() {
        let config = Config { vault: "/srv/vault".to_owned(), ..Config::default() };
        assert_eq!(config.vault_folder(), PathBuf::from("/srv/vault"));
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        assert_eq!(Config::default().vault_folder(), home.join("projects/hhk-vault"));
    }
}
