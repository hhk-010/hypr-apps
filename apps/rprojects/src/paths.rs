//! Where rProjects keeps its files, and where it finds rAgents and its state file.
//! rProjects keeps no cache: reading every repository again takes less than
//! a second, and a cached count would only be a wrong one.
//!
//! Setting `RPROJECTS_HOME` moves the config and the running copy's socket
//! into that one folder, so a development copy never reads the real config
//! nor hands its start to the real running copy.

use std::path::{Path, PathBuf};

pub use settings::{expand, home_folder as home};

const HOME: settings::Home = settings::Home::new("rProjects", "RPROJECTS_HOME");

pub fn config_file() -> PathBuf {
    HOME.config_file()
}

pub fn socket() -> PathBuf {
    HOME.socket()
}

/// rAgents' state file, where rAgents' own `paths::state_file` puts it:
/// `RAGENTS_HOME` moves it, as it moves rAgents' running copy.
pub fn agents_state_file() -> PathBuf {
    settings::Home::new("rAgents", "RAGENTS_HOME").state("state.json")
}

/// rAgents where its install.sh links it. By its whole path, because Hyprland
/// starts rProjects and its PATH need not have `~/.local/bin`.
pub fn agents_program() -> PathBuf {
    expand("~/.local/bin/rAgents")
}

/// A path under the home folder written with `~`, as tmux-sessionizer shows it.
pub fn shown(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if !home.as_os_str().is_empty() && rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_under_home_is_shown_with_a_tilde() {
        let home = Path::new("/home/me");
        assert_eq!(shown(Path::new("/home/me/projects/app"), home), "~/projects/app");
        assert_eq!(shown(Path::new("/home/me"), home), "~");
        assert_eq!(shown(Path::new("/srv/app"), home), "/srv/app");
        assert_eq!(shown(Path::new("/home/meadow"), home), "/home/meadow");
    }
}
