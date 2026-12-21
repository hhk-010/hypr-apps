//! One thing the launcher can list and open.

use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: ItemKind,
    pub title: String,
    /// The detail next to the title: a folder, what a command does, or the
    /// calculation a result came from.
    pub subtitle: String,
    /// What opens it: an AppsFolder id for an app on Windows, its desktop
    /// entry's path on Linux, a full path for a file or
    /// folder, an address for the browser, a command line for another
    /// program's command. For a calculation, what is copied.
    pub target: String,
    /// The keys that do the same outside the launcher, shown so they can be
    /// learned; empty for most items.
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    App,
    Folder,
    File,
    Command(Command),
    /// A command another program lists for the launcher, run by its command
    /// line (see `command_files`).
    External,
    /// Something for the default browser: a search or an address.
    Web,
    /// The result of arithmetic typed into the launcher.
    Calculation,
    /// Something to read rather than open, such as the battery's state.
    Status,
    /// A keyword, whose target is its key; choosing it makes the launcher
    /// search only what the keyword searches (see `keywords`).
    Keyword,
    /// What was typed after a hand keyword, whose target is the command line
    /// it is handed to; run and waited for, unlike `External`.
    Hand,
    /// A login in the Bitwarden vault, whose target is its id.
    Login,
    /// A Todoist task, whose target is its id.
    Task,
    /// What was typed after the todo keyword, to add as a task; the target is
    /// the text.
    NewTask,
}

#[cfg(windows)]
const TRASH_TITLE: &str = "Empty Recycle Bin";
#[cfg(windows)]
const TRASH_QUESTION: &str = "Press Enter again to empty the Recycle Bin for good";
#[cfg(windows)]
const SUSPEND_TITLE: &str = "Sleep";
#[cfg(windows)]
const RESTART_SUBTITLE: &str = "Close every app and start Windows again";
#[cfg(windows)]
const SIGN_OUT_SUBTITLE: &str = "Close every app and end your Windows session";
#[cfg(target_os = "linux")]
const TRASH_TITLE: &str = "Empty Trash";
#[cfg(target_os = "linux")]
const TRASH_QUESTION: &str = "Press Enter again to empty the Trash for good";
#[cfg(target_os = "linux")]
const SUSPEND_TITLE: &str = "Suspend";
#[cfg(target_os = "linux")]
const RESTART_SUBTITLE: &str = "Close every app and start the PC again";
#[cfg(target_os = "linux")]
const SIGN_OUT_SUBTITLE: &str = "Close every app and leave Hyprland";

/// Things rLauncher does itself, listed next to the apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    ClipboardHistory,
    ClearClipboard,
    OpenConfig,
    Reindex,
    Quit,
    Lock,
    Suspend,
    Restart,
    ShutDown,
    SignOut,
    EmptyRecycleBin,
}

impl Command {
    pub const ALL: [Self; 11] = [
        Self::ClipboardHistory,
        Self::ClearClipboard,
        Self::OpenConfig,
        Self::Reindex,
        Self::Quit,
        Self::Lock,
        Self::Suspend,
        Self::Restart,
        Self::ShutDown,
        Self::SignOut,
        Self::EmptyRecycleBin,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::ClipboardHistory => "Clipboard History",
            Self::ClearClipboard => "Clear Clipboard History",
            Self::OpenConfig => "Open rLauncher Config",
            Self::Reindex => "Reindex Apps and Files",
            Self::Quit => "Quit rLauncher",
            Self::Lock => "Lock",
            Self::Suspend => SUSPEND_TITLE,
            Self::Restart => "Restart",
            Self::ShutDown => "Shut Down",
            Self::SignOut => "Sign Out",
            Self::EmptyRecycleBin => TRASH_TITLE,
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::ClipboardHistory => "Browse and paste what you copied",
            Self::ClearClipboard => "Forget everything copied so far",
            Self::OpenConfig => "Edit hotkeys, search folders and colours",
            Self::Reindex => "Scan the search folders again now",
            Self::Quit => "Stop rLauncher until it is started again",
            Self::Lock => "Lock the screen and keep every app open",
            Self::Suspend => "Save power until a key is pressed",
            Self::Restart => RESTART_SUBTITLE,
            Self::ShutDown => "Close every app and turn the PC off",
            Self::SignOut => SIGN_OUT_SUBTITLE,
            Self::EmptyRecycleBin => "Delete everything in it for good",
        }
    }

    /// What the launcher asks before a command that cannot be undone, which
    /// runs only on a second Enter.
    pub fn question(self) -> Option<&'static str> {
        match self {
            Self::ClearClipboard => Some("Press Enter again to forget everything you copied"),
            Self::Restart => Some("Press Enter again to restart the PC"),
            Self::ShutDown => Some("Press Enter again to shut the PC down"),
            Self::SignOut => Some("Press Enter again to sign out"),
            Self::EmptyRecycleBin => Some(TRASH_QUESTION),
            Self::ClipboardHistory | Self::OpenConfig | Self::Reindex | Self::Quit | Self::Lock | Self::Suspend => None,
        }
    }

    /// The commands the power keyword lists.
    pub fn is_power(self) -> bool {
        matches!(self, Self::Lock | Self::Suspend | Self::Restart | Self::ShutDown | Self::SignOut)
    }
}

