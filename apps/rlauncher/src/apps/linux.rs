//! The installed apps on Linux: the desktop entries in the XDG data folders,
//! which every app menu lists. An app's target is the path of its entry,
//! read again when it is opened or its icon is wanted, so the catalog holds
//! nothing that can go stale.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use walkdir::WalkDir;

use super::tidy;
use crate::item::Item;
use crate::paths;

/// What one `.desktop` file says, as far as a launcher cares.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesktopEntry {
    pub name: String,
    pub exec: String,
    pub icon: String,
    pub terminal: bool,
    /// The folder the app starts in, when the entry names one.
    pub working_folder: String,
    kind: String,
    try_exec: String,
    no_display: bool,
    hidden: bool,
    only_show_in: Vec<String>,
    not_show_in: Vec<String>,
}

/// Every app the menus would list, sorted by name.
pub fn installed() -> Result<Vec<Item>> {
    let desktops = current_desktops();
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for folder in application_folders() {
        for (id, file) in entries_in(&folder) {
            // The first folder to have an id decides it, even when its entry
            // hides the app: that is how a user's own copy hides a system one.
            if !seen.insert(id) {
                continue;
            }
            if let Some(entry) = DesktopEntry::read(&file).filter(|entry| entry.is_listed(&desktops)) {
                apps.push(Item::app(&entry.name, &file.to_string_lossy()));
            }
        }
    }
    Ok(tidy(apps))
}

/// The user's own folder first, then the system's, as the XDG specification
/// orders them.
fn application_folders() -> Vec<PathBuf> {
    let user = paths::xdg_folder("XDG_DATA_HOME", ".local/share");
    let system = env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty());
    let system = system.unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    let system = system.split(':').filter(|dir| dir.starts_with('/')).map(PathBuf::from);
    std::iter::once(user).chain(system).map(|dir| dir.join("applications")).collect()
}

/// Each entry under `folder` with its id: the path below the folder, with
/// slashes as dashes (`kde/okular.desktop` is `kde-okular.desktop`).
fn entries_in(folder: &Path) -> Vec<(String, PathBuf)> {
    let files = WalkDir::new(folder).follow_links(true).into_iter().filter_map(Result::ok);
    let entries =
        files.filter(|file| file.file_type().is_file() && file.path().extension() == Some("desktop".as_ref()));
    let mut found: Vec<(String, PathBuf)> = entries
        .filter_map(|file| {
            let relative = file.path().strip_prefix(folder).ok()?;
            Some((relative.to_string_lossy().replace('/', "-"), file.into_path()))
        })
        .collect();
    found.sort();
    found
}

/// `XDG_CURRENT_DESKTOP` names the desktop, for entries shown only in some.
fn current_desktops() -> Vec<String> {
    let names = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    names.split(':').filter(|name| !name.is_empty()).map(str::to_owned).collect()
}

impl DesktopEntry {
    pub fn read(file: &Path) -> Option<Self> {
        Some(Self::parse(&fs::read_to_string(file).ok()?, &languages()))
    }

