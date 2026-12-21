//! Where rTasks keeps its files: the config, and a copy of the last tasks
//! fetched, so the window has something to show before Todoist answers.
//!
//! Setting `RTASKS_HOME` moves both into that one folder, with the socket on
//! Linux, so a development copy never touches the real ones nor hands its
//! start to the real running copy.

use std::env;
use std::path::PathBuf;

pub const HOME_OVERRIDE: &str = "RTASKS_HOME";
const APP_FOLDER: &str = "rTasks";

pub fn config_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("config.toml"),
        None => config_root().join(APP_FOLDER).join("config.toml"),
    }
}

pub fn cache_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("cache.json"),
        None => cache_root().join(APP_FOLDER).join("cache.json"),
    }
}

/// Where a later start reaches the running copy (Linux): the runtime folder,
/// which only this user can open and which is emptied at logout.
#[cfg(target_os = "linux")]
pub fn socket() -> PathBuf {
    match home_override() {
        Some(home) => home.join("rTasks.sock"),
        None => match env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
            Some(folder) if folder.is_absolute() => folder.join("rTasks.sock"),
            _ => cache_root().join(APP_FOLDER).join("rTasks.sock"),
        },
    }
}

fn home_override() -> Option<PathBuf> {
    env::var_os(HOME_OVERRIDE).filter(|home| !home.is_empty()).map(PathBuf::from)
}

/// Roaming settings, which Windows keeps apart from bulky local data.
#[cfg(windows)]
fn config_root() -> PathBuf {
    known_folder("APPDATA")
}

#[cfg(windows)]
fn cache_root() -> PathBuf {
    known_folder("LOCALAPPDATA")
}

#[cfg(windows)]
fn known_folder(variable: &str) -> PathBuf {
    env::var_os(variable).map(PathBuf::from).unwrap_or_else(env::temp_dir)
}

/// The XDG base directories, with the defaults the specification gives when
/// the variables are unset.
#[cfg(not(windows))]
fn config_root() -> PathBuf {
    xdg_folder("XDG_CONFIG_HOME", ".config")
}

#[cfg(not(windows))]
fn cache_root() -> PathBuf {
    xdg_folder("XDG_CACHE_HOME", ".cache")
}

/// An XDG variable holds an absolute path or is ignored.
#[cfg(not(windows))]
fn xdg_folder(variable: &str, below_home: &str) -> PathBuf {
    match env::var_os(variable).map(PathBuf::from) {
        Some(folder) if folder.is_absolute() => folder,
        _ => PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(below_home),
    }
}
