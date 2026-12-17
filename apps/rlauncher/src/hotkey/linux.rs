//! On Hyprland a program cannot grab keys for itself; the compositor owns
//! them. rLauncher asks Hyprland to bind each hotkey to a command that runs
//! rLauncher again, and that second process tells the running one through a
//! socket. Hyprland forgets binds made this way when its config is reloaded,
//! so rLauncher listens for reloads and binds them again.
//!
//! The binds stay when rLauncher quits, so the hotkey starts it again.

use std::env;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::{Hotkey, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, Remote, VK_F1, is_function_key, parse};
use crate::apps::linux::shell_quote;
use crate::config::HotkeyConfig;
use crate::events::{Mode, UiEvent, UiSender};
use crate::hyprland::{self, Hyprland, lua_string};
use crate::{log, paths, window};

/// A second process says what it wants at once; this only guards against
/// one that connects and says nothing.
const READ_TIMEOUT: Duration = Duration::from_secs(1);
/// How long to wait before listening again after Hyprland's event socket
/// closes, as it does while Hyprland restarts.
const RECONNECT_DELAY: Duration = Duration::from_secs(2);

/// Passes `remote` to the running instance. False when there is none.
pub fn send_to_running_instance(remote: Remote) -> bool {
    let Ok(mut socket) = UnixStream::connect(socket_path()) else { return false };
    socket.write_all(message(remote).as_bytes()).is_ok()
}

/// Whether an rLauncher with the same home is already running.
pub fn is_running() -> bool {
    UnixStream::connect(socket_path()).is_ok()
}

/// One socket per instance in the runtime folder. A home path can be longer
/// than a socket's name may be, so a copy with its own home is named by a
/// hash of it.
fn socket_path() -> PathBuf {
    let name = match paths::is_default_instance() {
        true => "rLauncher.sock".to_owned(),
        false => format!("rLauncher-{:016x}.sock", fnv1a(paths::instance_id().as_bytes())),
    };
    paths::runtime_dir().join(name)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
}

fn message(remote: Remote) -> String {
    match remote {
        Remote::Toggle(mode) => format!("toggle {}\n", mode.index()),
        Remote::Quit => "quit\n".to_owned(),
    }
}

fn read_message(line: &str) -> Option<Remote> {
    match line.trim().split_once(' ') {
        Some(("toggle", index)) => Mode::from_index(index.parse().ok()?).map(Remote::Toggle),
        None if line.trim() == "quit" => Some(Remote::Quit),
        _ => None,
    }
}

/// Owns the listener threads; they end with the process.
pub struct HotkeyService {
    binds: Arc<Binds>,
}

impl HotkeyService {
    /// Starts listening and returns once the socket is open, so a second
    /// process can find this one from then on.
    pub fn start(hotkeys: HotkeyConfig, ui: UiSender) -> Self {
        listen(ui.clone());
        let binds = Arc::new(Binds { wanted: Mutex::new(hotkeys), bound: Mutex::new(Vec::new()), ui });
        binds.bind_all();
        let watched = Arc::clone(&binds);
        thread::spawn(move || watch_reloads(&watched));
        Self { binds }
    }

    /// Swaps the bound hotkeys for the ones in `hotkeys`.
    pub fn rebind(&self, hotkeys: &HotkeyConfig) {
        *self.binds.wanted.lock().unwrap() = hotkeys.clone();
        self.binds.unbind_all();
        self.binds.bind_all();
    }
}

/// Opens the socket, taking over one a crashed rLauncher left behind.
fn listen(ui: UiSender) {
    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(problem) => return log::warn(format!("no socket for a second rLauncher at {}: {problem}", path.display())),
    };
    thread::spawn(move || {
        for socket in listener.incoming().map_while(Result::ok) {
            if let Some(remote) = receive(socket) {
                handle(remote, &ui);
            }
        }
    });
}

fn receive(socket: UnixStream) -> Option<Remote> {
    socket.set_read_timeout(Some(READ_TIMEOUT)).ok()?;
    let mut line = String::new();
    BufReader::new(socket).read_line(&mut line).ok()?;
    read_message(&line)
}

