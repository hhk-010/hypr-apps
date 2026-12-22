//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rServers: the defaults
//! stand in and the status line says what was wrong.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub asking: Asking,
    pub tailscale: Tailscale,
    pub jellyfin: Jellyfin,
    pub sunshine: Sunshine,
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
pub struct Sunshine {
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

impl Default for Sunshine {
    fn default() -> Self {
        Self { unit: "app-dev.lizardbyte.app.Sunshine.service".to_owned(), port: 47989 }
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
            workspace: 5,
            app: "uwsm app -- google-chrome-stable --profile-directory=Default --app=".to_owned(),
            browser: "xdg-open".to_owned(),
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
        Err(error) => {
            // The line, so the mistake can be found without a TOML checker.
            let line = error.span().map(|span| format!(" line {}:", text[..span.start].matches('\n').count() + 1));
            (Config::default(), Some(format!("config.toml:{} {}", line.unwrap_or_default(), error.message())))
        }
    }
}

/// A path from the config, where `~/` stands for the home folder, as in the
/// dotfiles.
pub fn expand(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if path == "~" => home.to_owned(),
        None => PathBuf::from(path),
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
    fn a_partial_file_keeps_the_defaults_for_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[jellyfin]\nport = 8097\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!((config.jellyfin.port, config.jellyfin.unit, problem), (8097, "jellyfin.service".into(), None));
        assert_eq!(config.stack, Stack::default());
    }

    #[test]
    fn a_tilde_stands_for_the_home_folder() {
        let home = Path::new("/home/me");
        assert_eq!(expand("~/.local/bin/media-stack", home), Path::new("/home/me/.local/bin/media-stack"));
        assert_eq!(expand("/usr/bin/media-stack", home), Path::new("/usr/bin/media-stack"));
        assert_eq!(expand("media-stack", home), Path::new("media-stack"));
    }
}
