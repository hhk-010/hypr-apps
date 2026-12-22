//! On Hyprland a program cannot grab keys for itself; the compositor owns
//! them. rLauncher asks Hyprland to bind each hotkey to a command that runs
//! rLauncher again, and that second process tells the running one through a
//! socket. Hyprland forgets binds made this way when its config is reloaded,
//! so rLauncher listens for reloads and binds them again.
//!
//! Hyprland keeps every bind it is given, even one just like another, and a
//! key bound twice runs its command twice: two toggles open the window and
//! close it again. So each bind carries a description naming the copy that
//! made it. Before binding, a copy takes away the binds it made earlier, and
//! leaves alone a key that the user or another copy has bound, as Windows
//! refuses a hotkey another program holds.
//!
//! The default copy's binds stay when it quits, so the hotkey starts it again.
//! A copy with its own home takes its binds away when it quits, because its
//! home may be gone by the time the key is pressed.

use std::env;
use std::fs::{File, TryLockError};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{Hotkey, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, Remote, VK_F1, is_function_key, parse};
use crate::apps::linux::shell_quote;
use crate::config::HotkeyConfig;
use crate::events::{Mode, UiEvent, UiSender};
use crate::{log, paths, window};
use hyprland::{self, Hyprland, lua_string};

/// A second process says what it wants at once; this only guards against
/// one that connects and says nothing.
const READ_TIMEOUT: Duration = Duration::from_secs(1);
/// How long to wait before listening again after Hyprland's event socket
/// closes, as it does while Hyprland restarts.
const RECONNECT_DELAY: Duration = Duration::from_secs(2);
/// A copy that holds the home opens its socket only once its window is
/// made, which can take a second; a request sent before then waits this long.
const SOCKET_WAIT: Duration = Duration::from_secs(5);
const SOCKET_RETRY: Duration = Duration::from_millis(50);

/// The lock this copy holds on its home for as long as it runs.
static CLAIM: OnceLock<File> = OnceLock::new();

/// Passes `remote` to the running instance, waiting a moment for one still
/// starting to open its socket. False when there is none.
pub fn send_to_running_instance(remote: Remote) -> bool {
    let deadline = Instant::now() + SOCKET_WAIT;
    loop {
        if let Ok(mut socket) = UnixStream::connect(socket_path()) {
            return socket.write_all(message(remote).as_bytes()).is_ok();
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(SOCKET_RETRY);
    }
}

/// Whether an rLauncher with the same home is already running or starting.
/// The first copy to ask takes a lock beside the socket and keeps it until
/// it ends, so two copies started together cannot both go on to run, which
/// a check of the socket alone allowed: it opens only once the window is made.
pub fn is_running() -> bool {
    let path = socket_path().with_extension("lock");
    match claim(&path) {
        Ok(Some(lock)) => {
            let _ = CLAIM.set(lock);
            false
        }
        Ok(None) => true,
        // Without a lock file, the socket is all there is to go by.
        Err(problem) => {
            log::warn(format!("no lock for this rLauncher at {}: {problem}", path.display()));
            UnixStream::connect(socket_path()).is_ok()
        }
    }
}

/// The lock on `path`, or `None` when another process holds it. A file that
/// cannot be locked at all is an error, not a sign of another copy, or this
/// one would hand its request to a copy that is not there and end.
fn claim(path: &Path) -> std::io::Result<Option<File>> {
    let lock = File::options().create(true).truncate(false).write(true).open(path)?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(problem)) => Err(problem),
    }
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
        let binds = Arc::new(Binds { wanted: Mutex::new(hotkeys), ui });
        binds.bind_all();
        let watched = Arc::clone(&binds);
        thread::spawn(move || watch_reloads(&watched));
        Self { binds }
    }

    /// Swaps the bound hotkeys for the ones in `hotkeys`.
    pub fn rebind(&self, hotkeys: &HotkeyConfig) {
        *self.binds.wanted.lock().unwrap() = hotkeys.clone();
        self.binds.bind_all();
    }

    /// Runs on Quit. Only a copy with its own home takes its binds away; the
    /// default copy's stay, so its hotkey starts it again.
    pub fn release(&self) {
        if paths::is_default_instance() {
            return;
        }
        *self.binds.wanted.lock().unwrap() = HotkeyConfig { launcher: String::new(), clipboard: String::new() };
        self.binds.bind_all();
    }
}

