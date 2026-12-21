//! The config file: its shape, its defaults, and loading it without ever
//! failing, because a launcher that refuses to start over a typo is useless.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Deserializer};

use crate::keywords::{self, Keyword};
use crate::paths;
use crate::web::SearchUrl;

/// Written on first run, so every option is documented where it is edited.
/// Each system has its own, since paths and keys are written differently.
#[cfg(windows)]
pub const DEFAULT_CONFIG: &str = include_str!("../config.default.toml");
#[cfg(target_os = "linux")]
pub const DEFAULT_CONFIG: &str = include_str!("../config.default.linux.toml");

const MIN_WINDOW_WIDTH: f32 = 420.0;
const MIN_WINDOW_HEIGHT: f32 = 240.0;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub hotkeys: HotkeyConfig,
    pub files: FilesConfig,
    pub commands: CommandsConfig,
    pub clipboard: ClipboardConfig,
    pub window: WindowConfig,
    pub web: WebConfig,
    pub theme: ThemeConfig,
    pub general: GeneralConfig,
    pub bitwarden: BitwardenConfig,
    /// Written as `[[keywords]]`, one table per keyword. A file that lists
    /// any replaces the default ones.
    pub keywords: Vec<Keyword>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkeys: HotkeyConfig::default(),
            files: FilesConfig::default(),
            commands: CommandsConfig::default(),
            clipboard: ClipboardConfig::default(),
            window: WindowConfig::default(),
            web: WebConfig::default(),
            theme: ThemeConfig::default(),
            general: GeneralConfig::default(),
            bitwarden: BitwardenConfig::default(),
            keywords: keywords::defaults(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HotkeyConfig {
    pub launcher: String,
    pub clipboard: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FilesConfig {
    pub folders: Vec<String>,
    pub max_depth: usize,
    pub exclude: Vec<String>,
    pub include_hidden: bool,
    pub max_entries: usize,
    pub refresh_minutes: u64,
}

/// JSON files in which other programs list commands for the launcher.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CommandsConfig {
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClipboardConfig {
    pub enabled: bool,
    pub max_entries: usize,
    pub max_text_kb: usize,
    pub max_image_megapixels: usize,
    pub paste_on_select: bool,
}

/// The vault behind the pw keyword, and the item in it that holds the
/// Todoist token for the todo keyword, the same one rTasks reads.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BitwardenConfig {
    pub port: u16,
    pub todoist_item: String,
    pub clear_after_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowConfig {
    pub width: f32,
    pub height: f32,
    pub max_results: usize,
    pub close_on_focus_loss: bool,
    pub compact: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WebConfig {
    pub search_url: SearchUrl,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeConfig {
    /// Take the colours from the system; the ones below are then the dark
    /// look, used when the system names only dark or light.
    pub follow_system: bool,
    pub background: Rgb,
    pub surface: Rgb,
    pub border: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
}

/// Every colour the window is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Colours {
    pub background: Rgb,
    /// The selected row.
    pub surface: Rgb,
    pub border: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    #[serde(default = "Colours::default_warning")]
    pub warning: Rgb,
}

impl Colours {
    fn default_warning() -> Rgb {
        Rgb(0xf7, 0x76, 0x8e)
    }
}

impl ThemeConfig {
    /// The colours written in the config.
    pub fn colours(&self) -> Colours {
        Colours {
            background: self.background,
            surface: self.surface,
            border: self.border,
            text: self.text,
            muted: self.muted,
            accent: self.accent,
            warning: Colours::default_warning(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GeneralConfig {
    pub start_at_login: bool,
}

/// A colour written as `#rrggbb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self { launcher: "Alt+Space".to_owned(), clipboard: "Alt+Shift+V".to_owned() }
    }
}

impl Default for FilesConfig {
    fn default() -> Self {
        Self {
            folders: if cfg!(windows) {
                owned(&[r"~\Desktop", r"~\Documents", r"~\Downloads"])
            } else {
                owned(&["~/Desktop", "~/Documents", "~/Downloads"])
            },
            max_depth: 5,
            exclude: owned(&[".git", "node_modules", "target", "__pycache__", ".venv", "dist", "build"]),
            include_hidden: false,
            max_entries: 200_000,
            refresh_minutes: 10,
        }
    }
}

/// Where the dotfiles' leader keys list their commands.
impl Default for CommandsConfig {
    fn default() -> Self {
        let file =
            if cfg!(windows) { r"~\.config\leader-keys\commands.json" } else { "~/.config/leader-keys/commands.json" };
        Self { files: owned(&[file]) }
    }
}

impl Default for ClipboardConfig {
    fn default() -> Self {
        Self { enabled: true, max_entries: 300, max_text_kb: 512, max_image_megapixels: 40, paste_on_select: true }
    }
}

impl Default for BitwardenConfig {
    fn default() -> Self {
        Self { port: 8087, todoist_item: "Todoist API token".to_owned(), clear_after_seconds: 30 }
    }
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self { width: 760.0, height: 480.0, max_results: 60, close_on_focus_loss: true, compact: true }
    }
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            follow_system: true,
            background: Rgb(0x1a, 0x1b, 0x26),
            surface: Rgb(0x29, 0x2e, 0x42),
            border: Rgb(0x3b, 0x42, 0x61),
            text: Rgb(0xc0, 0xca, 0xf5),
            muted: Rgb(0x73, 0x7a, 0xa2),
            accent: Rgb(0x7a, 0xa2, 0xf7),
        }
    }
}

fn owned(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

impl FilesConfig {
    /// The search folders as real paths, without blanks or repeats.
    pub fn roots(&self) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        for folder in self.folders.iter().filter(|folder| !folder.trim().is_empty()) {
            let root = paths::expand(folder);
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
        roots
    }
}

impl Rgb {
    pub fn parse(text: &str) -> Result<Self, String> {
        let invalid = || format!("\"{text}\" is not a colour like #1a2b3c");
        let digits = text.trim().strip_prefix('#').ok_or_else(invalid)?;
        if digits.len() != 6 || !digits.is_ascii() {
            return Err(invalid());
        }
        let channel = |start: usize| u8::from_str_radix(&digits[start..start + 2], 16);
        match (channel(0), channel(2), channel(4)) {
            (Ok(red), Ok(green), Ok(blue)) => Ok(Self(red, green, blue)),
            _ => Err(invalid()),
        }
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|error| describe(text, &error))?;
        keywords::check(&config.keywords)?;
        Ok(config.sanitized())
    }

    /// Pulls values that would break the window or the index back into range.
    fn sanitized(mut self) -> Self {
        self.window.width = finite_at_least(self.window.width, MIN_WINDOW_WIDTH);
        self.window.height = finite_at_least(self.window.height, MIN_WINDOW_HEIGHT);
        self.window.max_results = self.window.max_results.max(1);
        self.files.refresh_minutes = self.files.refresh_minutes.max(1);
        self
    }
}

/// One line that fits the window's banner: where the mistake is and what it is.
fn describe(text: &str, error: &toml::de::Error) -> String {
    let message = error.message().lines().next().unwrap_or_default();
    match error.span() {
        Some(span) => format!("line {}: {message}", line_number(text, span.start)),
        None => message.to_owned(),
    }
}

/// The 1-based line that byte `offset` of `text` falls on.
fn line_number(text: &str, offset: usize) -> usize {
    let before = &text.as_bytes()[..offset.min(text.len())];
    before.iter().filter(|byte| **byte == b'\n').count() + 1
}

fn finite_at_least(value: f32, minimum: f32) -> f32 {
    if value.is_finite() { value.max(minimum) } else { minimum }
}

/// A config together with anything the user should be told about it.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedConfig {
    pub config: Config,
    pub warning: Option<String>,
}

/// Reads the config, creating it with the documented defaults on first run.
pub fn load_or_create(path: &Path) -> LoadedConfig {
    if !path.exists() {
        return LoadedConfig { config: Config::default(), warning: write_default(path).err() };
    }
    match read(path) {
        Ok(config) => LoadedConfig { config, warning: None },
        Err(problem) => LoadedConfig {
            config: Config::default(),
            warning: Some(format!("config.toml ignored, using defaults: {problem}")),
        },
    }
}

fn read(path: &Path) -> Result<Config, String> {
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    Config::parse(&text)
}

fn write_default(path: &Path) -> Result<(), String> {
    let describe = |error: std::io::Error| format!("could not create {}: {error}", path.display());
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(describe)?;
    }
    fs::write(path, DEFAULT_CONFIG).map_err(describe)
}