    /// Reads the `[Desktop Entry]` group. A name in one of `languages` wins
    /// over the plain one, the first language first.
    fn parse(text: &str, languages: &[String]) -> Self {
        let mut entry = Self::default();
        let mut name_rank = usize::MAX;
        let mut in_main_group = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_main_group = line == "[Desktop Entry]";
                continue;
            }
            let Some((key, value)) = line.split_once('=').filter(|_| in_main_group && !line.starts_with('#')) else {
                continue;
            };
            let (key, value) = (key.trim(), unescape(value.trim()));
            if let Some(rank) = name_rank_of(key, languages).filter(|rank| *rank < name_rank) {
                name_rank = rank;
                entry.name = value;
                continue;
            }
            match key {
                "Type" => entry.kind = value,
                "Exec" => entry.exec = value,
                "TryExec" => entry.try_exec = value,
                "Icon" => entry.icon = value,
                "Path" => entry.working_folder = value,
                "Terminal" => entry.terminal = value == "true",
                "NoDisplay" => entry.no_display = value == "true",
                "Hidden" => entry.hidden = value == "true",
                "OnlyShowIn" => entry.only_show_in = list(&value),
                "NotShowIn" => entry.not_show_in = list(&value),
                _ => {}
            }
        }
        entry
    }

    /// Whether a menu on one of `desktops` would show it.
    fn is_listed(&self, desktops: &[String]) -> bool {
        let shown_here = self.only_show_in.is_empty() || self.only_show_in.iter().any(|name| desktops.contains(name));
        let hidden_here = self.not_show_in.iter().any(|name| desktops.contains(name));
        self.kind == "Application"
            && !self.no_display
            && !self.hidden
            && !self.name.is_empty()
            && !self.exec.is_empty()
            && shown_here
            && !hidden_here
            && (self.try_exec.is_empty() || find_program(&self.try_exec).is_some())
    }

    /// The command to run for the entry in `file`, ready for `sh -c`: in its
    /// working folder and, for a terminal app, inside a terminal.
    pub fn command_line(&self, file: &Path) -> Result<String> {
        let arguments = self.arguments(file);
        ensure!(!arguments.is_empty(), "{} has no command to run", file.display());
        let arguments = if self.terminal { in_terminal(arguments)? } else { arguments };
        let command = arguments.iter().map(|argument| shell_quote(argument)).collect::<Vec<_>>().join(" ");
        Ok(match self.working_folder.as_str() {
            "" => command,
            folder => format!("cd {} && exec {command}", shell_quote(folder)),
        })
    }

    /// The `Exec` line split into arguments, its field codes filled in. A
    /// launcher opens no files with the app, so the codes for them go.
    fn arguments(&self, file: &Path) -> Vec<String> {
        let mut arguments = Vec::new();
        for argument in exec_words(&self.exec) {
            match argument.as_str() {
                "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
                "%i" if self.icon.is_empty() => {}
                "%i" => arguments.extend(["--icon".to_owned(), self.icon.clone()]),
                _ => arguments.push(fill_field_codes(&argument, &self.name, file)),
            }
        }
        arguments
    }
}

/// `Name[de_DE]` ranks above `Name[de]`, which ranks above `Name`.
fn name_rank_of(key: &str, languages: &[String]) -> Option<usize> {
    if key == "Name" {
        return Some(languages.len());
    }
    let language = key.strip_prefix("Name[")?.strip_suffix(']')?;
    languages.iter().position(|wanted| wanted == language)
}

/// The languages to look for a name in, from the locale: `de_DE.UTF-8@euro`
/// gives `de_DE@euro`, `de_DE`, `de@euro` and `de`.
fn languages() -> Vec<String> {
    let locale =
        ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| env::var(name).ok().filter(|v| !v.is_empty()));
    locale.map(|locale| languages_of(&locale)).unwrap_or_default()
}

fn languages_of(locale: &str) -> Vec<String> {
    let (rest, modifier) = locale.split_once('@').map_or((locale, None), |(rest, modifier)| (rest, Some(modifier)));
    let rest = rest.split_once('.').map_or(rest, |(before, _)| before);
    let language = rest.split_once('_').map_or(rest, |(language, _)| language);
    let mut wanted = Vec::new();
    for base in [rest, language] {
        if let Some(modifier) = modifier {
            wanted.push(format!("{base}@{modifier}"));
        }
        wanted.push(base.to_owned());
    }
    wanted.dedup();
    wanted.retain(|language| !language.is_empty() && language != "C" && language != "POSIX");
    wanted
}

/// The escapes a desktop entry's values may hold.
fn unescape(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            text.push(character);
            continue;
        }
        match characters.next() {
            Some('s') => text.push(' '),
            Some('n') => text.push('\n'),
            Some('t') => text.push('\t'),
            Some('r') => text.push('\r'),
            Some(other) => {
                // `\;` keeps a semicolon inside a list item; anything else is kept as written.
                if other != ';' && other != '\\' {
                    text.push('\\');
                }
                text.push(other);
            }
            None => text.push('\\'),
        }
    }
    text
}

fn list(value: &str) -> Vec<String> {
    value.split(';').filter(|item| !item.is_empty()).map(str::to_owned).collect()
}

/// Splits an `Exec` line the way the specification quotes it: words apart by
/// spaces, a double-quoted word may hold spaces, and inside quotes a
/// backslash keeps `"`, `` ` ``, `$` and `\` as they are.
fn exec_words(exec: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut has_word) = (false, false);
    let mut characters = exec.chars();
    while let Some(character) = characters.next() {
        match character {
            '"' => {
                quoted = !quoted;
                has_word = true;
            }
            '\\' if quoted => word.extend(characters.next()),
            ' ' | '\t' if !quoted => {
                if has_word {
                    words.push(std::mem::take(&mut word));
                    has_word = false;
                }
            }
            _ => {
                word.push(character);
                has_word = true;
            }
        }
    }
    if has_word {
        words.push(word);
    }
    words
}

