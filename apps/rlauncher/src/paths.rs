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
        None => config_root().join(APP_FOLDER).join("config.toml"),
    }
}

/// Where Noctalia writes its palette for rLauncher, from the template in
/// `noctalia/`; beside the config, so `RLAUNCHER_HOME` moves it too.
#[cfg(target_os = "linux")]
pub fn system_colours_file() -> PathBuf {
    config_file().with_file_name("system-colours.toml")
}

pub fn data_dir() -> PathBuf {
    match home_override() {
        Some(home) => home.join("data"),
        None => data_root().join(APP_FOLDER),
    }
}

/// Roaming settings, which Windows keeps apart from bulky local data.
#[cfg(windows)]
fn config_root() -> PathBuf {
    known_folder("APPDATA")
}

#[cfg(windows)]
fn data_root() -> PathBuf {
    known_folder("LOCALAPPDATA")
}

/// The XDG base directories, with the defaults the specification gives
/// when the variables are unset.
#[cfg(target_os = "linux")]
fn config_root() -> PathBuf {
    xdg_folder("XDG_CONFIG_HOME", ".config")
}

#[cfg(target_os = "linux")]
fn data_root() -> PathBuf {
    xdg_folder("XDG_DATA_HOME", ".local/share")
}

/// Where the socket a second process talks to the running one through lives.
/// It is per user and per session, and cleared at sign-out.
#[cfg(target_os = "linux")]
pub fn runtime_dir() -> PathBuf {
    env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from).unwrap_or_else(env::temp_dir)
}

/// An XDG variable holds an absolute path or is ignored.
#[cfg(target_os = "linux")]
pub fn xdg_folder(variable: &str, below_home: &str) -> PathBuf {
    match env::var_os(variable).map(PathBuf::from) {
        Some(folder) if folder.is_absolute() => folder,
        _ => PathBuf::from(user_folder()).join(below_home),
    }
}

