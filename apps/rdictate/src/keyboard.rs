//! Typing through a Wayland virtual keyboard (zwp_virtual_keyboard_v1, which
//! Hyprland and the other wlroots compositors offer), as wtype does, without
//! starting a program for each transcription.
//!
//! Each typing connects afresh: the running copy lives through compositor
//! restarts, and a connection costs a millisecond.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::fd::AsFd;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;

use crate::keymap;

/// wl_keyboard's keymap format for XKB's text form.
const XKB_V1: u32 = 1;
const PRESSED: u32 = 1;
const RELEASED: u32 = 0;
/// A pause between keys, so a busy program reads each one before the next.
const BETWEEN_KEYS: Duration = Duration::from_millis(1);
/// How long a program is given to take a new keyboard before the first key.
const SETTLE: Duration = Duration::from_millis(30);

/// Types `text` into the focused window, with the keymap's layout named
/// `layout`. The keymap is written into `scratch` for the compositor to read
/// and removed at once.
pub fn type_text(text: &str, layout: Option<&str>, scratch: &Path) -> Result<(), String> {
    let pieces = keymap::pieces(text, layout);
    if pieces.is_empty() {
        return Ok(());
    }
    let connection = Connection::connect_to_env().map_err(|error| format!("no Wayland display: {error}"))?;
    let (globals, mut queue) =
        registry_queue_init::<State>(&connection).map_err(|error| format!("Wayland: {error}"))?;
    let handle = queue.handle();
    let seat: WlSeat = globals.bind(&handle, 1..=1, ()).map_err(|_| "the compositor has no seat".to_owned())?;
    let manager: ZwpVirtualKeyboardManagerV1 = globals
        .bind(&handle, 1..=1, ())
        .map_err(|_| "the compositor offers no virtual keyboard (zwp_virtual_keyboard_v1)".to_owned())?;
    let keyboard = manager.create_virtual_keyboard(&seat, &handle, ());
    let started = Instant::now();
    let mut state = State;
    let mut result = Ok(());
    for (index, piece) in pieces.iter().enumerate() {
        result = send_keymap(&keyboard, &piece.keymap, scratch);
        if result.is_err() {
            break;
        }
        // No modifiers held: this makes the compositor send the focused
        // program the new keymap, which it would otherwise do only with the
        // first key, and that key would be lost.
        keyboard.modifiers(0, 0, 0, 0);
        queue.roundtrip(&mut state).map_err(|error| format!("Wayland: {error}"))?;
        if index == 0 {
            // A seat that had no keyboard gains one with this virtual keyboard,
            // and the focused program sets its own up only once told: keys
            // sent before then are lost.
            thread::sleep(SETTLE);
        }
        for &key in &piece.keys {
            let time = started.elapsed().as_millis() as u32;
            keyboard.key(time, key, PRESSED);
            keyboard.key(time, key, RELEASED);
            connection.flush().map_err(|error| format!("Wayland: {error}"))?;
            thread::sleep(BETWEEN_KEYS);
        }
    }
    keyboard.destroy();
    queue.roundtrip(&mut state).map_err(|error| format!("Wayland: {error}"))?;
    result
}

fn send_keymap(keyboard: &ZwpVirtualKeyboardV1, keymap: &str, scratch: &Path) -> Result<(), String> {
    let path = scratch.join(format!("rDictate-keymap-{}", std::process::id()));
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path);
    let _ = fs::remove_file(&path);
    let mut file = file.map_err(|error| format!("{}: {error}", path.display()))?;
    // The compositor maps the file, and XKB wants the text ending in a zero byte.
    file.write_all(keymap.as_bytes()).and_then(|()| file.write_all(&[0])).map_err(|error| error.to_string())?;
    keyboard.keymap(XKB_V1, file.as_fd(), keymap.len() as u32 + 1);
    Ok(())
}

struct State;

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(_: &mut Self, _: &WlSeat, _: <WlSeat as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwpVirtualKeyboardManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwpVirtualKeyboardManagerV1,
        _: <ZwpVirtualKeyboardManagerV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpVirtualKeyboardV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwpVirtualKeyboardV1,
        _: <ZwpVirtualKeyboardV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
