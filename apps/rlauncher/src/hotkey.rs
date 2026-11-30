//! Global hotkeys, and the message window a second `rLauncher` process uses to
//! tell the running one what to do.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, WM_APP, WM_HOTKEY};

use crate::config::HotkeyConfig;
use crate::events::{Mode, UiEvent, UiSender};
use crate::{paths, win};

const MOD_ALT: u32 = 0x1;
const MOD_CONTROL: u32 = 0x2;
const MOD_SHIFT: u32 = 0x4;
const MOD_WIN: u32 = 0x8;
/// Holding the keys down must not open and close the window over and over.
const MOD_NOREPEAT: u32 = 0x4000;

const VK_F1: u32 = 0x70;
const FUNCTION_KEYS: std::ops::RangeInclusive<u32> = 1..=24;

/// Posted by another `rLauncher` process; the mode index travels in `wParam`.
const WM_APP_TOGGLE: u32 = WM_APP + 1;
const WM_APP_REBIND: u32 = WM_APP + 2;
const WM_APP_QUIT: u32 = WM_APP + 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: u32,
    pub key: u32,
}

/// Reads a hotkey such as `Ctrl+Shift+V`. An empty string is `Ok(None)`: the
/// hotkey is switched off.
pub fn parse(text: &str) -> Result<Option<Hotkey>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let (mut modifiers, mut key) = (0, None);
    for part in text.split('+').map(str::trim) {
        if let Some(modifier) = modifier(part) {
            modifiers |= modifier;
        } else if key.is_some() {
            return Err(format!("\"{text}\" names more than one key"));
        } else {
            key = Some(key_code(part).ok_or_else(|| unknown_key(part, text))?);
        }
    }
    let key = key.ok_or_else(|| format!("\"{text}\" has only modifiers and no key"))?;
    if modifiers == 0 && !is_function_key(key) {
        return Err(format!("\"{text}\" needs Ctrl, Alt, Shift or Win"));
    }
    Ok(Some(Hotkey { modifiers, key }))
}

fn unknown_key(part: &str, text: &str) -> String {
    format!("\"{part}\" in \"{text}\" is not a key rLauncher knows")
}

fn modifier(name: &str) -> Option<u32> {
    match name.to_lowercase().as_str() {
        "ctrl" | "control" => Some(MOD_CONTROL),
        "alt" => Some(MOD_ALT),
        "shift" => Some(MOD_SHIFT),
        "win" | "super" | "meta" => Some(MOD_WIN),
        _ => None,
    }
}

fn key_code(name: &str) -> Option<u32> {
    let name = name.to_lowercase();
    named_key(&name).or_else(|| function_key(&name)).or_else(|| character_key(&name))
}

fn named_key(name: &str) -> Option<u32> {
    let code = match name {
        "space" => 0x20,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "backspace" => 0x08,
        "insert" => 0x2D,
        "delete" | "del" => 0x2E,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        _ => return None,
    };
    Some(code)
}

fn function_key(name: &str) -> Option<u32> {
    let number: u32 = name.strip_prefix('f')?.parse().ok()?;
    FUNCTION_KEYS.contains(&number).then(|| VK_F1 + number - 1)
}

fn is_function_key(key: u32) -> bool {
    (VK_F1..VK_F1 + FUNCTION_KEYS.end()).contains(&key)
}

/// Letters and digits are their own key codes; punctuation uses the codes of
/// a US keyboard layout.
fn character_key(name: &str) -> Option<u32> {
    let mut characters = name.chars();
    let (character, None) = (characters.next()?, characters.next()) else {
        return None;
    };
    let code = match character {
        'a'..='z' => character.to_ascii_uppercase() as u32,
        '0'..='9' => character as u32,
        ';' => 0xBA,
        '=' => 0xBB,
        ',' => 0xBC,
        '-' => 0xBD,
        '.' => 0xBE,
        '/' => 0xBF,
        '`' => 0xC0,
        '[' => 0xDB,
        '\\' => 0xDC,
        ']' => 0xDD,
        '\'' => 0xDE,
        _ => return None,
    };
    Some(code)
}

/// What a second `rLauncher` process can ask of the running one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Remote {
    Toggle(Mode),
    Quit,
}

/// Passes `remote` to the running instance. False when there is none.
pub fn send_to_running_instance(remote: Remote) -> bool {
    let Some(window) = win::find_message_window(&message_window_title()) else {
        return false;
    };
    win::allow_foreground_for(window);
    let (message, value) = match remote {
        Remote::Toggle(mode) => (WM_APP_TOGGLE, mode.index()),
        Remote::Quit => (WM_APP_QUIT, 0),
    };
    win::post(window, message, value).is_ok()
}

/// Whether an rLauncher with the same home is already running.
pub fn is_running() -> bool {
    win::find_message_window(&message_window_title()).is_some()
}

fn message_window_title() -> String {
    format!("rLauncherMessages:{}", paths::instance_id())
}

/// Owns the listener thread; the thread ends with the process.
pub struct HotkeyService {
    window: isize,
    hotkeys: Arc<Mutex<HotkeyConfig>>,
}

impl HotkeyService {
    /// Starts listening and returns once the hotkeys have been registered,
    /// so a second process can find this one from then on.
    pub fn start(hotkeys: HotkeyConfig, ui: UiSender) -> Self {
        let hotkeys = Arc::new(Mutex::new(hotkeys));
        let (ready, started) = channel();
        let shared = Arc::clone(&hotkeys);
        thread::spawn(move || listen(&shared, &ui, &ready));
        Self { window: started.recv().unwrap_or(0), hotkeys }
    }

