use std::env;
use std::path::{Path, PathBuf};

/// The longest socket path a Unix socket takes: `sun_path` holds 108 bytes,
/// the closing zero included.
const LONGEST_SOCKET: usize = 107;

/// Where one app keeps its own files. Setting its variable (`RTASKS_HOME`,
/// say) moves every one of them into that folder, the socket included, so a
/// development copy never reads the real files nor hands its start to the
/// real running copy.
#[derive(Debug, Clone, Copy)]
pub struct Home {
    /// The folder under each XDG base directory, and the socket's name.
    name: &'static str,
    variable: &'static str,
}

impl Home {
    pub const fn new(name: &'static str, variable: &'static str) -> Home {
        Home { name, variable }
    }

    /// The folder the variable names, if it is set. Made absolute, since a
    /// running copy started through `resident` runs in `/` and would otherwise
    /// find a relative home somewhere else than the command that started it.
    pub fn overridden(&self) -> Option<PathBuf> {
        let home = PathBuf::from(env::var_os(self.variable).filter(|home| !home.is_empty())?);
        Some(std::path::absolute(&home).unwrap_or(home))
    }

    pub fn config_file(&self) -> PathBuf {
        self.file(config_root, "config.toml")
    }

    /// A file that may be thrown away and fetched again.
    pub fn cache(&self, name: &str) -> PathBuf {
        self.file(cache_root, name)
    }

    /// A file that outlives the program but is not a setting.
    pub fn state(&self, name: &str) -> PathBuf {
        self.file(state_root, name)
    }

    fn file(&self, root: fn() -> PathBuf, name: &str) -> PathBuf {
        match self.overridden() {
            Some(home) => home.join(name),
            None => root().join(self.name).join(name),
        }
    }

    /// Where a later start reaches the running copy: the runtime folder,
    /// which only this user can open and which is emptied at logout, or the
    /// state folder without one, which no cache cleaner sweeps while the copy
    /// still listens there. Inside an overridden home, unless the path would
    /// be longer than a socket's may be: then it goes to the runtime folder
    /// named by a hash of the home, which still keeps it apart.
    pub fn socket(&self) -> PathBuf {
        let name = format!("{}.sock", self.name);
        match self.overridden() {
            Some(home) if home.join(&name).as_os_str().len() <= LONGEST_SOCKET => home.join(name),
            Some(home) => {
                let hash = fnv1a(home.as_os_str().as_encoded_bytes());
                self.runtime_folder().join(format!("{}-{hash:016x}.sock", self.name))
            }
            None => self.runtime_folder().join(name),
        }
    }

    fn runtime_folder(&self) -> PathBuf {
        match env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
            Some(folder) if folder.is_absolute() => folder,
            _ => state_root().join(self.name),
        }
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Roaming settings, which Windows keeps apart from bulky local data.
#[cfg(windows)]
pub fn config_root() -> PathBuf {
    known_folder("APPDATA")
}

#[cfg(windows)]
pub fn cache_root() -> PathBuf {
    known_folder("LOCALAPPDATA")
}

#[cfg(windows)]
pub fn state_root() -> PathBuf {
    known_folder("LOCALAPPDATA")
}

#[cfg(windows)]
fn known_folder(variable: &str) -> PathBuf {
    env::var_os(variable).map(PathBuf::from).unwrap_or_else(env::temp_dir)
}

/// The XDG base directories, with the defaults the specification gives.
#[cfg(not(windows))]
pub fn config_root() -> PathBuf {
    xdg_folder("XDG_CONFIG_HOME", ".config")
}

#[cfg(not(windows))]
pub fn cache_root() -> PathBuf {
    xdg_folder("XDG_CACHE_HOME", ".cache")
}

#[cfg(not(windows))]
pub fn state_root() -> PathBuf {
    xdg_folder("XDG_STATE_HOME", ".local/state")
}

/// An XDG variable holds an absolute path or is ignored.
#[cfg(not(windows))]
fn xdg_folder(variable: &str, below_home: &str) -> PathBuf {
    match env::var_os(variable).map(PathBuf::from) {
        Some(folder) if folder.is_absolute() => folder,
        _ => home_folder().join(below_home),
    }
}

/// The user's home folder, which `~` in a config stands for.
pub fn home_folder() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

/// A leading `~` made the home folder, as the shell does; `~user` is left
/// as it is.
pub fn expand(path: &str) -> PathBuf {
    expand_in(path, &home_folder())
}

/// `expand` with the home folder given, for tests and for callers that
/// already hold it.
pub fn expand_in(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if path == "~" => home.to_owned(),
        None => PathBuf::from(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tilde_is_the_home_folder_only_at_the_start() {
        let home = Path::new("/home/me");
        assert_eq!(expand_in("~/Pictures/Wallpapers", home), Path::new("/home/me/Pictures/Wallpapers"));
        assert_eq!(expand_in("~", home), home);
        assert_eq!(expand_in("/srv/walls", home), Path::new("/srv/walls"));
        assert_eq!(expand_in("~other/walls", home), Path::new("~other/walls"));
        assert_eq!(expand_in("media-stack", home), Path::new("media-stack"));
    }

    // The tests below change the process's environment, which every test in
    // this crate shares, so they run as one.
    #[test]
    #[cfg(not(windows))]
    fn files_follow_the_override_then_xdg_then_the_home_folder() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::new("rTest", "SETTINGS_TEST_HOME");
        // SAFETY: no other test in this crate reads these variables.
        unsafe {
            env::remove_var("SETTINGS_TEST_HOME");
            env::set_var("HOME", folder.path());
            env::set_var("XDG_CONFIG_HOME", "relative/is/ignored");
            env::set_var("XDG_CACHE_HOME", folder.path().join("cache"));
            env::remove_var("XDG_STATE_HOME");
            env::remove_var("XDG_RUNTIME_DIR");
        }
        assert_eq!(home.config_file(), folder.path().join(".config/rTest/config.toml"));
        assert_eq!(home.cache("covers"), folder.path().join("cache/rTest/covers"));
        assert_eq!(home.state("state.json"), folder.path().join(".local/state/rTest/state.json"));
        assert_eq!(home.socket(), folder.path().join(".local/state/rTest/rTest.sock"));

        unsafe { env::set_var("XDG_RUNTIME_DIR", "/run/user/1000") };
        assert_eq!(home.socket(), Path::new("/run/user/1000/rTest.sock"));

        let own = folder.path().join("own");
        unsafe { env::set_var("SETTINGS_TEST_HOME", &own) };
        assert_eq!(home.config_file(), own.join("config.toml"));
        assert_eq!(home.cache("covers"), own.join("covers"));
        assert_eq!(home.state("state.json"), own.join("state.json"));
        assert_eq!(home.socket(), own.join("rTest.sock"));

        unsafe { env::set_var("SETTINGS_TEST_HOME", "relative") };
        assert!(home.config_file().is_absolute());

        let deep = format!("/tmp/{}", "a-long-folder/".repeat(8));
        unsafe { env::set_var("SETTINGS_TEST_HOME", &deep) };
        let socket = home.socket();
        assert!(socket.starts_with("/run/user/1000") && socket.as_os_str().len() <= LONGEST_SOCKET, "{socket:?}");
        let other = format!("{deep}b");
        unsafe { env::set_var("SETTINGS_TEST_HOME", &other) };
        assert_ne!(home.socket(), socket);
    }
}
