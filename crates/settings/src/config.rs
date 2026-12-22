use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::time::SystemTime;

use serde::de::DeserializeOwned;

/// The config in `path`, written there from `default_text` first if missing,
/// and what was wrong if anything: then the defaults stand in, since a typo
/// in the config must not stop the app.
pub fn load<T: DeserializeOwned + Default>(path: &Path, default_text: &str) -> (T, Option<String>) {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let written = path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(path, default_text));
            let problem = written.err().map(|error| format!("Could not write {}: {error}", path.display()));
            return (T::default(), problem);
        }
        Err(error) => return (T::default(), Some(format!("Could not read {}: {error}", path.display()))),
    };
    match parse(&text) {
        Ok(config) => (config, None),
        Err(problem) => {
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
            (T::default(), Some(format!("{name}: {problem}")))
        }
    }
}

/// `text` read as TOML, or what is wrong with it and on which line, so the
/// mistake can be found without a TOML checker. Only the message's first
/// line is kept, since it is shown on one status line.
pub fn parse<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    toml::from_str(text).map_err(|error: toml::de::Error| {
        let message = error.message().lines().next().unwrap_or_default();
        match error.span() {
            Some(span) => {
                let before = &text.as_bytes()[..span.start.min(text.len())];
                format!("line {}: {message}", before.iter().filter(|&&byte| byte == b'\n').count() + 1)
            }
            None => message.to_owned(),
        }
    })
}

/// When the file at `path` last changed, to tell whether it needs reading
/// again; `None` when there is no file to read.
pub fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|metadata| metadata.modified()).ok()
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    const DEFAULT_FILE: &str = "# The defaults.\n[part]\nport = 1\nname = \"one\"\n";

    #[derive(Debug, PartialEq, Eq, Deserialize, Default)]
    #[serde(default, deny_unknown_fields)]
    struct Config {
        part: Part,
    }

    #[derive(Debug, PartialEq, Eq, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    struct Part {
        port: u16,
        name: String,
    }

    impl Default for Part {
        fn default() -> Self {
            Self { port: 1, name: "one".to_owned() }
        }
    }

    #[test]
    fn a_missing_file_is_written_from_the_default() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("app").join("config.toml");
        assert_eq!(load(&path, DEFAULT_FILE), (Config::default(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_FILE);
        assert!(modified(&path).is_some());
    }

    #[test]
    fn a_broken_file_falls_back_to_the_defaults_and_names_the_line() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "# A comment.\n[part]\nprot = 2\n").unwrap();
        let (config, problem) = load::<Config>(&path, DEFAULT_FILE);
        assert_eq!(config, Config::default());
        let problem = problem.unwrap();
        assert!(problem.starts_with("config.toml: line 3: ") && problem.contains("prot"), "{problem}");
        assert!(!problem.contains('\n'), "{problem}");
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[part]\nport = 2\n").unwrap();
        let (config, problem) = load::<Config>(&path, DEFAULT_FILE);
        assert_eq!((config.part.port, config.part.name.as_str(), problem), (2, "one", None));
    }

    #[test]
    fn a_file_that_cannot_be_read_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let (config, problem) = load::<Config>(folder.path(), DEFAULT_FILE);
        assert_eq!(config, Config::default());
        assert!(problem.unwrap().starts_with("Could not read"));
        assert_eq!(modified(&folder.path().join("none.toml")), None);
    }

    #[test]
    fn the_default_file_reads_as_the_defaults() {
        assert_eq!(parse::<Config>(DEFAULT_FILE), Ok(Config::default()));
    }
}