/// Opens the socket, taking over one a crashed rLauncher left behind: this
/// copy holds the home's lock (`is_running`), so no live one listens there.
/// Only this user may connect, since without `XDG_RUNTIME_DIR` it is in the
/// shared temporary folder, where anyone could otherwise send `quit`.
fn listen(ui: UiSender) {
    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(problem) => return log::warn(format!("no socket for a second rLauncher at {}: {problem}", path.display())),
    };
    if let Err(problem) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)) {
        log::warn(format!("the socket at {} may be open to other users: {problem}", path.display()));
    }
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

/// The hotkeys the config asks for.
struct Binds {
    wanted: Mutex<HotkeyConfig>,
    ui: UiSender,
}

impl Binds {
    /// Brings Hyprland's binds in line with the wanted hotkeys and reports
    /// what went wrong. The lock is held throughout, so a reload and a config
    /// change cannot both read the binds before either has bound.
    fn bind_all(&self) {
        let hotkeys = self.wanted.lock().unwrap();
        let (wanted, mut problems) = wanted_keys(&hotkeys);
        match Hyprland::connect() {
            Ok(hyprland) => problems.extend(apply(&hyprland, &wanted, &owner())),
            // Outside Hyprland there is nothing to bind and nothing to take away.
            Err(_) if wanted.is_empty() => {}
            Err(_) => {
                problems.push("Hotkeys need Hyprland; elsewhere, bind rLauncher --launcher in your compositor".into())
            }
        }
        self.ui.send(UiEvent::HotkeyProblems(problems));
    }
}

/// A hotkey from the config, with the keys Hyprland knows it by.
#[derive(Debug)]
struct Wanted {
    mode: Mode,
    keys: Keys,
    text: String,
}

/// The keys each hotkey asks for, and what is wrong with the ones that cannot
/// be bound. A hotkey switched off asks for nothing.
fn wanted_keys(hotkeys: &HotkeyConfig) -> (Vec<Wanted>, Vec<String>) {
    let (mut wanted, mut problems) = (Vec::new(), Vec::new());
    for (mode, text) in [(Mode::Launcher, &hotkeys.launcher), (Mode::Clipboard, &hotkeys.clipboard)] {
        match parse(text) {
            Ok(None) => {}
            Ok(Some(hotkey)) => match bind_keys(hotkey) {
                Some(keys) => wanted.push(Wanted { mode, keys, text: text.clone() }),
                None => problems.push(format!("Hotkey {text} has no Hyprland name")),
            },
            Err(problem) => problems.push(format!("Hotkey {problem}")),
        }
    }
    (wanted, problems)
}

/// Makes Hyprland's binds for `owner` match `wanted` and returns what went
/// wrong.
fn apply(hyprland: &Hyprland, wanted: &[Wanted], owner: &str) -> Vec<String> {
    let now = match hyprland.json("binds") {
        Ok(list) => binds_now(&list),
        Err(problem) => return vec![format!("Hotkeys: Hyprland did not list its binds: {problem:#}")],
    };
    let plan = plan(&now, wanted, owner);
    for keys in &plan.unbind {
        if let Err(problem) = hyprland.eval(&format!("hl.unbind({})", lua_string(&keys.written()))) {
            log::warn(format!("unbind {}: {problem:#}", keys.written()));
        }
    }
    let taken = plan.taken.iter().map(|text| format!("Hotkey {text} is already bound in Hyprland"));
    let refused = plan.bind.iter().filter_map(|wanted| bind(hyprland, wanted, owner).err());
    taken.chain(refused).collect()
}

fn bind(hyprland: &Hyprland, wanted: &Wanted, owner: &str) -> Result<(), String> {
    let text = &wanted.text;
    let command = command_line(wanted.mode).map_err(|problem| format!("Hotkey {text}: {problem}"))?;
    let bind = format!(
        "hl.bind({}, hl.dsp.exec_cmd({}), {{ description = {} }})",
        lua_string(&wanted.keys.written()),
        lua_string(&command),
        lua_string(&description(owner, wanted.mode)),
    );
    hyprland.eval(&bind).map_err(|problem| format!("Hotkey {text} was refused: {problem}"))
}

/// Who a bind belongs to, as its description starts: the default copy, or a
/// copy with its own home, named by that home.
fn owner() -> String {
    match env::var(paths::HOME_OVERRIDE).ok().filter(|home| !home.is_empty()) {
        Some(home) => format!("rLauncher at {home}"),
        None => "rLauncher".to_owned(),
    }
}

fn description(owner: &str, mode: Mode) -> String {
    let what = match mode {
        Mode::Launcher => "open the launcher",
        Mode::Clipboard => "open the clipboard history",
    };
    format!("{owner}: {what}")
}

