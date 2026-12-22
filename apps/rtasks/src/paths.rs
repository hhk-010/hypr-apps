//! Where rTasks keeps its files: the config, and a copy of the last tasks
//! fetched, so the window has something to show before Todoist answers. On
//! Windows they are under `%APPDATA%` and `%LOCALAPPDATA%`.
//!
//! Setting `RTASKS_HOME` moves both into that one folder, with the socket on
//! Linux, so a development copy never touches the real ones nor hands its
//! start to the real running copy.

use std::path::PathBuf;

const HOME: settings::Home = settings::Home::new("rTasks", "RTASKS_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}

pub fn cache_file() -> PathBuf {
    HOME.cache("cache.json")
}

/// Where a later start reaches the running copy (Linux).
#[cfg(target_os = "linux")]
pub fn socket() -> PathBuf {
    HOME.socket()
}
