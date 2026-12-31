//! rServers' settings, in its `config.toml`; rRemote reads the same file. A missing file is written from
//! `config.default.toml`, and a broken one never stops rServers: the defaults
//! stand in and the status line says what was wrong.

use std::path::Path;

use serde::Deserialize;

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub asking: Asking,
    pub tailscale: Tailscale,
    pub jellyfin: Jellyfin,
    pub moonshine: Moonshine,
    pub stack: Stack,
    pub pages: Pages,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Asking {
    pub every_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tailscale {
    pub unit: String,
    pub page: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Jellyfin {
    pub unit: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Moonshine {
    pub unit: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Stack {
    pub unit: String,
    pub command: String,
    pub settings: String,
    pub gluetun_port: u16,
    pub qbittorrent_port: u16,
    pub sonarr_port: u16,
    pub radarr_port: u16,
    pub prowlarr_port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pages {
    pub workspace: u32,
    pub app: String,
    pub browser: String,
}

impl Default for Asking {
    fn default() -> Self {
        Self { every_seconds: 30 }
    }
}

impl Asking {
    /// Between the rounds, a second at the least.
    pub fn every(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.every_seconds.max(1))
    }
}

impl Default for Tailscale {
    fn default() -> Self {
        Self { unit: "tailscaled.service".to_owned(), page: "https://login.tailscale.com/admin/machines".to_owned() }
    }
}

impl Default for Jellyfin {
    fn default() -> Self {
        Self { unit: "jellyfin.service".to_owned(), port: 8096 }
    }
}

impl Default for Moonshine {
    fn default() -> Self {
        Self { unit: "moonshine@%u.service".to_owned(), port: 47989 }
    }
}

impl Moonshine {
    /// The unit with `%u` as this user's name: Moonshine's is a template, one
    /// instance per user.
    pub fn unit_name(&self) -> String {
        self.unit.replace("%u", &std::env::var("USER").unwrap_or_default())
    }
}

impl Default for Stack {
    fn default() -> Self {
        Self {
            unit: "media-stack.service".to_owned(),
            command: "~/.local/bin/media-stack".to_owned(),
            settings: "~/.local/share/media-stack".to_owned(),
            gluetun_port: 8000,
            qbittorrent_port: 8080,
            sonarr_port: 8989,
            radarr_port: 7878,
            prowlarr_port: 9696,
        }
    }
}

impl Default for Pages {
    fn default() -> Self {
        Self {
            workspace: 2,
            app: "uwsm app -- google-chrome-stable --profile-directory=Default --app=".to_owned(),
            browser: "xdg-open".to_owned(),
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
    fn a_missing_file_is_written_from_the_default() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rServers").join("config.toml");
        assert_eq!(load(&path), (Config::default(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_FILE);
    }

    #[test]
    fn a_broken_file_falls_back_to_the_defaults_and_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[jellyfin]\nprot = 8097\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(config, Config::default());
        let problem = problem.unwrap();
        assert!(problem.starts_with("config.toml: line 2:") && problem.contains("prot"), "{problem}");
    }

    #[test]
    fn moonshines_unit_is_this_users_own() {
        let user = std::env::var("USER").unwrap_or_default();
        assert_eq!(Moonshine::default().unit_name(), format!("moonshine@{user}.service"));
        let fixed = Moonshine { unit: "moonshine.service".to_owned(), ..Moonshine::default() };
        assert_eq!(fixed.unit_name(), "moonshine.service");
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[jellyfin]\nport = 8097\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!((config.jellyfin.port, config.jellyfin.unit, problem), (8097, "jellyfin.service".into(), None));
        assert_eq!(config.stack, Stack::default());
    }
}
