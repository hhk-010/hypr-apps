//! Steam, which is the source of the played games' hours. The vault's own
//! `.claude/scripts/steam_sync.py` does the sync, so there is one set of rules
//! for what it writes and what stays hhk's; this runs it and reads its report.

use std::env;
use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::anilist::counted;

/// Where the script is in the vault.
pub const SCRIPT: &str = ".claude/scripts/steam_sync.py";

/// Runs the vault's Steam sync and says what it did.
pub fn sync(script: &Path) -> Result<String, String> {
    if !script.is_file() {
        return Err(format!("the vault has no {SCRIPT}"));
    }
    let output = Command::new("python3")
        .arg(script)
        .env("PATH", path_with_local_bin())
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("could not run python3: {error}"))?;
    if output.status.success() {
        Ok(summary(&String::from_utf8_lossy(&output.stdout)))
    } else {
        Err(last_line(&String::from_utf8_lossy(&output.stderr)).unwrap_or("the sync failed").to_owned())
    }
}

/// The script reads the Steam key with `desktop-secret`, in `~/.local/bin`,
/// which an app Hyprland started does not have on its PATH.
fn path_with_local_bin() -> OsString {
    let path = env::var_os("PATH").unwrap_or_default();
    let local = settings::home_folder().join(".local/bin");
    env::join_paths(std::iter::once(local).chain(env::split_paths(&path))).unwrap_or(path)
}

/// The script's report in the status line's few words. Its first line is
/// `Created 5, updated 0, unchanged 2 (7 games in the Steam library)`.
fn summary(report: &str) -> String {
    let first = report.lines().next().unwrap_or_default();
    let count = |word: &str| -> Option<usize> {
        let after = first.split_once(word)?.1.trim_start();
        after.split(|character: char| !character.is_ascii_digit()).next()?.parse().ok()
    };
    let (Some(created), Some(updated), Some(unchanged)) = (count("Created"), count("updated"), count("unchanged"))
    else {
        return first.to_owned();
    };
    let mut summary = counted(created, updated, unchanged);
    let gone = report.lines().filter(|line| line.starts_with("No longer in")).count();
    if gone > 0 {
        summary.push_str(&format!("; {gone} no longer in the library, left as they are"));
    }
    summary
}

fn last_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).rfind(|line| !line.is_empty())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn script(text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("steam_sync.py");
        fs::write(&path, text).unwrap();
        (folder, path)
    }

    #[test]
    fn the_scripts_report_is_said_in_few_words() {
        let report = "Created 5, updated 0, unchanged 2 (7 games in the Steam library)\nNew: Sifu; Hades II\n";
        assert_eq!(summary(report), "5 new");
        assert_eq!(summary("Created 0, updated 0, unchanged 7 (7 games in the Steam library)\n"), "7 unchanged");
        let gone = "Created 0, updated 3, unchanged 4 (7 games)\nNo longer in the Steam library, left as is: Sifu.md\n";
        assert_eq!(summary(gone), "3 updated; 1 no longer in the library, left as they are");
        assert_eq!(summary("Something else"), "Something else");
    }

    #[test]
    fn a_failed_script_says_its_own_reason() {
        let (_folder, failing) = script("import sys\nsys.exit('No Steam key or ID: the keyring is locked')\n");
        assert_eq!(sync(&failing), Err("No Steam key or ID: the keyring is locked".to_owned()));
        assert!(sync(Path::new("/nowhere/steam_sync.py")).unwrap_err().contains("the vault has no"));
    }

    #[test]
    fn the_script_finds_the_programs_in_local_bin() {
        let (_folder, path) = script("import os\nprint(os.environ['PATH'].split(':')[0])\n");
        assert!(sync(&path).unwrap().ends_with(".local/bin"));
    }
}
