//! Where rKeys keeps its one file, the config.
//!
//! Setting `RKEYS_HOME` moves it into that folder, so a development copy
//! never reads or writes the real one. rKeys keeps no cache and no running
//! copy: the sheet is read afresh each time the window opens or comes back.

use std::path::PathBuf;

pub use settings::home_folder as home;

const HOME: settings::Home = settings::Home::new("rKeys", "RKEYS_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}
