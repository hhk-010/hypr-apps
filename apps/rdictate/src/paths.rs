//! Where rDictate keeps its files: the config and the socket the commands
//! reach the running copy through. The speech model's place is in the config.
//!
//! Setting `RDICTATE_HOME` moves both into that one folder, which also gives
//! the copy its own socket, so a development copy never takes the real one's
//! key presses.

use std::env;
use std::path::PathBuf;

pub use settings::expand;

const HOME: settings::Home = settings::Home::new("rDictate", "RDICTATE_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}

pub fn socket() -> PathBuf {
    HOME.socket()
}

/// Where the typed keymap is written for the compositor to read: the runtime
/// folder, or the system's temporary folder without one.
pub fn scratch_folder() -> PathBuf {
    match env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        Some(folder) if folder.is_absolute() => folder,
        _ => env::temp_dir(),
    }
}
