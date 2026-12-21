//! Where rShelf keeps its own files: the config, and the covers it has
//! downloaded, so a cover is fetched once. The records stay in the vault.
//!
//! Setting `RSHELF_HOME` moves both into that one folder, so a development
//! copy never touches the real ones.

use std::env;
use std::path::PathBuf;

pub const HOME_OVERRIDE: &str = "RSHELF_HOME";
const APP_FOLDER: &str = "rShelf";

pub fn config_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("config.toml"),
        None => xdg_folder("XDG_CONFIG_HOME", ".config").join(APP_FOLDER).join("config.toml"),
    }
}

pub fn covers_folder() -> PathBuf {
    match home_override() {
        Some(home) => home.join("covers"),
        None => xdg_folder("XDG_CACHE_HOME", ".cache").join(APP_FOLDER).join("covers"),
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