/// The codes that may sit inside a word: `%c` is the name, `%k` the entry's
/// own file and `%%` a percent sign. Codes for files to open are dropped.
fn fill_field_codes(word: &str, name: &str, file: &Path) -> String {
    let mut filled = String::with_capacity(word.len());
    let mut characters = word.chars();
    while let Some(character) = characters.next() {
        if character != '%' {
            filled.push(character);
            continue;
        }
        match characters.next() {
            Some('%') => filled.push('%'),
            Some('c') => filled.push_str(name),
            Some('k') => filled.push_str(&file.to_string_lossy()),
            Some(_) => {}
            None => filled.push('%'),
        }
    }
    filled
}

/// Wraps a command in the user's terminal: `xdg-terminal-exec` when it is
/// installed, which is the standard way to name a default terminal, else
/// `$TERMINAL`, else the first of the common ones that is installed.
fn in_terminal(command: Vec<String>) -> Result<Vec<String>> {
    let mut wrapped = terminal_prefix()?;
    wrapped.extend(command);
    Ok(wrapped)
}

fn terminal_prefix() -> Result<Vec<String>> {
    let owned = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
    if find_program("xdg-terminal-exec").is_some() {
        return Ok(owned(&["xdg-terminal-exec"]));
    }
    if let Some(terminal) = env::var("TERMINAL").ok().filter(|terminal| find_program(terminal).is_some()) {
        return Ok(vec![terminal, "-e".to_owned()]);
    }
    let known: [&[&str]; 7] = [
        &["kitty", "--"],
        &["foot", "--"],
        &["ghostty", "-e"],
        &["alacritty", "-e"],
        &["wezterm", "start", "--"],
        &["konsole", "-e"],
        &["gnome-terminal", "--"],
    ];
    let found = known.into_iter().find(|words| find_program(words[0]).is_some());
    found
        .map(owned)
        .ok_or_else(|| anyhow::anyhow!("No terminal to run this app in: install xdg-terminal-exec or set $TERMINAL"))
}

/// A program named by path, or found on `PATH`.
pub fn find_program(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        return Some(PathBuf::from(program)).filter(|path| is_executable(path));
    }
    let search = env::var_os("PATH")?;
    env::split_paths(&search).map(|folder| folder.join(program)).find(|path| is_executable(path))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

