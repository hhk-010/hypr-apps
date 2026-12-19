//! Windows hotkeys, registered with the system, and the hidden message
//! window a second `rLauncher` process posts to.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, WM_APP, WM_HOTKEY};

use super::{Remote, parse};
use crate::config::HotkeyConfig;
use crate::events::{Mode, UiEvent, UiSender};
use crate::{paths, win};

/// Holding the keys down must not open and close the window over and over.
const MOD_NOREPEAT: u32 = 0x4000;

/// Posted by another `rLauncher` process; the mode index travels in `wParam`.
const WM_APP_TOGGLE: u32 = WM_APP + 1;
const WM_APP_REBIND: u32 = WM_APP + 2;
const WM_APP_QUIT: u32 = WM_APP + 3;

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

    /// Runs on Quit. Windows takes a program's hotkeys away when it ends, so
    /// there is nothing to do.
    pub fn release(&self) {}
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
