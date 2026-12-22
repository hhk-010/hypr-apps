//! Where rServers keeps its config, and the socket a later start reaches the
//! running copy through. Setting `RSERVERS_HOME` moves both into that folder,
//! so a development copy never reads the real config nor hands its start to
//! the real running copy.

use std::env;
use std::path::PathBuf;

pub const HOME_OVERRIDE: &str = "RSERVERS_HOME";
const APP_FOLDER: &str = "rServers";

pub fn config_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("config.toml"),
        None => xdg_folder("XDG_CONFIG_HOME", ".config").join(APP_FOLDER).join("config.toml"),
    }
}

/// The runtime folder, which only this user can open and which is emptied at
/// logout.
pub fn socket() -> PathBuf {
    match home_override() {
        Some(home) => home.join("rServers.sock"),
        None => match env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
            Some(folder) if folder.is_absolute() => folder.join("rServers.sock"),
            _ => xdg_folder("XDG_CACHE_HOME", ".cache").join(APP_FOLDER).join("rServers.sock"),
        },
    }
}

/// Held while a command runs, beside the socket: a copy whose window closed
/// during a command gives up the socket but keeps this until it ends.
pub fn job_lock() -> PathBuf {
    socket().with_file_name("rServers.job.lock")
}

/// The user's home folder, which `~/` in the config stands for.
pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

fn home_override() -> Option<PathBuf> {
    env::var_os(HOME_OVERRIDE).filter(|home| !home.is_empty()).map(PathBuf::from)
}

/// An XDG variable holds an absolute path or is ignored, with the default the
/// specification gives.
fn xdg_folder(variable: &str, below_home: &str) -> PathBuf {
    match env::var_os(variable).map(PathBuf::from) {
        Some(folder) if folder.is_absolute() => folder,
        _ => home().join(below_home),
    }
}