fn is_ours(description: &str, owner: &str) -> bool {
    [Mode::Launcher, Mode::Clipboard].into_iter().any(|mode| self::description(owner, mode) == description)
}

/// A bind Hyprland has now, as `j/binds` lists it.
#[derive(Debug, Clone, PartialEq)]
struct Bound {
    keys: Keys,
    description: String,
}

/// The binds of Hyprland's main key map. Binds in a submap work only inside
/// it, and binds by key code have no name to clash with, so both are left out.
fn binds_now(list: &Value) -> Vec<Bound> {
    let binds = list.as_array().map(Vec::as_slice).unwrap_or_default();
    let in_main_map = binds.iter().filter(|bind| bind["submap"].as_str().unwrap_or_default().is_empty());
    in_main_map
        .filter_map(|bind| {
            let key = bind["key"].as_str().filter(|key| !key.is_empty())?;
            let mask = u32::try_from(bind["modmask"].as_u64()?).ok()?;
            let description = bind["description"].as_str().unwrap_or_default().to_owned();
            Some(Bound { keys: Keys { mask, key: key.to_owned() }, description })
        })
        .collect()
}

/// What to change so that Hyprland holds each wanted key for this copy once.
#[derive(Debug)]
struct Plan<'a> {
    /// Keys this copy bound earlier, whose binds go before binding again.
    unbind: Vec<Keys>,
    bind: Vec<&'a Wanted>,
    /// Hotkeys whose keys the user or another copy has bound.
    taken: Vec<&'a str>,
}

fn plan<'a>(now: &[Bound], wanted: &'a [Wanted], owner: &str) -> Plan<'a> {
    let ours = |bound: &Bound| is_ours(&bound.description, owner);
    let held_by_another = |keys: &Keys| now.iter().any(|bound| bound.keys == *keys && !ours(bound));
    let mut unbind: Vec<Keys> = Vec::new();
    for bound in now.iter().filter(|bound| ours(bound)) {
        // hl.unbind takes every bind on the keys, so ours stays on keys another holds too.
        if !held_by_another(&bound.keys) && !unbind.contains(&bound.keys) {
            unbind.push(bound.keys.clone());
        }
    }
    let (bind, taken): (Vec<&Wanted>, Vec<&Wanted>) = wanted.iter().partition(|wanted| !held_by_another(&wanted.keys));
    Plan { unbind, bind, taken: taken.into_iter().map(|wanted| wanted.text.as_str()).collect() }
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

/// Each modifier as `parse` gives it, as `j/binds` gives it, and as a bind
/// writes it, in the order a bind writes them.
const MODIFIERS: [(u32, u32, &str); 4] =
    [(MOD_WIN, 64, "SUPER"), (MOD_CONTROL, 4, "CTRL"), (MOD_ALT, 8, "ALT"), (MOD_SHIFT, 1, "SHIFT")];

/// Keys as Hyprland lists a bind: its modifier mask and the key's name.
#[derive(Debug, Clone)]
struct Keys {
    mask: u32,
    key: String,
}

/// Hyprland finds a key by its name whatever the case, so `V` and `v` are
/// one key.
impl PartialEq for Keys {
    fn eq(&self, other: &Self) -> bool {
        self.mask == other.mask && self.key.eq_ignore_ascii_case(&other.key)
    }
}

impl Keys {
    /// The keys as a bind writes them, such as `SUPER + SHIFT + v`.
    fn written(&self) -> String {
        let held = MODIFIERS.iter().filter(|(_, mask, _)| self.mask & mask != 0).map(|(_, _, name)| *name);
        held.chain([self.key.as_str()]).collect::<Vec<_>>().join(" + ")
    }
}

