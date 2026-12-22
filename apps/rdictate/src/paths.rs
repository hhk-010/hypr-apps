//! Where rDictate keeps its files: the config and the socket the commands
//! reach the running copy through. The speech model's place is in the config.
//!
//! Setting `RDICTATE_HOME` moves both into that one folder, which also gives
//! the copy its own socket, so a development copy never takes the real one's
//! key presses.

use std::env;
use std::path::PathBuf;

pub const HOME_OVERRIDE: &str = "RDICTATE_HOME";
const APP_FOLDER: &str = "rDictate";

pub fn config_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("config.toml"),
        None => xdg_folder("XDG_CONFIG_HOME", ".config").join(APP_FOLDER).join("config.toml"),
    }
}

/// In the runtime folder, which only this user can open and which is emptied
/// at logout, so a socket left by a crash goes with it.
pub fn socket() -> PathBuf {
    match home_override() {
        Some(home) => home.join("rDictate.sock"),
        None => match env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
            Some(folder) if folder.is_absolute() => folder.join("rDictate.sock"),
            _ => xdg_folder("XDG_STATE_HOME", ".local/state").join(APP_FOLDER).join("rDictate.sock"),
        },
    }
}

/// Where the typed keymap is written for the compositor to read: the runtime
/// folder, or the system's temporary folder without one.
pub fn scratch_folder() -> PathBuf {
    match env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        Some(folder) if folder.is_absolute() => folder,
        _ => env::temp_dir(),
    }
}

/// Made absolute here, since the running copy is started in `/` and would
/// otherwise find a relative home somewhere else than the command that started it.
fn home_override() -> Option<PathBuf> {
    let home = PathBuf::from(env::var_os(HOME_OVERRIDE).filter(|home| !home.is_empty())?);
    Some(std::path::absolute(&home).unwrap_or(home))
}

/// An XDG variable holds an absolute path or is ignored.
fn xdg_folder(variable: &str, below_home: &str) -> PathBuf {
    match env::var_os(variable).map(PathBuf::from) {
        Some(folder) if folder.is_absolute() => folder,
        _ => home().join(below_home),
    }
}

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

/// A leading `~` made the home folder.
pub fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/").or(if path == "~" { Some("") } else { None }) {
        Some(rest) => home().join(rest),
        None => PathBuf::from(path),
    }
}