/// A hidden window is brought forward here, at once, rather than when the
/// window's own thread gets to it; see `window::linux`.
fn handle(remote: Remote, ui: &UiSender) {
    match remote {
        Remote::Toggle(mode) => {
            let previous_window = window::foreground_window();
            window::bring_forward();
            ui.send(UiEvent::Toggle { mode, previous_window });
        }
        Remote::Quit => ui.send(UiEvent::Quit),
    }
}

/// The hotkeys the config asks for, and the ones Hyprland has now.
struct Binds {
    wanted: Mutex<HotkeyConfig>,
    bound: Mutex<Vec<String>>,
    ui: UiSender,
}

impl Binds {
    /// Binds both hotkeys and reports what went wrong.
    fn bind_all(&self) {
        let hotkeys = self.wanted.lock().unwrap().clone();
        let wanted = [(Mode::Launcher, &hotkeys.launcher), (Mode::Clipboard, &hotkeys.clipboard)];
        let wanted: Vec<(Mode, &String)> = wanted.into_iter().filter(|(_, text)| !text.trim().is_empty()).collect();
        if wanted.is_empty() {
            return self.ui.send(UiEvent::HotkeyProblems(Vec::new()));
        }
        let hyprland = match Hyprland::connect() {
            Ok(hyprland) => hyprland,
            Err(_) => {
                let problem =
                    "Hotkeys need Hyprland; elsewhere, bind rLauncher --launcher in your compositor".to_owned();
                return self.ui.send(UiEvent::HotkeyProblems(vec![problem]));
            }
        };
        let problems = wanted.into_iter().filter_map(|(mode, text)| self.bind(&hyprland, mode, text).err()).collect();
        self.ui.send(UiEvent::HotkeyProblems(problems));
    }

    fn bind(&self, hyprland: &Hyprland, mode: Mode, text: &str) -> Result<(), String> {
        let Some(hotkey) = parse(text).map_err(|problem| format!("Hotkey {problem}"))? else {
            return Ok(());
        };
        let keys = bind_keys(hotkey).ok_or_else(|| format!("Hotkey {text} has no Hyprland name"))?;
        let command = command_line(mode).map_err(|problem| format!("Hotkey {text}: {problem}"))?;
        let bind = format!("hl.bind({}, hl.dsp.exec_cmd({}))", lua_string(&keys), lua_string(&command));
        hyprland.eval(&bind).map_err(|problem| format!("Hotkey {text} was refused: {problem}"))?;
        self.bound.lock().unwrap().push(keys);
        Ok(())
    }

    fn unbind_all(&self) {
        let bound = std::mem::take(&mut *self.bound.lock().unwrap());
        let Ok(hyprland) = Hyprland::connect() else { return };
        for keys in bound {
            if let Err(problem) = hyprland.eval(&format!("hl.unbind({})", lua_string(&keys))) {
                log::warn(format!("unbind {keys}: {problem:#}"));
            }
        }
    }
}

/// A reload runs the config again, which drops the binds and window rules
/// rLauncher added, so both are added again after each one.
fn watch_reloads(binds: &Binds) {
    if !hyprland::is_running() {
        return;
    }
    loop {
        match hyprland::events() {
            Ok(events) => {
                for line in events.lines().map_while(Result::ok) {
                    if line.starts_with("configreloaded>>") {
                        binds.bound.lock().unwrap().clear();
                        binds.bind_all();
                        if let Err(problem) = window::add_rules() {
                            log::warn(format!("window rules after a reload: {problem:#}"));
                        }
                    }
                }
            }
            Err(problem) => log::warn(format!("Hyprland events: {problem:#}")),
        }
        thread::sleep(RECONNECT_DELAY);
    }
}

