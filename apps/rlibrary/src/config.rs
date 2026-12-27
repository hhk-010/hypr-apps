//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rLibrary: the defaults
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
    pub anilist_item: String,
    /// `bw serve`'s port, from before the token was in Secrets Manager. Not
    /// used, but a file that still has it must not be turned down.
    port: Option<u16>,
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
        Self { anilist_item: "AniList API token".to_owned(), port: None }
    }
}

impl Config {
    /// The vault's folder, with a leading `~` made the home folder.
    pub fn vault_folder(&self) -> PathBuf {
        settings::expand(&self.vault)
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
        let path = folder.path().join("rLibrary").join("config.toml");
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
        fs::write(&path, "[anilist]\nuser = \"me\"\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!((config.anilist.user.as_str(), problem), ("me", None));
        assert_eq!((config.vault, config.bitwarden), (Config::default().vault, Bitwarden::default()));
    }

    #[test]
    fn a_file_from_before_secrets_manager_is_still_read() {
        let old = "[bitwarden]\nport = 8087\nanilist_item = \"Mine\"\n";
        assert_eq!(settings::parse::<Config>(old).unwrap().bitwarden.anilist_item, "Mine");
    }

    #[test]
    fn a_vault_under_home_is_found_there() {
        let config = Config { vault: "/srv/vault".to_owned(), ..Config::default() };
        assert_eq!(config.vault_folder(), PathBuf::from("/srv/vault"));
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        assert_eq!(Config::default().vault_folder(), home.join("projects/hhk-vault"));
    }
}
