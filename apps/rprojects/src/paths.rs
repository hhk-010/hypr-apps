//! Where rProjects keeps its files, and where it finds rAgents' state file.
//! rProjects keeps no cache: reading every repository again takes less than
//! a second, and a cached count would only be a wrong one.
//!
//! Setting `RPROJECTS_HOME` moves the config and the running copy's socket
//! into that one folder, so a development copy never reads the real config
//! nor hands its start to the real running copy.

use std::env;
use std::path::{Path, PathBuf};

pub const HOME_OVERRIDE: &str = "RPROJECTS_HOME";
const APP_FOLDER: &str = "rProjects";

pub fn config_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("config.toml"),
        None => xdg_folder("XDG_CONFIG_HOME", ".config").join(APP_FOLDER).join("config.toml"),
    }
}

/// Where a later start reaches the running copy: the runtime folder, which
/// only this user can open and which is emptied at logout.
pub fn socket() -> PathBuf {
    match home_override() {
        Some(home) => home.join("rProjects.sock"),
        None => match env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
            Some(folder) if folder.is_absolute() => folder.join("rProjects.sock"),
            _ => xdg_folder("XDG_CACHE_HOME", ".cache").join(APP_FOLDER).join("rProjects.sock"),
        },
    }
}

/// rAgents' state file, where rAgents' own `paths::state_file` puts it:
/// `RAGENTS_HOME` moves it, as it moves rAgents' running copy.
pub fn agents_state_file() -> PathBuf {
    match env::var_os("RAGENTS_HOME").filter(|home| !home.is_empty()) {
        Some(home) => PathBuf::from(home).join("state.json"),
        None => xdg_folder("XDG_STATE_HOME", ".local/state").join("rAgents").join("state.json"),
    }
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

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

/// A leading `~` made the home folder, as the shell does.
pub fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/").or(if path == "~" { Some("") } else { None }) {
        Some(rest) => home().join(rest),
        None => PathBuf::from(path),
    }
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
