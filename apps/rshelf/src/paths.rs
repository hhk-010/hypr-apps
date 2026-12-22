//! Where rShelf keeps its own files: the config, and the covers it has
//! downloaded, so a cover is fetched once. The records stay in the vault.
//!
//! Setting `RSHELF_HOME` moves both into that one folder, so a development
//! copy never touches the real ones.

use std::path::PathBuf;

const HOME: settings::Home = settings::Home::new("rShelf", "RSHELF_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}

pub fn covers_folder() -> PathBuf {
    HOME.cache("covers")
}
