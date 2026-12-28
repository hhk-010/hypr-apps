//! Where rMatrix's config is. Setting `RMATRIX_HOME` moves it into that
//! folder, so a development copy never reads or writes the real one.

use std::path::PathBuf;

use settings::Home;

const HOME: Home = Home::new("rMatrix", "RMATRIX_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}
