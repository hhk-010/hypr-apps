//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rKeys: the defaults
//! stand in and the status line says what was wrong.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::sheet::Place;

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub places: Vec<Place>,
    pub hyprland: Hyprland,
    pub tmux: Tmux,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hyprland {
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tmux {
    pub files: Vec<String>,
    pub program: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            places: vec![Place::Hyprland, Place::Leader, Place::Tmux],
            hyprland: Hyprland::default(),
            tmux: Tmux::default(),
        }
    }
}

impl Default for Hyprland {
    fn default() -> Self {
        let files = ["~/.config/hypr/config/binds.lua", "~/.config/hypr/host.lua", "~/.config/hypr/config/leader.lua"];
        Self { files: files.map(str::to_owned).to_vec() }
    }
}

impl Default for Tmux {
    fn default() -> Self {
        Self {
            files: vec!["~/.tmux.conf".to_owned(), "~/.config/tmux/host.conf".to_owned()],
            program: "tmux".to_owned(),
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

/// A path from the config, with `~/` standing for the home folder.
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
        let path = folder.path().join("rKeys").join("config.toml");
        assert_eq!(load(&path), (Config::default(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_FILE);
    }

    #[test]
    fn a_broken_file_falls_back_to_the_defaults_and_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "places = [\"zellij\"]\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(config, Config::default());
        assert!(problem.unwrap().contains("zellij"));
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "places = [\"tmux\"]\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!((config.places, config.tmux.program, problem), (vec![Place::Tmux], "tmux".to_owned(), None));
    }

    #[test]
    fn a_tilde_is_the_home_folder() {
        let home = Path::new("/home/someone");
        assert_eq!(expand("~/.tmux.conf", home), Path::new("/home/someone/.tmux.conf"));
        assert_eq!(expand("/etc/tmux.conf", home), Path::new("/etc/tmux.conf"));
    }
}
