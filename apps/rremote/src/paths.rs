//! Where rRemote's config and its phones are, and the files of other apps it reads.
//! Setting `RREMOTE_HOME` moves its own files into that folder, so a
//! development copy can listen on a port of its own and tells no real phone.

use std::path::PathBuf;

use settings::Home;

const HOME: Home = Home::new("rRemote", "RREMOTE_HOME");
const SERVERS: Home = Home::new("rServers", "RSERVERS_HOME");
const PROJECTS: Home = Home::new("rProjects", "RPROJECTS_HOME");
const LIBRARY: Home = Home::new("rLibrary", "RLIBRARY_HOME");
const AGENTS: Home = Home::new("rAgents", "RAGENTS_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}

/// The key messages are signed with, and the phones that want them.
pub fn push_file() -> PathBuf {
    HOME.state("push.json")
}

pub fn servers_config_file() -> PathBuf {
    SERVERS.config_file()
}

pub fn projects_config_file() -> PathBuf {
    PROJECTS.config_file()
}

/// The covers rLibrary has fetched, which is most of them.
pub fn covers_folder() -> PathBuf {
    LIBRARY.cache("covers")
}

/// rAgents' state file: the one the config names, or where rAgents writes it.
pub fn agents_state_file(configured: &str) -> PathBuf {
    if configured.is_empty() { AGENTS.state("state.json") } else { settings::expand(configured) }
}

/// Where the dotfiles' Noctalia plugin writes what night light is at.
pub fn night_light_file() -> PathBuf {
    settings::state_root().join("noctalia/plugins/data/hhk/bar-extras/nightlight.json")
}
