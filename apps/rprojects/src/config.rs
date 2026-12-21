//! The settings in `config.toml`. A missing file is written from
//! `config.default.toml`, and a broken one never stops rProjects: the
//! defaults stand in and the status line says what was wrong.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::paths;

pub const DEFAULT_FILE: &str = include_str!("../config.default.toml");

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub projects: Projects,
    pub git: Git,
    pub open: Open,
    pub agents: Agents,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Projects {
    pub roots: Vec<String>,
    pub depth: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Git {
    pub threads: usize,
    pub read_timeout_seconds: u64,
    pub fetch_timeout_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Open {
    pub command: String,
    pub workspace: u32,
    pub terminal_class: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Agents {
    pub state_file: String,
}

impl Default for Projects {
    fn default() -> Self {
        Self { roots: vec!["~/projects".to_owned(), "~/linux-dotfiles".to_owned()], depth: 2 }
    }
}

impl Default for Git {
    fn default() -> Self {
        Self { threads: 6, read_timeout_seconds: 10, fetch_timeout_seconds: 60 }
    }
}

impl Default for Open {
    fn default() -> Self {
        Self {
            command: "tmux-project open {session} {folder}".to_owned(),
            workspace: 1,
            terminal_class: "tui.code".to_owned(),
        }
    }
}

impl Projects {
    pub fn root_folders(&self) -> Vec<PathBuf> {
        self.roots.iter().map(|root| paths::expand(root)).collect()
    }
}

impl Git {
    /// At least two: one for reading while the others fetch.
    pub fn thread_count(&self) -> usize {
        self.threads.clamp(2, 64)
    }
}

impl Agents {
    pub fn file(&self) -> PathBuf {
        match self.state_file.trim() {
            "" => paths::agents_state_file(),
            file => paths::expand(file),
        }
    }
}

/// The config in `path`, written there first if missing, and what was wrong
/// with it if it could not be read.
pub fn load(path: &Path) -> (Config, Option<String>) {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let written = path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(path, DEFAULT_FILE));
            let problem = written.err().map(|error| format!("Could not write {}: {error}", path.display()));
            return (Config::default(), problem);
        }
        Err(error) => return (Config::default(), Some(format!("Could not read {}: {error}", path.display()))),
    };
    match toml::from_str(&text) {
        Ok(config) => (config, None),
        Err(error) => {
            // The line, so the mistake can be found without a TOML checker.
            let line = error.span().map(|span| format!(" line {}:", text[..span.start].matches('\n').count() + 1));
            (Config::default(), Some(format!("config.toml:{} {}", line.unwrap_or_default(), error.message())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_file_matches_the_defaults() {
        assert_eq!(toml::from_str::<Config>(DEFAULT_FILE).unwrap(), Config::default());
    }

    #[test]
    fn a_missing_file_is_written_from_the_default() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rProjects").join("config.toml");
        assert_eq!(load(&path), (Config::default(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_FILE);
    }

    #[test]
    fn a_broken_file_falls_back_to_the_defaults_and_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[projects]\nroot = []\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(config, Config::default());
        let problem = problem.unwrap();
        assert!(problem.starts_with("config.toml: line 2:") && problem.contains("root"), "{problem}");
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[projects]\nroots = [\"/srv/code\"]\n").unwrap();
        let (config, problem) = load(&path);
        assert_eq!(
            (config.projects.root_folders(), config.projects.depth, config.git.threads, problem),
            (vec![PathBuf::from("/srv/code")], 2, 6, None)
        );
    }

    #[test]
    fn one_thread_is_always_left_for_reading() {
        let git = |threads| Git { threads, ..Git::default() }.thread_count();
        assert_eq!((git(0), git(1), git(6)), (2, 2, 6));
    }
}
