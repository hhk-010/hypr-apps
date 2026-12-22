//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rShelf: the defaults
//! stand in and the status line says what was wrong.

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
        let path = folder.path().join("rShelf").join("config.toml");
        assert_eq!(load(&path), (Config::default(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_FILE);
        fs::write(&path, "valt = \"x\"\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(config, Config::default());
        assert!(problem.unwrap().contains("valt"));
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[bitwarden]\nport = 9000\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(
            (config.bitwarden.port, config.bitwarden.anilist_item.as_str(), problem),
            (9000, "AniList API token", None)
        );
        assert_eq!((config.vault, config.anilist), (Config::default().vault, AniList::default()));
    }

    #[test]
    fn a_vault_under_home_is_found_there() {
        let config = Config { vault: "/srv/vault".to_owned(), ..Config::default() };
        assert_eq!(config.vault_folder(), PathBuf::from("/srv/vault"));
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        assert_eq!(Config::default().vault_folder(), home.join("projects/hhk-vault"));
    }
}
