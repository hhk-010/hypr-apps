//! Where rWalls keeps its files: the config, and the cache of thumbnails and
//! of full pictures fetched from Wallhaven for a preview.
//!
//! Setting `RWALLS_HOME` moves both into that one folder, and the Trash with
//! them, so a development copy never touches the real ones. The wallpapers themselves stay where the config
//! says, since that is the folder Noctalia's own picker shows.

use std::path::{Path, PathBuf};

pub use settings::expand;

const HOME: settings::Home = settings::Home::new("rWalls", "RWALLS_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}

/// Where a later start reaches the running copy.
pub fn socket() -> PathBuf {
    HOME.socket()
}

pub fn cache_folder() -> PathBuf {
    match HOME.overridden() {
        Some(home) => home.join("cache"),
        None => settings::cache_root().join("rWalls"),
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

/// Where deleted pictures go: the Trash every program shares.
pub fn trash() -> PathBuf {
    let data = || {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|folder| folder.is_absolute())
            .unwrap_or_else(|| settings::home_folder().join(".local/share"))
    };
    HOME.overridden().unwrap_or_else(data).join("Trash")
}
