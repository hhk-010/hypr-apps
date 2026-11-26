//! One thing the launcher can list and open.

use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: ItemKind,
    pub title: String,
    /// The line of detail under the title: a folder, or what a command does.
    pub subtitle: String,
    /// What opens it: an AppsFolder id for an app, a full path for the rest.
    pub target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    App,
    Folder,
    File,
    Command(Command),
}

/// Things wLauncher does itself, listed next to the apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    ClipboardHistory,
    ClearClipboard,
    OpenConfig,
    Reindex,
    Quit,
}

impl Command {
    pub const ALL: [Self; 5] =
        [Self::ClipboardHistory, Self::ClearClipboard, Self::OpenConfig, Self::Reindex, Self::Quit];

    fn title(self) -> &'static str {
        match self {
            Self::ClipboardHistory => "Clipboard History",
            Self::ClearClipboard => "Clear Clipboard History",
            Self::OpenConfig => "Open wLauncher Config",
            Self::Reindex => "Reindex Apps and Files",
            Self::Quit => "Quit wLauncher",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::ClipboardHistory => "Browse and paste what you copied",
            Self::ClearClipboard => "Forget everything copied so far",
            Self::OpenConfig => "Edit hotkeys, search folders and colours",
            Self::Reindex => "Scan the search folders again now",
            Self::Quit => "Stop wLauncher until it is started again",
        }
    }
}

impl Item {
    pub fn app(name: &str, apps_folder_id: &str) -> Self {
        Self { kind: ItemKind::App, title: name.to_owned(), subtitle: String::new(), target: apps_folder_id.to_owned() }
    }

    pub fn path(path: &Path, is_folder: bool) -> Self {
        Self {
            kind: if is_folder { ItemKind::Folder } else { ItemKind::File },
            title: file_name(path),
            subtitle: parent_folder(path),
            target: path.to_string_lossy().into_owned(),
        }
    }

    pub fn command(command: Command) -> Self {
        Self {
            kind: ItemKind::Command(command),
            title: command.title().to_owned(),
            subtitle: command.subtitle().to_owned(),
            target: format!("{command:?}"),
        }
    }

    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            ItemKind::App => "Application",
            ItemKind::Folder => "Folder",
            ItemKind::File => "File",
            ItemKind::Command(_) => "Command",
        }
    }

    /// Identifies the item across runs, for counting how often it is opened.
    pub fn usage_key(&self) -> String {
        format!("{}:{}", self.kind_label(), self.target.to_lowercase())
    }
}

/// A drive root has no file name, so it is shown as itself.
fn file_name(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.to_string_lossy().into_owned(),
    }
}

fn parent_folder(path: &Path) -> String {
    path.parent().map(|parent| parent.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_items_split_name_and_folder() {
        let item = Item::path(Path::new(r"D:\Docs\Report.pdf"), false);
        assert_eq!(item.kind, ItemKind::File);
        assert_eq!(item.title, "Report.pdf");
        assert_eq!(item.subtitle, r"D:\Docs");
        assert_eq!(item.target, r"D:\Docs\Report.pdf");
    }

    #[test]
    fn drive_root_is_named_after_itself() {
        let item = Item::path(Path::new(r"D:\"), true);
        assert_eq!(item.kind, ItemKind::Folder);
        assert_eq!(item.title, r"D:\");
        assert_eq!(item.subtitle, "");
    }

    #[test]
    fn usage_key_ignores_case_and_separates_kinds() {
        let file = Item::path(Path::new(r"D:\Docs\A.txt"), false);
        let same = Item::path(Path::new(r"d:\docs\a.TXT"), false);
        let folder = Item::path(Path::new(r"D:\Docs\A.txt"), true);
        assert_eq!(file.usage_key(), same.usage_key());
        assert_ne!(file.usage_key(), folder.usage_key());
    }

    #[test]
    fn every_command_has_text() {
        for command in Command::ALL {
            let item = Item::command(command);
            assert!(!item.title.is_empty() && !item.subtitle.is_empty());
        }
    }
}
