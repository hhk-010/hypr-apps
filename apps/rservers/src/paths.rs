//! Where rServers keeps its config, and the socket a later start reaches the
//! running copy through. Setting `RSERVERS_HOME` moves both into that folder,
//! so a development copy never reads the real config nor hands its start to
//! the real running copy.

use std::path::PathBuf;

pub use settings::home_folder as home;

const HOME: settings::Home = settings::Home::new("rServers", "RSERVERS_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}

pub fn socket() -> PathBuf {
    HOME.socket()
}

/// Held while a command runs, beside the socket: a copy whose window closed
/// during a command gives up the socket but keeps this until it ends.
pub fn job_lock() -> PathBuf {
    socket().with_extension("job.lock")
}
