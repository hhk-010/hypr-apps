//! Where rAgents keeps its files: the config, the state file the bar reads,
//! and the socket the hooks reach the running copy through.
//!
//! Setting `RAGENTS_HOME` moves all three into that one folder, which also
//! gives the copy its own socket, so a development copy never takes the real
//! one's events.

use std::path::PathBuf;

pub use settings::expand;

const HOME: settings::Home = settings::Home::new("rAgents", "RAGENTS_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}

/// What the running copy knows, rewritten on every change; Noctalia's bar
/// and rProjects read it.
pub fn state_file() -> PathBuf {
    HOME.state("state.json")
}

pub fn socket() -> PathBuf {
    HOME.socket()
}