impl Item {
    pub fn app(name: &str, id: &str) -> Self {
        Self {
            kind: ItemKind::App,
            title: name.to_owned(),
            subtitle: String::new(),
            target: id.to_owned(),
            keys: Vec::new(),
        }
    }

    pub fn path(path: &Path, is_folder: bool) -> Self {
        Self {
            kind: if is_folder { ItemKind::Folder } else { ItemKind::File },
            title: file_name(path),
            subtitle: parent_folder(path),
            target: path.to_string_lossy().into_owned(),
            keys: Vec::new(),
        }
    }

    pub fn command(command: Command) -> Self {
        Self {
            kind: ItemKind::Command(command),
            title: command.title().to_owned(),
            subtitle: command.subtitle().to_owned(),
            target: format!("{command:?}"),
            keys: Vec::new(),
        }
    }

    pub fn web(title: &str, subtitle: &str, address: &str) -> Self {
        Self {
            kind: ItemKind::Web,
            title: title.to_owned(),
            subtitle: subtitle.to_owned(),
            target: address.to_owned(),
            keys: Vec::new(),
        }
    }

    /// `shown` is the result as it is read, `copied` as it goes to the clipboard.
    pub fn calculation(expression: &str, shown: &str, copied: &str) -> Self {
        Self {
            kind: ItemKind::Calculation,
            title: shown.to_owned(),
            subtitle: expression.to_owned(),
            target: copied.to_owned(),
            keys: Vec::new(),
        }
    }

    /// `subtitle` says where the command belongs, such as its group, and
    /// `keys` run it outside the launcher.
    pub fn login(name: &str, detail: &str, id: &str) -> Self {
        Self {
            kind: ItemKind::Login,
            title: name.to_owned(),
            subtitle: detail.to_owned(),
            target: id.to_owned(),
            keys: Vec::new(),
        }
    }

    pub fn task(content: &str, detail: &str, id: &str) -> Self {
        Self {
            kind: ItemKind::Task,
            title: content.to_owned(),
            subtitle: detail.to_owned(),
            target: id.to_owned(),
            keys: Vec::new(),
        }
    }

    pub fn new_task(text: &str) -> Self {
        Self {
            kind: ItemKind::NewTask,
            title: format!("Add \u{201c}{text}\u{201d}"),
            subtitle: "to Todoist".to_owned(),
            target: text.to_owned(),
            keys: Vec::new(),
        }
    }

    /// `text` as typed after a hand keyword titled `keyword`.
    pub fn hand(text: &str, keyword: &str, command_line: &str) -> Self {
        Self {
            kind: ItemKind::Hand,
            title: text.to_owned(),
            subtitle: keyword.to_owned(),
            target: command_line.to_owned(),
            keys: Vec::new(),
        }
    }

    pub fn external(title: &str, subtitle: &str, keys: Vec<String>, command_line: &str) -> Self {
        Self {
            kind: ItemKind::External,
            title: title.to_owned(),
            subtitle: subtitle.to_owned(),
            target: command_line.to_owned(),
            keys,
        }
    }

    pub fn status(title: &str, subtitle: &str) -> Self {
        Self {
            kind: ItemKind::Status,
            title: title.to_owned(),
            subtitle: subtitle.to_owned(),
            target: String::new(),
            keys: Vec::new(),
        }
    }