/// A `file://` address. Everything but plain characters is percent-encoded,
/// commas included, since `dbus-send` splits its arrays on them.
#[cfg(target_os = "linux")]
pub fn file_uri(path: &std::path::Path) -> String {
    let mut uri = String::from("file://");
    for byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(byte) {
            uri.push(char::from(*byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// The path a `file://` address names, or `None` for any other address.
/// A host other than this machine's is not a local file either.
#[cfg(target_os = "linux")]
pub fn path_from_file_uri(uri: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let rest = uri.trim().strip_prefix("file://")?;
    let path = if rest.starts_with('/') { rest } else { rest.strip_prefix("localhost")? };
    let mut bytes = Vec::with_capacity(path.len());
    let mut input = path.bytes();
    while let Some(byte) = input.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let digits = [input.next()?, input.next()?];
        bytes.push(u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?);
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

/// The user's own folder: `%USERPROFILE%` on Windows, `$HOME` on Linux.
pub fn user_folder() -> String {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var(variable).unwrap_or_default()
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

#[cfg(windows)]
fn known_folder(variable: &str) -> PathBuf {
    env::var_os(variable).map(PathBuf::from).unwrap_or_else(env::temp_dir)
}

/// Expands a leading `~` and any variable in a path from the config file:
/// `%VARIABLE%` on Windows, `$VARIABLE` or `${VARIABLE}` on Linux.
pub fn expand(raw: &str) -> PathBuf {
    let with_home = expand_home(raw.trim());
    PathBuf::from(expand_variables(&with_home))
}

fn expand_home(raw: &str) -> String {
    let rest = match raw.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['\\', '/']) => rest,
        _ => return raw.to_owned(),
    };
    format!("{}{rest}", user_folder())
}

/// The reverse of `expand`'s `~`, for showing a path: one inside the user
/// folder is written with that folder as `~`.
pub fn shortened(path: &str) -> Cow<'_, str> {
    match inside_folder(path, &user_folder()) {
        Some(rest) => Cow::Owned(format!("~{rest}")),
        None => Cow::Borrowed(path),
    }
}

/// What follows `folder` in `path`, when `path` is that folder or lies in
/// it. Case does not matter on a Windows disk, and does on Linux.
fn inside_folder<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let same = |start: &str| if cfg!(windows) { start.eq_ignore_ascii_case(folder) } else { start == folder };
    let start = path.get(..folder.len()).filter(|start| !folder.is_empty() && same(start))?;
    let rest = &path[start.len()..];
    (rest.is_empty() || rest.starts_with(['\\', '/'])).then_some(rest)
}

#[cfg(windows)]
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
#[cfg(windows)]
fn next_variable(text: &str) -> Option<(&str, &str, &str)> {
    let (before, from_name) = text.split_once('%')?;
    let (name, after) = from_name.split_once('%')?;
    Some((before, name, after))
}

/// `$NAME` runs to the first character that cannot be in a name; `${NAME}`
/// to the brace. An unknown variable, and a `$` that starts no name, stay as
/// written, as on Windows.
#[cfg(target_os = "linux")]
fn expand_variables(text: &str) -> String {
    let mut expanded = String::new();
    let mut rest = text;
    while let Some(dollar) = rest.find('$') {
        expanded.push_str(&rest[..dollar]);
        let after_dollar = &rest[dollar + 1..];
        let (name, written, after) = match after_dollar.strip_prefix('{').and_then(|braced| braced.split_once('}')) {
            Some((name, after)) => (name, &rest[dollar..dollar + name.len() + 3], after),
            None => {
                let length =
                    after_dollar.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(after_dollar.len());
                (&after_dollar[..length], &rest[dollar..dollar + length + 1], &after_dollar[length..])
            }
        };
        match env::var(name).ok().filter(|_| !name.is_empty()) {
            Some(value) => expanded.push_str(&value),
            None => expanded.push_str(written),
        }
        rest = after;
    }
    expanded + rest
}

/// Turns a Windows path in a test into the Linux one it stands for, so one
/// test covers both: `D:\Docs\a.txt` becomes `/D/Docs/a.txt`.
#[cfg(test)]
pub fn native(windows_path: &str) -> String {
    if cfg!(windows) {
        return windows_path.to_owned();
    }
    let path = windows_path.replace('\\', "/");
    match path.split_once(":/") {
        Some((drive, rest)) if drive.len() == 1 => format!("/{drive}/{rest}"),
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_home_prefix() {
        let home = user_folder();
        assert_eq!(expand("~/Documents"), PathBuf::from(format!("{home}/Documents")));
        assert_eq!(expand("~"), PathBuf::from(&home));
        assert_eq!(expand(r"~\x"), PathBuf::from(format!(r"{home}\x")));
    }

    #[test]
    fn leaves_tilde_inside_names_alone() {
        assert_eq!(expand(&native(r"C:\a~b")), PathBuf::from(native(r"C:\a~b")));
        assert_eq!(expand("~notes"), PathBuf::from("~notes"));
    }

    #[test]
    fn trims_surrounding_whitespace() {
        assert_eq!(expand(&format!("  {}  ", native(r"C:\x"))), PathBuf::from(native(r"C:\x")));
    }

    #[test]
    fn paths_in_the_user_folder_are_shown_with_a_tilde() {
        let home = user_folder();
        let separator = std::path::MAIN_SEPARATOR;
        assert_eq!(shortened(&format!("{home}{separator}Documents")), format!("~{separator}Documents"));
        assert_eq!(shortened(&format!("{home}/x")), "~/x");
        assert_eq!(shortened(&home), "~");
    }

    #[test]
    fn other_paths_are_shown_as_they_are() {
        let home = user_folder();
        for path in [native(r"D:\Projects\x"), format!("{home}2/x"), String::new(), "é".to_owned()] {
            assert_eq!(shortened(&path), path);
        }
        assert_eq!(inside_folder(&native(r"C:\x"), ""), None);
    }

    #[test]
    fn test_paths_become_linux_paths_off_windows() {
        let expected = if cfg!(windows) { r"D:\Docs\a.txt" } else { "/D/Docs/a.txt" };
        assert_eq!(native(r"D:\Docs\a.txt"), expected);
        assert_eq!(native("a.txt"), "a.txt");
    }

    #[cfg(windows)]
    mod windows {
        use super::*;

        #[test]
        fn case_is_ignored_in_the_user_folder() {
            assert_eq!(shortened(&user_folder().to_uppercase()), "~");
        }

        #[test]
        fn expands_environment_variables() {
            let home = user_folder();
            assert_eq!(expand(r"%USERPROFILE%\x"), PathBuf::from(format!(r"{home}\x")));
        }

        #[test]
        fn keeps_unknown_variables_and_stray_percent_signs() {
            let unknown = r"C:\%RLAUNCHER_NO_SUCH_VARIABLE%\x";
            assert_eq!(expand(unknown), PathBuf::from(unknown));
            assert_eq!(expand(r"C:\100% done"), PathBuf::from(r"C:\100% done"));
        }
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use std::path::Path;

        use super::*;

        #[test]
        fn file_addresses_encode_spaces_commas_and_non_ascii_and_read_back() {
            let path = Path::new("/home/me/a b,c/Ü%.pdf");
            let uri = file_uri(path);
            assert_eq!(uri, "file:///home/me/a%20b%2Cc/%C3%9C%25.pdf");
            assert_eq!(path_from_file_uri(&uri).as_deref(), Some(path));
            assert_eq!(path_from_file_uri("file://localhost/tmp/x").as_deref(), Some(Path::new("/tmp/x")));
            assert_eq!(path_from_file_uri("file://other-pc/tmp/x"), None);
            assert_eq!(path_from_file_uri("https://example.com/"), None);
        }

        #[test]
        fn expands_variables_written_either_way() {
            let home = user_folder();
            assert_eq!(expand("$HOME/x"), PathBuf::from(format!("{home}/x")));
            assert_eq!(expand("${HOME}x/y"), PathBuf::from(format!("{home}x/y")));
        }

        #[test]
        fn keeps_unknown_variables_and_stray_dollar_signs() {
            for written in
                ["/a/$RLAUNCHER_NO_SUCH_VARIABLE/x", "/a/${RLAUNCHER_NO_SUCH_VARIABLE}/x", "/costs $5", "/a$", "/${"]
            {
                assert_eq!(expand(written), PathBuf::from(written), "{written}");
            }
        }

        #[test]
        fn case_matters_in_the_user_folder() {
            let home = user_folder();
            let expected = if home == home.to_uppercase() { "~".to_owned() } else { home.to_uppercase() };
            assert_eq!(shortened(&home.to_uppercase()), expected);
        }

        #[test]
        fn xdg_folders_must_be_absolute() {
            let home = user_folder();
            assert_eq!(xdg_folder("RLAUNCHER_NO_SUCH_VARIABLE", ".config"), PathBuf::from(home).join(".config"));
        }
    }
}