/// When the config file last changed, to notice an edit.
pub fn modified_at(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|metadata| metadata.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_file_matches_default_values() {
        assert_eq!(Config::parse(DEFAULT_CONFIG).unwrap(), Config::default());
    }

    #[test]
    fn empty_file_is_all_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn partial_file_keeps_other_defaults() {
        let config = Config::parse("[files]\nfolders = ['D:\\Projects']\nmax_depth = 2").unwrap();
        assert_eq!(config.files.folders, vec![r"D:\Projects".to_owned()]);
        assert_eq!(config.files.max_depth, 2);
        assert_eq!(config.files.exclude, FilesConfig::default().exclude);
        assert_eq!(config.hotkeys, HotkeyConfig::default());
    }

    #[test]
    fn unknown_keys_are_reported() {
        let problem = Config::parse("[files]\nfolder = ['x']").unwrap_err();
        assert!(problem.contains("folder"), "{problem}");
    }

    #[test]
    fn mistakes_are_described_in_one_line_with_their_line_number() {
        let problem =
            Config::parse("[hotkeys]\nlauncher = \"Alt+Space\"\n\n[files]\nmax_depth = \"deep\"").unwrap_err();
        assert!(problem.starts_with("line 5: "), "{problem}");
        assert!(!problem.contains('\n'), "{problem}");
        assert!(Config::parse("[files\nfolders = 3").unwrap_err().starts_with("line 1: "));
    }

    #[test]
    fn line_numbers_count_from_one_and_survive_a_bad_offset() {
        assert_eq!(line_number("a\nb\nc", 0), 1);
        assert_eq!(line_number("a\nb\nc", 2), 2);
        assert_eq!(line_number("a\nb\nc", 4), 3);
        assert_eq!(line_number("a\nb", 999), 2);
    }

    #[test]
    fn wrong_types_are_reported() {
        assert!(Config::parse("[files]\nmax_depth = \"deep\"").is_err());
        assert!(Config::parse("[files]\nmax_depth = -1").is_err());
    }

    #[test]
    fn colours_parse_and_reject_garbage() {
        assert_eq!(Rgb::parse("#7AA2f7"), Ok(Rgb(0x7a, 0xa2, 0xf7)));
        assert_eq!(Rgb::parse(" #000000 "), Ok(Rgb(0, 0, 0)));
        for bad in ["7aa2f7", "#7aa2f", "#7aa2f7ff", "#gggggg", "#ééé", ""] {
            assert!(Rgb::parse(bad).is_err(), "{bad} should be rejected");
        }
        assert!(Config::parse("[theme]\naccent = \"blue\"").is_err());
    }

    #[test]
    fn search_address_is_read_and_a_bad_one_is_reported_with_its_line() {
        let config = Config::parse(
            "[web]
search_url = 'https://duckduckgo.com/?q={query}'",
        )
        .unwrap();
        assert_eq!(config.web.search_url, SearchUrl::parse("https://duckduckgo.com/?q={query}").unwrap());
        let problem = Config::parse(
            "[web]
search_url = 'calc.exe'",
        )
        .unwrap_err();
        assert!(problem.starts_with("line 2: ") && problem.contains("search address"), "{problem}");
    }

    #[test]
    fn keywords_replace_the_default_ones_and_a_repeated_key_is_reported() {
        let one = "[[keywords]]\nkey = 'gh'\ntitle = 'GitHub'\nurl = 'https://github.com/search?q={query}'\n";
        let config = Config::parse(one).unwrap();
        assert_eq!(config.keywords.iter().map(|keyword| keyword.key.as_str()).collect::<Vec<_>>(), ["gh"]);
        assert!(Config::parse(&format!("{one}{one}")).unwrap_err().contains("twice"));
        let problem = Config::parse("[general]\n\n[[keywords]]\nkey = 'gh'\ntitle = 'GitHub'").unwrap_err();
        assert!(
            problem.starts_with("line 3: ") && problem.contains("needs a url, a scope, a list or a run"),
            "{problem}"
        );
    }

    #[test]
    fn window_values_are_clamped() {
        let config = Config::parse("[window]\nwidth = 1\nheight = 0\nmax_results = 0").unwrap();
        assert_eq!(config.window.width, MIN_WINDOW_WIDTH);
        assert_eq!(config.window.height, MIN_WINDOW_HEIGHT);
        assert_eq!(config.window.max_results, 1);
        let config = Config::parse("[window]\nwidth = nan\nheight = inf").unwrap();
        assert_eq!(config.window.width, MIN_WINDOW_WIDTH);
        assert_eq!(config.window.height, MIN_WINDOW_HEIGHT);
    }

    #[test]
    fn roots_expand_and_drop_blanks_and_repeats() {
        let (a, b) = (paths::native(r"C:\a"), paths::native(r"C:\b"));
        let files = FilesConfig {
            folders: vec![a.clone(), String::new(), "  ".to_owned(), a.clone(), b.clone()],
            ..FilesConfig::default()
        };
        assert_eq!(files.roots(), vec![PathBuf::from(a), PathBuf::from(b)]);
    }

    #[test]
    fn first_run_writes_the_default_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("nested").join("config.toml");
        let loaded = load_or_create(&path);
        assert_eq!(loaded.config, Config::default());
        assert_eq!(loaded.warning, None);
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_CONFIG);
    }

    #[test]
    fn broken_file_falls_back_with_a_warning_and_is_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[files\nfolders =").unwrap();
        let loaded = load_or_create(&path);
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.warning.unwrap().contains("config.toml ignored"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "[files\nfolders =");
    }

    #[test]
    fn existing_file_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[clipboard]\nenabled = false").unwrap();
        let loaded = load_or_create(&path);
        assert!(!loaded.config.clipboard.enabled);
        assert_eq!(loaded.warning, None);
    }
}