    pub fn keyword(key: &str, title: &str) -> Self {
        Self {
            kind: ItemKind::Keyword,
            title: title.to_owned(),
            subtitle: String::new(),
            target: key.to_owned(),
            keys: vec![key.to_owned(), "Space".to_owned()],
        }
    }

    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            ItemKind::App => "Application",
            ItemKind::Folder => "Folder",
            ItemKind::File => "File",
            ItemKind::Command(_) | ItemKind::External | ItemKind::Hand => "Command",
            ItemKind::Login => "Login",
            ItemKind::Task | ItemKind::NewTask => "Task",
            ItemKind::Web => "Web",
            ItemKind::Calculation => "Calculator",
            ItemKind::Status => "Status",
            ItemKind::Keyword => "Keyword",
        }
    }

    /// Whether opening it should count towards listing it first. Searches and
    /// calculations are different every time, so they are not counted.
    pub fn is_counted(&self) -> bool {
        !matches!(
            self.kind,
            ItemKind::Web
                | ItemKind::Calculation
                | ItemKind::Status
                | ItemKind::Keyword
                | ItemKind::Hand
                | ItemKind::NewTask
        )
    }

    /// Whether it has a folder it can be shown in.
    pub fn is_on_disk(&self) -> bool {
        matches!(self.kind, ItemKind::File | ItemKind::Folder)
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
    use std::path::PathBuf;

    use super::*;
    use crate::paths::native;

    fn path(windows_path: &str) -> PathBuf {
        PathBuf::from(native(windows_path))
    }

    #[test]
    fn path_items_split_name_and_folder() {
        let item = Item::path(&path(r"D:\Docs\Report.pdf"), false);
        assert_eq!(item.kind, ItemKind::File);
        assert_eq!(item.title, "Report.pdf");
        assert_eq!(item.subtitle, native(r"D:\Docs"));
        assert_eq!(item.target, native(r"D:\Docs\Report.pdf"));
    }

    #[test]
    fn a_root_is_named_after_itself() {
        let root = if cfg!(windows) { r"D:\" } else { "/" };
        let item = Item::path(Path::new(root), true);
        assert_eq!(item.kind, ItemKind::Folder);
        assert_eq!(item.title, root);
        assert_eq!(item.subtitle, "");
    }

    #[test]
    fn usage_key_ignores_case_and_separates_kinds() {
        let file = Item::path(&path(r"D:\Docs\A.txt"), false);
        let same = Item::path(&path(r"d:\docs\a.TXT"), false);
        let folder = Item::path(&path(r"D:\Docs\A.txt"), true);
        assert_eq!(file.usage_key(), same.usage_key());
        assert_ne!(file.usage_key(), folder.usage_key());
    }

    #[test]
    fn only_lasting_items_are_counted_and_only_paths_have_a_folder() {
        let file = Item::path(Path::new(r"D:DocsA.txt"), false);
        let search = Item::web("Search the web for \"a\"", "google.com", "https://example.com/?q=a");
        let sum = Item::calculation("2 + 2", "4", "4");
        assert!(file.is_counted() && file.is_on_disk());
        assert!(Item::app("Notepad", "notepad").is_counted() && !Item::app("Notepad", "notepad").is_on_disk());
        assert!(!search.is_counted() && !search.is_on_disk());
        assert!(!sum.is_counted() && !sum.is_on_disk());
        assert_eq!((search.kind_label(), sum.kind_label()), ("Web", "Calculator"));
    }

    #[test]
    fn another_programs_command_is_counted_and_keeps_its_keys() {
        let keys = vec!["t".to_owned(), "p".to_owned()];
        let item = Item::external("Pomodoro start / pause", "toggle", keys, "run.exe t p");
        assert!(item.is_counted() && !item.is_on_disk());
        assert_eq!((item.kind_label(), item.target.as_str()), ("Command", "run.exe t p"));
        assert_eq!(item.keys, ["t", "p"]);
        assert!(Item::app("Notepad", "notepad").keys.is_empty());
    }

    #[test]
    fn every_command_has_text() {
        for command in Command::ALL {
            let item = Item::command(command);
            assert!(!item.title.is_empty() && !item.subtitle.is_empty());
        }
    }

    #[test]
    fn only_commands_that_cannot_be_undone_ask_first() {
        let asking: Vec<Command> = Command::ALL.into_iter().filter(|command| command.question().is_some()).collect();
        let expected =
            [Command::ClearClipboard, Command::Restart, Command::ShutDown, Command::SignOut, Command::EmptyRecycleBin];
        assert_eq!(asking, expected);
    }
}
