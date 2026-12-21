//! Where rKeys keeps its one file, the config.
//!
//! Setting `RKEYS_HOME` moves it into that folder, so a development copy
//! never reads or writes the real one. rKeys keeps no cache and no running
//! copy: the sheet is read afresh each time the window opens or comes back.

use std::env;
use std::path::PathBuf;

pub const HOME_OVERRIDE: &str = "RKEYS_HOME";
const APP_FOLDER: &str = "rKeys";

pub fn config_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("config.toml"),
        None => xdg_folder("XDG_CONFIG_HOME", ".config").join(APP_FOLDER).join("config.toml"),
    }
}

/// The user's home folder, which `~/` in the config stands for.
pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

fn home_override() -> Option<PathBuf> {
    env::var_os(HOME_OVERRIDE).filter(|home| !home.is_empty()).map(PathBuf::from)
}

/// An XDG variable holds an absolute path or is ignored.
fn xdg_folder(variable: &str, below_home: &str) -> PathBuf {
    match env::var_os(variable).map(PathBuf::from) {
        Some(folder) if folder.is_absolute() => folder,
        _ => home().join(below_home),
    }
}