    /// Swaps the registered hotkeys for the ones in `hotkeys`.
    pub fn rebind(&self, hotkeys: &HotkeyConfig) {
        *self.hotkeys.lock().unwrap() = hotkeys.clone();
        if self.window != 0 {
            let _ = win::post(win::hwnd(self.window), WM_APP_REBIND, 0);
        }
    }
}

fn listen(hotkeys: &Mutex<HotkeyConfig>, ui: &UiSender, ready: &Sender<isize>) {
    let window = win::create_message_window(&message_window_title());
    register_all(hotkeys, ui);
    let _ = ready.send(window.map(win::raw).unwrap_or(0));
    let mut message = MSG::default();
    // GetMessageW returns 0 on WM_QUIT and -1 on failure; both end the loop.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        handle(&message, hotkeys, ui);
    }
}

fn handle(message: &MSG, hotkeys: &Mutex<HotkeyConfig>, ui: &UiSender) {
    match message.message {
        WM_HOTKEY | WM_APP_TOGGLE => toggle(message.wParam.0, ui),
        WM_APP_REBIND => {
            unregister_all();
            register_all(hotkeys, ui);
        }
        WM_APP_QUIT => ui.send(UiEvent::Quit),
        _ => unsafe {
            DispatchMessageW(message);
        },
    }
}

fn toggle(mode_index: usize, ui: &UiSender) {
    if let Some(mode) = Mode::from_index(mode_index) {
        ui.send(UiEvent::Toggle { mode, previous_window: win::foreground_window() });
    }
}

/// Registers both hotkeys on this thread and reports what went wrong.
fn register_all(hotkeys: &Mutex<HotkeyConfig>, ui: &UiSender) {
    let hotkeys = hotkeys.lock().unwrap().clone();
    let wanted = [(Mode::Launcher, &hotkeys.launcher), (Mode::Clipboard, &hotkeys.clipboard)];
    let problems = wanted.into_iter().filter_map(|(mode, text)| register(mode, text).err()).collect();
    ui.send(UiEvent::HotkeyProblems(problems));
}

fn register(mode: Mode, text: &str) -> Result<(), String> {
    let Some(hotkey) = parse(text).map_err(|problem| format!("Hotkey {problem}"))? else {
        return Ok(());
    };
    let modifiers = HOT_KEY_MODIFIERS(hotkey.modifiers | MOD_NOREPEAT);
    unsafe { RegisterHotKey(None, mode.index() as i32, modifiers, hotkey.key) }
        .map_err(|_| format!("Hotkey {text} is already in use"))
}

fn unregister_all() {
    for mode in Mode::ALL {
        unsafe {
            let _ = UnregisterHotKey(None, mode.index() as i32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hotkey(modifiers: u32, key: u32) -> Result<Option<Hotkey>, String> {
        Ok(Some(Hotkey { modifiers, key }))
    }

    #[test]
    fn parses_modifiers_and_keys_in_any_case_and_order() {
        assert_eq!(parse("Alt+Space"), hotkey(MOD_ALT, 0x20));
        assert_eq!(parse("ctrl + SHIFT + v"), hotkey(MOD_CONTROL | MOD_SHIFT, 'V' as u32));
        assert_eq!(parse("V+Shift+Ctrl"), hotkey(MOD_CONTROL | MOD_SHIFT, 'V' as u32));
        assert_eq!(parse("Win+Ctrl+Alt+1"), hotkey(MOD_WIN | MOD_CONTROL | MOD_ALT, '1' as u32));
        assert_eq!(parse("Super+Enter"), hotkey(MOD_WIN, 0x0D));
    }

    #[test]
    fn parses_punctuation_and_function_keys() {
        assert_eq!(parse("Ctrl+;"), hotkey(MOD_CONTROL, 0xBA));
        assert_eq!(parse("Alt+`"), hotkey(MOD_ALT, 0xC0));
        assert_eq!(parse(r"Ctrl+\"), hotkey(MOD_CONTROL, 0xDC));
        assert_eq!(parse("Ctrl+F5"), hotkey(MOD_CONTROL, 0x74));
        assert_eq!(parse("Alt+F"), hotkey(MOD_ALT, 'F' as u32));
        assert_eq!(parse("F24"), hotkey(0, 0x87));
    }

    #[test]
    fn empty_text_switches_the_hotkey_off() {
        assert_eq!(parse(""), Ok(None));
        assert_eq!(parse("   "), Ok(None));
    }

    #[test]
    fn rejects_what_cannot_be_a_hotkey() {
        let rejected = [
            "Space",       // a bare key would swallow ordinary typing
            "Ctrl+Alt",    // no key
            "Ctrl+A+B",    // two keys
            "Ctrl+Banana", // unknown key
            "Ctrl++",      // empty key name
            "Ctrl+F25",    // no such function key
            "Ctrl+F0",
            "Hyper+A", // unknown modifier reads as a second key
        ];
        for text in rejected {
            assert!(parse(text).is_err(), "{text} should be rejected");
        }
    }

    #[test]
    fn errors_quote_the_offending_text() {
        assert!(parse("Ctrl+Banana").unwrap_err().contains("Banana"));
        assert!(parse("Space").unwrap_err().contains("needs Ctrl"));
    }

    #[test]
    fn function_key_range_is_exact() {
        assert!(is_function_key(0x70) && is_function_key(0x87));
        assert!(!is_function_key(0x6F) && !is_function_key(0x88));
    }
}
