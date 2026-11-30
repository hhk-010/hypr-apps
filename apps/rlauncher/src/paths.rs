//! Where rLauncher keeps its files.
//!
//! Setting `RLAUNCHER_HOME` moves everything into that one folder and gives the
//! instance its own identity, so a development or test copy never touches the
//! real config, history or running instance.

use std::borrow::Cow;
use std::env;
use std::path::PathBuf;

pub const HOME_OVERRIDE: &str = "RLAUNCHER_HOME";
const APP_FOLDER: &str = "rLauncher";

pub fn config_file() -> PathBuf {
    match home_override() {
        Some(home) => home.join("config.toml"),
        None => known_folder("APPDATA").join(APP_FOLDER).join("config.toml"),
    }
}

pub fn data_dir() -> PathBuf {
    match home_override() {
        Some(home) => home.join("data"),
        None => known_folder("LOCALAPPDATA").join(APP_FOLDER),
    }
}

pub fn log_file() -> PathBuf {
    data_dir().join("rLauncher.log")
}

pub fn usage_file() -> PathBuf {
    data_dir().join("usage.json")
}

pub fn clipboard_dir() -> PathBuf {
    data_dir().join("clipboard")
}

/// Names this instance, so two instances with different homes stay apart.
pub fn instance_id() -> String {
    match home_override() {
        Some(home) => home.to_string_lossy().to_lowercase(),
        None => "default".to_owned(),
    }
}

/// False for a copy running with its own `RLAUNCHER_HOME`.
pub fn is_default_instance() -> bool {
    home_override().is_none()
}

fn home_override() -> Option<PathBuf> {
    env::var_os(HOME_OVERRIDE).filter(|home| !home.is_empty()).map(PathBuf::from)
}

fn known_folder(variable: &str) -> PathBuf {
    env::var_os(variable).map(PathBuf::from).unwrap_or_else(env::temp_dir)
}

/// Expands a leading `~` and any `%VARIABLE%` in a path from the config file.
pub fn expand(raw: &str) -> PathBuf {
    let with_home = expand_home(raw.trim());
    PathBuf::from(expand_variables(&with_home))
}

fn expand_home(raw: &str) -> String {
    let rest = match raw.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['\\', '/']) => rest,
        _ => return raw.to_owned(),
    };
    let home = env::var("USERPROFILE").unwrap_or_default();
    format!("{home}{rest}")
}

/// The reverse of `expand`'s `~`, for showing a path: one inside the user
/// folder is written with that folder as `~`.
pub fn shortened(path: &str) -> Cow<'_, str> {
    let home = env::var("USERPROFILE").unwrap_or_default();
    match inside_folder(path, &home) {
        Some(rest) => Cow::Owned(format!("~{rest}")),
        None => Cow::Borrowed(path),
    }
}

/// What follows `folder` in `path`, when `path` is that folder or lies in
/// it. Case does not matter, as on a Windows disk.
fn inside_folder<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let start = path.get(..folder.len()).filter(|start| !folder.is_empty() && start.eq_ignore_ascii_case(folder))?;
    let rest = &path[start.len()..];
    (rest.is_empty() || rest.starts_with(['\\', '/'])).then_some(rest)
}

fn expand_variables(text: &str) -> String {
    let mut expanded = String::new();
    let mut rest = text;
    while let Some((before, name, after)) = next_variable(rest) {
        expanded.push_str(before);
        match env::var(name) {
            Ok(value) => expanded.push_str(&value),
            Err(_) => expanded.push_str(&format!("%{name}%")),
        }
        rest = after;
    }
    expanded + rest
}

/// Splits `a%NAME%b` into `("a", "NAME", "b")`.
fn next_variable(text: &str) -> Option<(&str, &str, &str)> {
    let (before, from_name) = text.split_once('%')?;
    let (name, after) = from_name.split_once('%')?;
    Some((before, name, after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_home_prefix() {
        let home = env::var("USERPROFILE").unwrap();
        assert_eq!(expand(r"~\Documents"), PathBuf::from(format!(r"{home}\Documents")));
        assert_eq!(expand("~"), PathBuf::from(&home));
        assert_eq!(expand("~/x"), PathBuf::from(format!("{home}/x")));
    }

    #[test]
    fn leaves_tilde_inside_names_alone() {
        assert_eq!(expand(r"C:\a~b"), PathBuf::from(r"C:\a~b"));
        assert_eq!(expand("~notes"), PathBuf::from("~notes"));
    }

    #[test]
    fn expands_environment_variables() {
        let home = env::var("USERPROFILE").unwrap();
        assert_eq!(expand(r"%USERPROFILE%\x"), PathBuf::from(format!(r"{home}\x")));
    }

    #[test]
    fn keeps_unknown_variables_and_stray_percent_signs() {
        assert_eq!(expand(r"C:\%RLAUNCHER_NO_SUCH_VARIABLE%\x"), PathBuf::from(r"C:\%RLAUNCHER_NO_SUCH_VARIABLE%\x"));
        assert_eq!(expand(r"C:\100% done"), PathBuf::from(r"C:\100% done"));
    }

    #[test]
    fn paths_in_the_user_folder_are_shown_with_a_tilde() {
        let home = env::var("USERPROFILE").unwrap();
        assert_eq!(shortened(&format!(r"{home}\Documents\Reports")), r"~\Documents\Reports");
        assert_eq!(shortened(&home.to_uppercase()), "~");
        assert_eq!(shortened(&format!("{home}/x")), "~/x");
    }

    #[test]
    fn other_paths_are_shown_as_they_are() {
        let home = env::var("USERPROFILE").unwrap();
        for path in [r"D:\Projects\x".to_owned(), format!(r"{home}2\x"), String::new(), "é".to_owned()] {
            assert_eq!(shortened(&path), path);
        }
        assert_eq!(inside_folder(r"C:\x", ""), None);
    }

    #[test]
    fn trims_surrounding_whitespace() {
        assert_eq!(expand(r"  C:\x  "), PathBuf::from(r"C:\x"));
    }
}
