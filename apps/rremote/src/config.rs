//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rRemote: the defaults
//! stand in, and the log says what was wrong.

use std::path::Path;

use serde::Deserialize;

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub listen: Listen,
    pub agents: Agents,
    pub notify: Notify,
    pub vault: Vault,
    pub guests: Guests,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Listen {
    pub port: u16,
}

impl Default for Listen {
    fn default() -> Self {
        Self { port: 7710 }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Agents {
    pub state_file: String,
}

/// What a phone is told about.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Notify {
    pub waiting: bool,
    pub waiting_after_seconds: u64,
    pub downloads: bool,
}

impl Default for Notify {
    fn default() -> Self {
        Self { waiting: true, waiting_after_seconds: 30, downloads: true }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Vault {
    pub folder: String,
}

impl Default for Vault {
    fn default() -> Self {
        Self { folder: "~/projects/hhk-vault".to_owned() }
    }
}

/// Who else may open the page, for the servers and the library only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Guests {
    pub logins: Vec<String>,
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
}
