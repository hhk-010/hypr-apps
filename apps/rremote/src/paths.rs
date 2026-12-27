//! Where rRemote's config is, and the two files of other apps it reads.
//! Setting `RREMOTE_HOME` moves its own config into that folder, so a
//! development copy can listen on a port of its own.

use std::path::PathBuf;

use settings::Home;

const HOME: Home = Home::new("rRemote", "RREMOTE_HOME");
const SERVERS: Home = Home::new("rServers", "RSERVERS_HOME");
const AGENTS: Home = Home::new("rAgents", "RAGENTS_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}

pub fn servers_config_file() -> PathBuf {
    SERVERS.config_file()
}

/// rAgents' state file: the one the config names, or where rAgents writes it.
pub fn agents_state_file(configured: &str) -> PathBuf {
    if configured.is_empty() { AGENTS.state("state.json") } else { settings::expand(configured) }
}
