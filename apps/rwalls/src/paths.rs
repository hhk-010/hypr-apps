//! Where rWalls keeps its files: the config, and the cache of thumbnails and
//! of full pictures fetched from Wallhaven for a preview.
//!
//! Setting `RWALLS_HOME` moves both into that one folder, so a development copy
//! never touches the real ones. The wallpapers themselves stay where the config
//! says, since that is the folder Noctalia's own picker shows.

use std::env;
use std::path::{Path, PathBuf};

pub const HOME_OVERRIDE: &str = "RWALLS_HOME";
const APP_FOLDER: &str = "rWalls";

pub fn config_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("config.toml"),
        None => xdg_folder("XDG_CONFIG_HOME", ".config").join(APP_FOLDER).join("config.toml"),
    }
}

pub fn cache_folder() -> PathBuf {
    match home_override() {
        Some(home) => home.join("cache"),
        None => xdg_folder("XDG_CACHE_HOME", ".cache").join(APP_FOLDER),
    }
}

/// Thumbnails, each under the hash of where it came from.
pub fn thumbnails(cache: &Path) -> PathBuf {
    cache.join("thumbnails")
}

/// Full pictures fetched for a preview, removed once it closes.
pub fn full_pictures(cache: &Path) -> PathBuf {
    cache.join("full")
}

/// `~` and `~/…` in a configured folder are the home folder, as in Noctalia's config.
pub fn expand(path: &str) -> PathBuf {
    let home = || PathBuf::from(env::var_os("HOME").unwrap_or_default());
    match path.strip_prefix('~') {
        Some("") => home(),
        Some(rest) if rest.starts_with('/') => home().join(&rest[1..]),
        _ => PathBuf::from(path),
    }
}

fn home_override() -> Option<PathBuf> {
    env::var_os(HOME_OVERRIDE).filter(|home| !home.is_empty()).map(PathBuf::from)
}

/// An XDG variable holds an absolute path or is ignored.
fn xdg_folder(variable: &str, below_home: &str) -> PathBuf {
    match env::var_os(variable).map(PathBuf::from) {
        Some(folder) if folder.is_absolute() => folder,
        _ => PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(below_home),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tilde_is_the_home_folder_only_at_the_start() {
        let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
        assert_eq!(expand("~/Pictures/Wallpapers"), home.join("Pictures/Wallpapers"));
        assert_eq!(expand("~"), home);
        assert_eq!(expand("/srv/walls"), PathBuf::from("/srv/walls"));
        assert_eq!(expand("~other/walls"), PathBuf::from("~other/walls"));
    }
}
