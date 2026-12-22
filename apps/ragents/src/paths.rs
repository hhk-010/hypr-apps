//! Where rAgents keeps its files: the config, the state file the bar reads,
//! and the socket the hooks reach the running copy through.
//!
//! Setting `RAGENTS_HOME` moves all three into that one folder, which also
//! gives the copy its own socket, so a development copy never takes the real
//! one's events.

use std::env;
use std::path::PathBuf;

pub const HOME_OVERRIDE: &str = "RAGENTS_HOME";
const APP_FOLDER: &str = "rAgents";

pub fn config_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("config.toml"),
        None => xdg_folder("XDG_CONFIG_HOME", ".config").join(APP_FOLDER).join("config.toml"),
    }
}

/// What the running copy knows, rewritten on every change; Noctalia's bar
/// and the popup read it.
pub fn state_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("state.json"),
        None => xdg_folder("XDG_STATE_HOME", ".local/state").join(APP_FOLDER).join("state.json"),
    }
}

/// In the runtime folder, which only this user can open and which is emptied
/// at logout, so a socket left by a crash goes with it.
pub fn socket() -> PathBuf {
    match home_override() {
        Some(home) => home.join("rAgents.sock"),
        None => match env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
            Some(folder) if folder.is_absolute() => folder.join("rAgents.sock"),
            _ => state_file().with_file_name("rAgents.sock"),
        },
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
