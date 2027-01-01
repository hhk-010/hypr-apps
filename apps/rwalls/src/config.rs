//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rWalls: the defaults
//! stand in and the status line says what was wrong.

use std::path::Path;

use serde::Deserialize;

use crate::wallhaven::{Category, Order, Purity, RATIOS, Sorting, parse_size};

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub folders: Folders,
    pub wallhaven: Wallhaven,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Folders {
    pub wallpapers: String,
    pub wallhaven: String,
    pub joined: String,
}

impl Default for Folders {
    fn default() -> Self {
        Self {
            wallpapers: "~/Pictures/Wallpapers".to_owned(),
            wallhaven: "wallhaven".to_owned(),
            joined: "ultrawide".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wallhaven {
    pub address: String,
    pub api_key: String,
    pub categories: Vec<Category>,
    pub purity: Vec<Purity>,
    pub sorting: Sorting,
    pub order: Order,
    pub ratio: String,
    pub at_least: String,
}

impl Default for Wallhaven {
    fn default() -> Self {
        Self {
            address: "https://wallhaven.cc/api/v1".to_owned(),
            api_key: String::new(),
            categories: vec![Category::Anime],
            purity: vec![Purity::Sfw],
            sorting: Sorting::Toplist,
            order: Order::Desc,
            ratio: "16x9".to_owned(),
            at_least: String::new(),
        }
    }
}

/// The config in `path`, written there first if missing, and what was wrong
/// with it, line and all, if it could not be read or holds a value Wallhaven
/// does not take.
pub fn load(path: &Path) -> (Config, Option<String>) {
    match settings::load::<Config>(path, DEFAULT_FILE) {
        (config, None) => match problem_in(&config) {
            Some(problem) => (Config::default(), Some(format!("config.toml: {problem}"))),
            None => (config, None),
        },
        loaded => loaded,
    }
}

/// What serde cannot check: the words of `ratio` and `at_least`.
fn problem_in(config: &Config) -> Option<String> {
    let ratio = config.wallhaven.ratio.trim();
    if !(ratio.is_empty() || ["monitor", "landscape", "portrait"].contains(&ratio) || RATIOS.contains(&ratio)) {
        return Some(format!("ratio \"{ratio}\" is none of Wallhaven's ratios"));
    }
    let at_least = config.wallhaven.at_least.trim();
    if !(at_least.is_empty() || at_least == "monitor" || parse_size(at_least).is_some()) {
        return Some(format!("at_least \"{at_least}\" is not a size such as \"2560x1440\""));
    }
    None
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
        let path = folder.path().join("rWalls").join("config.toml");
        assert_eq!(load(&path), (Config::default(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_FILE);
    }

    #[test]
    fn a_broken_file_falls_back_to_the_defaults_and_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        for (text, word) in [
            ("[wallhaven]\nsorting = \"newest\"\n", "newest"),
            ("[wallhaven]\nratio = \"7x3\"\n", "7x3"),
            ("[wallhaven]\nat_least = \"big\"\n", "big"),
            ("[folder]\n", "folder"),
        ] {
            fs::write(&path, text).unwrap();
            let (config, problem) = load(&path);
            assert_eq!(config, Config::default());
            assert!(problem.unwrap().contains(word), "{text}");
        }
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[wallhaven]\ncategories = [\"general\", \"people\"]\nratio = \"monitor\"\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(problem, None);
        assert_eq!(config.wallhaven.categories, [Category::General, Category::People]);
        assert_eq!((config.wallhaven.ratio.as_str(), config.wallhaven.sorting), ("monitor", Sorting::Toplist));
        assert_eq!(config.folders, Folders::default());
    }
}
