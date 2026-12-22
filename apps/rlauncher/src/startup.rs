//! Starts rLauncher at sign-in through an XDG autostart entry. Hyprland does
//! not read those by itself; a session started with uwsm does, and so does
//! `dex -a` run from the config. The README says how.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use crate::{log, paths};

/// Starts rLauncher without opening its window.
pub const BACKGROUND_FLAG: &str = "--background";

/// Adds or removes the autostart entry so it matches `start_at_login`.
pub fn sync(start_at_login: bool) {
    let file = entry_file();
    let outcome = match (start_at_login, env::current_exe()) {
        (true, Ok(program)) => write_entry(&file, &program),
        (true, Err(problem)) => Err(problem),
        (false, _) => remove_entry(&file),
    };
    if let Err(problem) = outcome {
        log::warn(format!("start at login not updated: {problem}"));
    }
}

fn entry_file() -> PathBuf {
    paths::xdg_folder("XDG_CONFIG_HOME", ".config").join("autostart").join("rLauncher.desktop")
}

/// Written only when it changes, so the file's date says when it last did.
fn write_entry(file: &Path, program: &Path) -> io::Result<()> {
    let wanted = entry(&program.to_string_lossy());
    if fs::read_to_string(file).is_ok_and(|current| current == wanted) {
        return Ok(());
    }
    fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
    fs::write(file, wanted)
}

/// Removing an entry that is not there is not a problem.
fn remove_entry(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(problem) if problem.kind() != io::ErrorKind::NotFound => Err(problem),
        _ => Ok(()),
    }
}

/// At sign-in rLauncher starts in the background rather than opening its
/// window.
fn entry(program: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=rLauncher\nComment=Keyboard launcher and clipboard history\n\
         Exec={} {BACKGROUND_FLAG}\nNoDisplay=true\nTerminal=false\n",
        exec_quote(program)
    )
}

/// Quotes a path for an `Exec` line, whose rules are its own: double quotes,
/// and a backslash before `"`, `` ` ``, `$` and `\`. The backslash itself is
/// an escape in the file too, so it is written twice over.
fn exec_quote(word: &str) -> String {
    let plain = word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./+,:@".contains(c));
    if plain {
        return word.to_owned();
    }
    let mut quoted = String::from("\"");
    for character in word.chars() {
        match character {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str(r"\\");
                quoted.push(character);
            }
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_starts_rlauncher_in_the_background() {
        let entry = entry("/home/me/.local/bin/rLauncher");
        assert!(entry.contains("\nExec=/home/me/.local/bin/rLauncher --background\n"), "{entry}");
        assert!(entry.starts_with("[Desktop Entry]\n"));
    }

    #[test]
    fn a_path_with_spaces_or_dollars_is_quoted_for_the_exec_line() {
        assert_eq!(exec_quote("/opt/r L/rLauncher"), r#""/opt/r L/rLauncher""#);
        assert_eq!(exec_quote("/opt/$x/r"), r#""/opt/\\$x/r""#);
    }

    #[test]
    fn the_entry_is_written_and_removed() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("autostart").join("rLauncher.desktop");
        write_entry(&file, Path::new("/usr/bin/rLauncher")).unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains("Exec=/usr/bin/rLauncher --background"));
        remove_entry(&file).unwrap();
        assert!(!file.exists());
        remove_entry(&file).unwrap();
    }
}
