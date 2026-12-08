//! Commands other programs list for the launcher, each program in a JSON file
//! named under `[commands]` in the config. The dotfiles' leader keys write one,
//! so a leader command can be found by name and its keys learned.
//!
//! A file holds a list of commands; `subtitle` and `keys` may be left out:
//!
//! ```json
//! { "commands": [
//!     { "title": "Pomodoro start / pause", "subtitle": "toggle", "keys": ["t", "p"],
//!       "command": "\"C:\\Tools\\AutoHotkey64.exe\" \"D:\\run-leader-command.ahk\" t p" }
//! ] }
//! ```

use std::fmt::Display;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;

use crate::item::Item;
use crate::{config, log, paths};

#[derive(Deserialize)]
struct CommandFile {
    commands: Vec<ListedCommand>,
}

#[derive(Deserialize)]
struct ListedCommand {
    title: String,
    #[serde(default)]
    subtitle: String,
    #[serde(default)]
    keys: Vec<String>,
    command: String,
}

/// Which files were read and when each last changed, so they are read again
/// only after one of them is rewritten or the config names others.
#[derive(Default)]
pub struct CommandFiles {
    read: Vec<(PathBuf, Option<SystemTime>)>,
}

impl CommandFiles {
    /// Every command in `files`, or `None` when nothing changed since the last
    /// call.
    pub fn changed(&mut self, files: &[String]) -> Option<Vec<Item>> {
        let stamped: Vec<_> = files.iter().map(|file| stamp(paths::expand(file))).collect();
        if stamped == self.read {
            return None;
        }
        self.read = stamped;
        Some(self.read.iter().flat_map(|(path, _)| read(path)).collect())
    }
}

fn stamp(path: PathBuf) -> (PathBuf, Option<SystemTime>) {
    let modified = config::modified_at(&path);
    (path, modified)
}

/// A missing file lists nothing, as when its program has not run yet. A
/// broken one lists nothing either, and the log says why.
fn read(path: &Path) -> Vec<Item> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Vec::new(),
        Err(error) => return ignored(path, error),
    };
    parse(&text).unwrap_or_else(|problem| ignored(path, problem))
}

fn ignored(path: &Path, problem: impl Display) -> Vec<Item> {
    log::warn(format!("{} ignored: {problem}", path.display()));
    Vec::new()
}

/// Commands without a title or a command line are skipped; there would be
/// nothing to find or nothing to run.
fn parse(text: &str) -> Result<Vec<Item>, serde_json::Error> {
    let file: CommandFile = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
    let usable = |listed: &ListedCommand| !listed.title.trim().is_empty() && !listed.command.trim().is_empty();
    let items = file.commands.into_iter().filter(usable);
    Ok(items.map(|listed| Item::external(&listed.title, &listed.subtitle, listed.keys, &listed.command)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::ItemKind;

    const LEADER: &str = r#"{
  "commands": [
    {"title": "Pomodoro start / pause", "subtitle": "toggle", "keys": ["t", "p"], "command": "\"C:\\AHK\\AutoHotkey64.exe\" \"D:\\run.ahk\" t p"},
    {"title": "lock", "command": "lock.exe"}
  ]
}"#;

    fn path_text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_command_keeps_its_title_group_keys_and_command_line() {
        let items = parse(LEADER).unwrap();
        assert_eq!(items.len(), 2);
        let pomodoro = &items[0];
        assert_eq!(pomodoro.kind, ItemKind::External);
        assert_eq!((pomodoro.title.as_str(), pomodoro.subtitle.as_str()), ("Pomodoro start / pause", "toggle"));
        assert_eq!(pomodoro.keys, ["t", "p"]);
        assert_eq!(pomodoro.target, r#""C:\AHK\AutoHotkey64.exe" "D:\run.ahk" t p"#);
        assert!(items[1].subtitle.is_empty() && items[1].keys.is_empty());
    }

    #[test]
    fn a_byte_order_mark_is_allowed_and_unusable_commands_are_skipped() {
        let text = "\u{feff}{\"commands\": [{\"title\": \" \", \"command\": \"x.exe\"}, {\"title\": \"y\", \"command\": \"\"}]}";
        assert_eq!(parse(text).unwrap(), Vec::new());
    }

    #[test]
    fn a_broken_file_is_an_error() {
        assert!(parse("{\"commands\": [{\"title\": 3}]}").is_err());
        assert!(parse("not json").is_err());
    }

    #[test]
    fn a_missing_file_lists_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let missing = folder.path().join("commands.json");
        assert_eq!(CommandFiles::default().changed(&[path_text(&missing)]), Some(Vec::new()));
    }

    #[test]
    fn files_are_read_again_only_after_a_change() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("commands.json");
        let files = [path_text(&file)];
        let mut commands = CommandFiles::default();
        assert_eq!(commands.changed(&files), Some(Vec::new()));

        fs::write(&file, LEADER).unwrap();
        assert_eq!(commands.changed(&files).unwrap().len(), 2);
        assert_eq!(commands.changed(&files), None);

        fs::remove_file(&file).unwrap();
        assert_eq!(commands.changed(&files), Some(Vec::new()));
        assert_eq!(commands.changed(&[]), Some(Vec::new()), "the config named other files");
    }

    #[test]
    fn every_file_named_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let (first, second) = (folder.path().join("a.json"), folder.path().join("b.json"));
        fs::write(&first, LEADER).unwrap();
        fs::write(&second, r#"{"commands": [{"title": "Other", "command": "other.exe"}]}"#).unwrap();
        let items = CommandFiles::default().changed(&[path_text(&first), path_text(&second)]).unwrap();
        assert_eq!(
            items.iter().map(|item| item.title.as_str()).collect::<Vec<_>>(),
            ["Pomodoro start / pause", "lock", "Other"]
        );
    }
}