/// What the bind runs: this program, in this instance's home.
fn command_line(mode: Mode) -> Result<String, String> {
    let program = env::current_exe().map_err(|problem| problem.to_string())?;
    let flag = match mode {
        Mode::Launcher => "--launcher",
        Mode::Clipboard => "--clipboard",
    };
    let run = format!("{} {flag}", shell_quote(&program.to_string_lossy()));
    Ok(match env::var(paths::HOME_OVERRIDE).ok().filter(|home| !home.is_empty()) {
        Some(home) => format!("{}={} {run}", paths::HOME_OVERRIDE, shell_quote(&home)),
        None => run,
    })
}

/// The keys as Hyprland writes them in a bind, such as `SUPER + SHIFT + v`.
fn bind_keys(hotkey: Hotkey) -> Option<String> {
    let modifiers = [(MOD_WIN, "SUPER"), (MOD_CONTROL, "CTRL"), (MOD_ALT, "ALT"), (MOD_SHIFT, "SHIFT")];
    let mut parts: Vec<String> =
        modifiers.iter().filter(|(bit, _)| hotkey.modifiers & bit != 0).map(|(_, name)| (*name).to_owned()).collect();
    parts.push(key_name(hotkey.key)?);
    Some(parts.join(" + "))
}

/// The XKB name of a key, from the Windows key code `parse` gives it.
fn key_name(key: u32) -> Option<String> {
    if is_function_key(key) {
        return Some(format!("F{}", key - VK_F1 + 1));
    }
    let name = match key {
        0x20 => "space",
        0x0D => "Return",
        0x09 => "Tab",
        0x1B => "Escape",
        0x08 => "BackSpace",
        0x2D => "Insert",
        0x2E => "Delete",
        0x24 => "Home",
        0x23 => "End",
        0x21 => "Prior",
        0x22 => "Next",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0xBA => "semicolon",
        0xBB => "equal",
        0xBC => "comma",
        0xBD => "minus",
        0xBE => "period",
        0xBF => "slash",
        0xC0 => "grave",
        0xDB => "bracketleft",
        0xDC => "backslash",
        0xDD => "bracketright",
        0xDE => "apostrophe",
        0x30..=0x39 | 0x41..=0x5A => return char::from_u32(key).map(|letter| letter.to_ascii_lowercase().to_string()),
        _ => return None,
    };
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &str) -> Option<String> {
        bind_keys(parse(text).unwrap().unwrap())
    }

    #[test]
    fn hotkeys_become_hyprland_binds() {
        assert_eq!(keys("Alt+Space").as_deref(), Some("ALT + space"));
        assert_eq!(keys("Ctrl+Shift+V").as_deref(), Some("CTRL + SHIFT + v"));
        assert_eq!(keys("Shift+Super+Enter").as_deref(), Some("SUPER + SHIFT + Return"));
        assert_eq!(keys("Win+;").as_deref(), Some("SUPER + semicolon"));
        assert_eq!(keys("F24").as_deref(), Some("F24"));
        assert_eq!(keys("Ctrl+Alt+1").as_deref(), Some("CTRL + ALT + 1"));
    }

    #[test]
    fn every_key_parse_knows_has_a_hyprland_name() {
        let named =
            ["Space", "Enter", "Tab", "Esc", "Backspace", "Insert", "Delete", "Home", "End", "PageUp", "PageDown"];
        let arrows = ["Left", "Up", "Right", "Down"];
        let punctuation = [";", "=", ",", "-", ".", "/", "`", "[", "\\", "]", "'"];
        for key in named.iter().chain(&arrows).chain(&punctuation) {
            assert!(keys(&format!("Ctrl+{key}")).is_some(), "{key}");
        }
    }

    #[test]
    fn messages_round_trip() {
        for remote in [Remote::Toggle(Mode::Launcher), Remote::Toggle(Mode::Clipboard), Remote::Quit] {
            assert_eq!(read_message(&message(remote)), Some(remote));
        }
        assert_eq!(read_message("toggle 9\n"), None);
        assert_eq!(read_message("nonsense"), None);
    }

    #[test]
    fn a_copy_with_its_own_home_has_its_own_socket() {
        assert_ne!(fnv1a(b"/tmp/a"), fnv1a(b"/tmp/b"));
        let name = socket_path().file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("rLauncher") && name.ends_with(".sock"), "{name}");
    }
}