/// The keys of a hotkey, or `None` for a key Hyprland has no name for.
fn bind_keys(hotkey: Hotkey) -> Option<Keys> {
    let held = MODIFIERS.iter().filter(|(bit, _, _)| hotkey.modifiers & bit != 0);
    Some(Keys { mask: held.fold(0, |mask, (_, bit, _)| mask | bit), key: key_name(hotkey.key)? })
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
    use serde_json::json;

    use super::*;
    use hyprland::fake::FakeHyprland;

    fn keys(text: &str) -> Option<String> {
        bind_keys(parse(text).unwrap().unwrap()).map(|keys| keys.written())
    }

    fn keys_of(text: &str) -> Keys {
        bind_keys(parse(text).unwrap().unwrap()).unwrap()
    }

    fn wanted(mode: Mode, text: &str) -> Wanted {
        Wanted { mode, keys: keys_of(text), text: text.to_owned() }
    }

    fn bound(text: &str, description: &str) -> Bound {
        Bound { keys: keys_of(text), description: description.to_owned() }
    }

    #[test]
    fn only_the_first_of_two_copies_claims_the_home() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rLauncher.lock");
        let first = claim(&path).unwrap().expect("nothing holds it yet");
        assert!(claim(&path).unwrap().is_none(), "the first copy holds it");
        drop(first);
        assert!(claim(&path).unwrap().is_some(), "a copy that ended lets it go");
    }

    #[test]
    fn a_bind_this_copy_made_earlier_is_replaced_rather_than_doubled() {
        let now = [bound("Alt+Space", "rLauncher: open the launcher")];
        let wanted = [wanted(Mode::Launcher, "Alt+Space")];
        let plan = plan(&now, &wanted, "rLauncher");
        assert_eq!(plan.unbind, [keys_of("Alt+Space")]);
        assert_eq!(plan.bind.len(), 1);
        assert!(plan.taken.is_empty());
    }

    #[test]
    fn a_key_the_user_or_another_copy_has_bound_is_left_alone_and_reported() {
        let now =
            [bound("Alt+Space", "My own launcher"), bound("Alt+Shift+V", "rLauncher at /tmp/x: open the launcher")];
        let wanted = [wanted(Mode::Launcher, "Alt+Space"), wanted(Mode::Clipboard, "Alt+Shift+V")];
        let plan = plan(&now, &wanted, "rLauncher");
        assert!(plan.unbind.is_empty());
        assert!(plan.bind.is_empty());
        assert_eq!(plan.taken, ["Alt+Space", "Alt+Shift+V"]);
    }

    #[test]
    fn binds_no_longer_wanted_are_taken_away() {
        let now = [bound("Alt+Space", "rLauncher at /tmp/x: open the launcher")];
        let plan = plan(&now, &[], "rLauncher at /tmp/x");
        assert_eq!(plan.unbind, [keys_of("Alt+Space")]);
    }

    #[test]
    fn only_a_copys_own_descriptions_make_a_bind_its_own() {
        assert!(is_ours("rLauncher: open the clipboard history", "rLauncher"));
        assert!(!is_ours("rLauncher at /tmp/x: open the launcher", "rLauncher"));
        assert!(!is_ours("rLauncher: open the launcher", "rLauncher at /tmp/x"));
        assert!(!is_ours("", "rLauncher"));
    }

    #[test]
    fn hyprland_compares_key_names_without_case() {
        assert_eq!(Keys { mask: 9, key: "V".to_owned() }, keys_of("Alt+Shift+V"));
        assert_ne!(Keys { mask: 8, key: "v".to_owned() }, keys_of("Alt+Shift+V"));
    }

    #[test]
    fn the_binds_listed_leave_out_submaps_and_key_codes() {
        let list = json!([
            {"modmask": 8, "key": "space", "keycode": 0, "submap": "", "description": "rLauncher: open the launcher"},
            {"modmask": 0, "key": "v", "keycode": 0, "submap": "leader", "description": "Clipboard history"},
            {"modmask": 0, "key": "", "keycode": 193, "submap": "", "description": "Double Shift"},
        ]);
        assert_eq!(binds_now(&list), [bound("Alt+Space", "rLauncher: open the launcher")]);
    }

    #[test]
    fn binds_are_replaced_and_described_through_hyprlands_socket() {
        let fake = FakeHyprland::start(|request| match request {
            "j/binds" => json!([
                {"modmask": 8, "key": "space", "submap": "", "description": "rLauncher: open the launcher"},
                {"modmask": 9, "key": "V", "submap": "", "description": "My own clipboard"},
            ])
            .to_string(),
            _ => "ok".to_owned(),
        });
        let wanted = [wanted(Mode::Launcher, "Alt+Space"), wanted(Mode::Clipboard, "Alt+Shift+V")];
        let problems = apply(&fake.hyprland, &wanted, "rLauncher");
        assert_eq!(problems, ["Hotkey Alt+Shift+V is already bound in Hyprland"]);
        let command = lua_string(&command_line(Mode::Launcher).unwrap());
        let bind = format!(
            "eval hl.bind('ALT + space', hl.dsp.exec_cmd({command}), {{ description = 'rLauncher: open the launcher' }})"
        );
        assert_eq!(fake.requests(), ["j/binds".to_owned(), "eval hl.unbind('ALT + space')".to_owned(), bind]);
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
