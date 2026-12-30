//! Where rToday's files are: its config, and the last tasks Todoist gave, so
//! the screen opens with them. Setting `RTODAY_HOME` moves both into that
//! folder, so a development copy never touches the real ones. The other apps'
//! configs are where those apps keep them.

use std::path::PathBuf;

use settings::Home;

const HOME: Home = Home::new("rToday", "RTODAY_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}

pub fn tasks_file() -> PathBuf {
    HOME.cache("tasks.json")
}

pub fn projects_config_file() -> PathBuf {
    Home::new("rProjects", "RPROJECTS_HOME").config_file()
}

pub fn servers_config_file() -> PathBuf {
    Home::new("rServers", "RSERVERS_HOME").config_file()
}