/// Quotes a word for `sh` so it reaches the program exactly as it is.
pub fn shell_quote(word: &str) -> String {
    let plain = !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c));
    if plain { word.to_owned() } else { format!("'{}'", word.replace('\'', r"'\''")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIREFOX: &str = "\
[Desktop Entry]
Version=1.0
Name=Firefox
Name[de]=Firefox-Browser
Name[pt_BR]=Navegador Firefox
GenericName=Web Browser
Exec=firefox %u
Icon=firefox
Terminal=false
Type=Application
Categories=Network;WebBrowser;

[Desktop Action new-private-window]
Name=New Private Window
Exec=firefox --private-window %u
";

    fn parse(text: &str) -> DesktopEntry {
        DesktopEntry::parse(text, &[])
    }

    fn entry(lines: &str) -> DesktopEntry {
        parse(&format!("[Desktop Entry]\nType=Application\nName=App\n{lines}"))
    }

    fn words(exec: &str) -> Vec<String> {
        exec_words(exec)
    }

    #[test]
    fn the_main_group_is_read_and_actions_are_not() {
        let firefox = parse(FIREFOX);
        assert_eq!(
            (firefox.name.as_str(), firefox.exec.as_str(), firefox.icon.as_str()),
            ("Firefox", "firefox %u", "firefox")
        );
        assert!(!firefox.terminal && firefox.is_listed(&[]));
    }

    #[test]
    fn a_name_in_the_users_language_wins() {
        assert_eq!(DesktopEntry::parse(FIREFOX, &languages_of("de_DE.UTF-8")).name, "Firefox-Browser");
        assert_eq!(DesktopEntry::parse(FIREFOX, &languages_of("pt_BR.UTF-8")).name, "Navegador Firefox");
        assert_eq!(DesktopEntry::parse(FIREFOX, &languages_of("fr_FR.UTF-8")).name, "Firefox");
    }

    #[test]
    fn languages_go_from_the_most_to_the_least_exact() {
        assert_eq!(languages_of("de_DE.UTF-8@euro"), ["de_DE@euro", "de_DE", "de@euro", "de"]);
        assert_eq!(languages_of("en_US.UTF-8"), ["en_US", "en"]);
        assert!(languages_of("C.UTF-8").is_empty() && languages_of("POSIX").is_empty());
    }

    #[test]
    fn hidden_and_foreign_entries_are_not_listed() {
        assert!(!entry("Exec=x\nNoDisplay=true").is_listed(&[]));
        assert!(!entry("Exec=x\nHidden=true").is_listed(&[]));
        assert!(!entry("").is_listed(&[]), "nothing to run");
        assert!(!parse("[Desktop Entry]\nType=Link\nName=Site\nURL=https://example.com").is_listed(&[]));
        let hyprland = ["Hyprland".to_owned()];
        assert!(!entry("Exec=x\nOnlyShowIn=GNOME;KDE;").is_listed(&hyprland));
        assert!(entry("Exec=x\nOnlyShowIn=GNOME;Hyprland;").is_listed(&hyprland));
        assert!(!entry("Exec=x\nNotShowIn=Hyprland;").is_listed(&hyprland));
        assert!(!entry("Exec=x\nTryExec=rlauncher-no-such-program").is_listed(&[]));
        assert!(entry("Exec=x\nTryExec=sh").is_listed(&[]));
    }

    #[test]
    fn values_are_unescaped() {
        assert_eq!(unescape(r"a\sb\tc\\d\;e"), "a b\tc\\d;e");
        assert_eq!(unescape(r"C:\x"), r"C:\x");
    }

    #[test]
    fn exec_lines_split_into_words_with_quotes_and_escapes() {
        assert_eq!(words("firefox %u"), ["firefox", "%u"]);
        assert_eq!(words(r#""/opt/My App/run" --flag "a b""#), ["/opt/My App/run", "--flag", "a b"]);
        assert_eq!(words(r#"sh -c "echo \"hi\" \$HOME \\ done""#), ["sh", "-c", r#"echo "hi" $HOME \ done"#]);
        assert_eq!(words(r#"app """#), ["app", ""]);
        assert!(words("   ").is_empty());
    }

    #[test]
    fn field_codes_for_files_go_and_the_others_are_filled_in() {
        let file = Path::new("/usr/share/applications/app.desktop");
        let app = entry("Exec=app %U --name=%c --entry %k --icon-flag %i 100%% %f\nIcon=app-icon");
        assert_eq!(
            app.arguments(file),
            [
                "app",
                "--name=App",
                "--entry",
                "/usr/share/applications/app.desktop",
                "--icon-flag",
                "--icon",
                "app-icon",
                "100%"
            ]
        );
        assert_eq!(entry("Exec=app %i").arguments(file), ["app"], "no icon, no --icon");
    }

    #[test]
    fn the_command_line_quotes_each_word_and_starts_in_the_working_folder() {
        let file = Path::new("/x.desktop");
        let app = entry("Exec=\"/opt/My App/run\" it's\nPath=/srv/my data");
        assert_eq!(app.command_line(file).unwrap(), r"cd '/srv/my data' && exec '/opt/My App/run' 'it'\''s'");
        assert_eq!(entry("Exec=firefox %u").command_line(file).unwrap(), "firefox");
        assert!(entry("Exec=%f").command_line(file).is_err());
    }

    #[test]
    fn shell_quoting_survives_any_text() {
        for word in ["plain", "with space", "it's", "$HOME", "a\"b", "", "*", "new\nline"] {
            let output = std::process::Command::new("sh")
                .arg("-c")
                .arg(format!("printf %s {}", shell_quote(word)))
                .output()
                .unwrap();
            assert_eq!(String::from_utf8(output.stdout).unwrap(), word);
        }
    }

    #[test]
    fn a_users_entry_hides_the_system_one_with_the_same_id() {
        let (user, system) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::create_dir_all(system.path().join("kde")).unwrap();
        fs::write(
            user.path().join("app.desktop"),
            "[Desktop Entry]\nType=Application\nName=App\nExec=app\nHidden=true",
        )
        .unwrap();
        fs::write(system.path().join("app.desktop"), "[Desktop Entry]\nType=Application\nName=App\nExec=app").unwrap();
        fs::write(
            system.path().join("kde").join("okular.desktop"),
            "[Desktop Entry]\nType=Application\nName=Okular\nExec=okular",
        )
        .unwrap();
        let ids: Vec<String> = entries_in(system.path()).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["app.desktop", "kde-okular.desktop"]);
    }

    #[test]
    fn programs_are_found_on_the_path() {
        assert!(find_program("sh").is_some());
        assert!(find_program("/bin/sh").is_some());
        assert!(find_program("rlauncher-no-such-program").is_none());
    }
}
