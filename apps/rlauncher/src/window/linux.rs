//! On Hyprland the window never closes or unmaps: Wayland gives a program no
//! way to hide its own window. It waits on a special workspace no one looks
//! at, and opening it moves it to the workspace in front of the user.
//!
//! A window nobody sees gets no frame callbacks, so egui only runs its logic
//! a quarter of a second late then. That is too slow for a hotkey, so the
//! thread that hears the hotkey brings the window forward itself
//! ([`bring_forward`]); egui wakes up as soon as it is on screen.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::{APP_ID, Area, Heights, Shape, placement};
use crate::clipboard::system::{self, Block};
use crate::log;
use hyprland::{self, Hyprland, lua_string, window_selector};

/// Where the window waits while it is hidden.
const HIDING_PLACE: &str = "special:rlauncher";
/// Long enough for the previous window to take focus before the keystroke.
const PASTE_DELAY: Duration = Duration::from_millis(90);
/// How long the next paste of several waits for a window that does not read
/// the one before, having no use for it or being busy.
const READ_WAIT: Duration = Duration::from_secs(2);
/// How often to look for the window until Hyprland has mapped it.
const FIND_INTERVAL: Duration = Duration::from_millis(50);
const FIND_FOR: Duration = Duration::from_secs(30);
/// Terminals paste with Ctrl+Shift+V, since Ctrl+V is a key for the program
/// running in them. Classes are compared in lowercase.
const TERMINAL_CLASSES: [&str; 12] = [
    "kitty",
    "foot",
    "footclient",
    "alacritty",
    "com.mitchellh.ghostty",
    "org.wezfurlong.wezterm",
    "org.kde.konsole",
    "org.gnome.terminal",
    "org.gnome.ptyxis",
    "xterm",
    "st-256color",
    "tilix",
];

/// What both the window's thread and the hotkey thread need to know.
struct State {
    /// Hyprland's address for the window, once it has been mapped.
    address: Option<String>,
    shown: bool,
    /// The shape the window last opened with, for [`bring_forward`].
    shape: Option<Shape>,
}

static STATE: Mutex<State> = Mutex::new(State { address: None, shown: false, shape: None });

/// Asks Hyprland to keep the window floating and out of sight from the
/// moment it appears, then waits for it to appear.
pub fn style() {
    if !hyprland::is_running() {
        return;
    }
    if let Err(problem) = add_rules() {
        log::warn(format!("window rules: {problem:#}"));
    }
    thread::spawn(find_window);
}

/// The rules a config reload drops, so the hotkey thread adds them again
/// after each one.
pub fn add_rules() -> Result<()> {
    let rule = format!(
        "hl.window_rule({{ match = {{ class = {} }}, float = true, workspace = {}, no_anim = true }})",
        lua_string(&format!("^{APP_ID}$")),
        lua_string(&format!("{HIDING_PLACE} silent")),
    );
    Hyprland::connect()?.eval(&rule)
}

/// Hyprland maps the window after its first frame, so its address is not
/// known when rLauncher starts. Once it is, the window goes where it should
/// be by now.
fn find_window() {
    let Ok(hyprland) = Hyprland::connect() else { return };
    let started = Instant::now();
    while started.elapsed() < FIND_FOR {
        if let Some(address) = hyprland.address_of(std::process::id()) {
            let mut state = STATE.lock().unwrap();
            state.address = Some(address);
            let outcome = if state.shown { show(&hyprland, &state) } else { hide(&hyprland, &state) };
            if let Err(problem) = outcome {
                log::warn(format!("first placement: {problem:#}"));
            }
            return;
        }
        thread::sleep(FIND_INTERVAL);
    }
    log::warn("Hyprland never showed the window");
}

/// Opens the window on the monitor under the mouse.
pub fn place(shape: Shape) {
    let mut state = STATE.lock().unwrap();
    state.shown = true;
    state.shape = Some(shape);
    act(&state, "show", show);
}

/// Called by the thread that hears a hotkey, before it tells the window: a
/// hidden window is brought forward at once in the shape it last had, and
/// the window corrects that a frame later if it has to.
pub fn bring_forward() {
    let state = STATE.lock().unwrap();
    if !state.shown {
        act(&state, "bring forward", show);
    }
}

/// Sizes the window as egui asked. Hyprland decides a floating window's
/// size, so it is asked too. `animated` lets Hyprland grow or shrink it as it
/// does other windows; egui has the whole new size to draw in at once, and
/// Hyprland shows as much of it as fits.
pub fn resized(shape: Shape, animated: bool) {
    let state = STATE.lock().unwrap();
    let Some(address) = state.address.as_deref().filter(|_| state.shown) else { return };
    if let Err(problem) = Hyprland::connect().and_then(|hyprland| resize(&hyprland, address, shape, animated)) {
        log::warn(format!("resize: {problem:#}"));
    }
}

/// Hyprland resizes a floating window around its middle, which would move the
/// search bar up as the list under it grows. So the window goes back to the
/// corner it had, which is asked for since it may have been dragged.
fn resize(hyprland: &Hyprland, address: &str, shape: Shape, animated: bool) -> Result<()> {
    let (x, y) = corner_of(&hyprland.json("clients")?, address).context("the window is not mapped")?;
    hyprland.dispatch_all(&[
        animation_dispatcher(address, animated),
        resize_dispatcher(address, shape),
        corner_dispatcher(address, x, y),
    ])
}

/// The window's top-left corner. In the middle of an animation it is where
/// the window is going, not where it is drawn.
fn corner_of(clients: &Value, address: &str) -> Option<(i32, i32)> {
    let client = clients.as_array()?.iter().find(|client| client["address"] == address)?;
    let along = |axis: usize| client["at"][axis].as_i64().map(|place| place as i32);
    Some((along(0)?, along(1)?))
}

pub fn hidden() {
    let mut state = STATE.lock().unwrap();
    state.shown = false;
    act(&state, "hide", hide);
}

/// Asks Hyprland to do `what` with the window, once it has been found:
/// until then there is nothing to move, and outside Hyprland there never is.
fn act(state: &State, what: &str, action: fn(&Hyprland, &State) -> Result<()>) {
    if state.address.is_none() {
        return;
    }
    if let Err(problem) = Hyprland::connect().and_then(|hyprland| action(&hyprland, state)) {
        log::warn(format!("{what}: {problem:#}"));
    }
}

fn show(hyprland: &Hyprland, state: &State) -> Result<()> {
    let (Some(address), Some(shape)) = (state.address.as_deref(), state.shape) else {
        return Ok(());
    };
    let monitor = cursor_monitor(hyprland)?;
    hyprland.dispatch_all(&show_dispatchers(address, shape, &monitor))
}

fn hide(hyprland: &Hyprland, state: &State) -> Result<()> {
    let Some(address) = state.address.as_deref() else { return Ok(()) };
    let window = window_selector(address);
    hyprland.dispatch_all(&[
        animation_dispatcher(address, false),
        format!(
            "hl.dsp.window.move({{ workspace = {}, follow = false, window = {window} }})",
            lua_string(HIDING_PLACE)
        ),
    ])
}

/// Where the window opens: the workspace in front on a monitor, all of the
/// monitor, and the part of it the bars leave free, in Hyprland's layout
/// coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Monitor {
    workspace: String,
    bounds: Area,
    area: Area,
}

fn cursor_monitor(hyprland: &Hyprland) -> Result<Monitor> {
    let cursor = hyprland.json("cursorpos")?;
    let monitors = hyprland.json("monitors")?;
    let (x, y) = (cursor["x"].as_f64().unwrap_or(0.0), cursor["y"].as_f64().unwrap_or(0.0));
    monitor_at(&monitors, x, y).context("Hyprland lists no monitor")
}

/// The monitor under `(x, y)`, else the focused one, else the first.
fn monitor_at(monitors: &Value, x: f64, y: f64) -> Option<Monitor> {
    let monitors: Vec<(Monitor, bool)> = monitors
        .as_array()?
        .iter()
        .filter_map(|monitor| Some((read_monitor(monitor)?, monitor["focused"] == true)))
        .collect();
    let contains = |area: &Area| {
        (f64::from(area.left)..f64::from(area.right)).contains(&x)
            && (f64::from(area.top)..f64::from(area.bottom)).contains(&y)
    };
    let under = monitors.iter().find(|(monitor, _)| contains(&monitor.bounds));
    let focused = || monitors.iter().find(|(_, focused)| *focused);
    under.or_else(focused).or(monitors.first()).map(|(monitor, _)| monitor.clone())
}

/// Hyprland gives a monitor's size in pixels of its mode, before scaling
/// and turning, and its position and reserved edges in layout coordinates.
fn read_monitor(monitor: &Value) -> Option<Monitor> {
    let number = |key: &str| monitor[key].as_f64();
    let scale = number("scale").filter(|scale| *scale > 0.0).unwrap_or(1.0);
    let (mut width, mut height) = (number("width")? / scale, number("height")? / scale);
    if monitor["transform"].as_u64().unwrap_or(0) % 2 == 1 {
        (width, height) = (height, width);
    }
    let (left, top) = (number("x")?, number("y")?);
    let reserved: Vec<f64> =
        monitor["reserved"].as_array().map_or_else(Vec::new, |edges| edges.iter().filter_map(Value::as_f64).collect());
    let edge = |index: usize| reserved.get(index).copied().unwrap_or(0.0);
    let inset = |edges: [f64; 4]| Area {
        left: (left + edges[0]).round() as i32,
        top: (top + edges[1]).round() as i32,
        right: (left + width - edges[2]).round() as i32,
        bottom: (top + height - edges[3]).round() as i32,
    };
    let (bounds, area) = (inset([0.0; 4]), inset([edge(0), edge(1), edge(2), edge(3)]));
    Some(Monitor { workspace: workspace_in_front(monitor)?, bounds, area })
}

/// The special workspace showing over a monitor's own, else its own. Opening
/// on the one underneath would make Hyprland hide the special one, and with
/// it the window to paste into.
fn workspace_in_front(monitor: &Value) -> Option<String> {
    let special = monitor["specialWorkspace"]["name"].as_str().unwrap_or("");
    if !special.is_empty() && special != HIDING_PLACE {
        return Some(special.to_owned());
    }
    let workspace = &monitor["activeWorkspace"];
    match (workspace["id"].as_i64(), workspace["name"].as_str()) {
        (Some(id), _) if id > 0 => Some(id.to_string()),
        (_, Some(name)) => Some(format!("name:{name}")),
        _ => None,
    }
}

/// Moves the window onto the monitor's workspace, floating, sized and placed
/// as Raycast places its bar, and gives it the keyboard. Hyprland's layout
/// coordinates are logical pixels, which is what egui calls points.
fn show_dispatchers(address: &str, shape: Shape, monitor: &Monitor) -> Vec<String> {
    let window = window_selector(address);
    let heights = Heights { bar: shape.bar.round() as i32, full: shape.full.round() as i32 };
    let (x, y) = placement(monitor.area, shape.width.round() as i32, heights);
    vec![
        animation_dispatcher(address, false),
        format!(
            "hl.dsp.window.move({{ workspace = {}, follow = false, window = {window} }})",
            lua_string(&monitor.workspace)
        ),
        format!("hl.dsp.window.float({{ action = 'enable', window = {window} }})"),
        resize_dispatcher(address, shape),
        corner_dispatcher(address, x, y),
        format!("hl.dsp.focus({{ window = {window} }})"),
    ]
}

fn resize_dispatcher(address: &str, shape: Shape) -> String {
    let (width, height) = (shape.width.round() as i32, shape.height.round() as i32);
    format!("hl.dsp.window.resize({{ x = {width}, y = {height}, window = {} }})", window_selector(address))
}

/// Switches Hyprland's animations of the window. They are off but for a
/// resize, or opening would slide it in from where it hides, which is time
/// spent waiting for a launcher.
fn animation_dispatcher(address: &str, on: bool) -> String {
    let value = if on { "0" } else { "1" };
    format!("hl.dsp.window.set_prop({{ prop = 'no_anim', value = '{value}', window = {} }})", window_selector(address))
}

fn corner_dispatcher(address: &str, x: i32, y: i32) -> String {
    format!("hl.dsp.window.move({{ x = {x}, y = {y}, window = {} }})", window_selector(address))
}

/// The window with the keyboard, as a number: Hyprland's address for it.
pub fn foreground_window() -> isize {
    let active = Hyprland::connect().and_then(|hyprland| hyprland.json("activewindow"));
    active.ok().and_then(|window| window["address"].as_str().and_then(parse_address)).unwrap_or(0)
}

fn parse_address(address: &str) -> Option<isize> {
    let digits = address.strip_prefix("0x")?;
    u64::from_str_radix(digits, 16).ok().map(|address| address as isize)
}

fn format_address(address: isize) -> String {
    format!("0x{:x}", address as u64)
}

/// Gives focus back to `previous` and presses the paste keys there, then
/// does the same with each of `more` once the one before it has been read.
/// Runs on its own thread so the launcher can finish hiding first.
pub fn paste_into(previous: isize, more: Vec<Vec<Block>>) {
    if previous == 0 {
        return;
    }
    thread::spawn(move || {
        if let Err(problem) = paste(previous, &more) {
            log::warn(format!("paste: {problem:#}"));
        }
    });
}

fn paste(previous: isize, more: &[Vec<Block>]) -> Result<()> {
    let address = format_address(previous);
    let hyprland = Hyprland::connect()?;
    let window = window_selector(&address);
    hyprland.dispatch(&format!("hl.dsp.focus({{ window = {window} }})"))?;
    thread::sleep(PASTE_DELAY);
    let clients = hyprland.json("clients")?;
    let class = clients.as_array().and_then(|clients| {
        let client = clients.iter().find(|client| client["address"] == address)?;
        client["class"].as_str().map(str::to_owned)
    });
    let mods = if class.as_deref().is_some_and(is_terminal) { "CTRL SHIFT" } else { "CTRL" };
    let press = format!("hl.dsp.send_shortcut({{ mods = '{mods}', key = 'V', window = {window} }})");
    let mut pressed_at = Instant::now();
    hyprland.dispatch(&press)?;
    for copy in more {
        system::wait_until_read(pressed_at, READ_WAIT);
        // Only the window with the keyboard is told of a new copy.
        ensure!(foreground_window() == previous, "another window took the keyboard, so the rest was not pasted");
        system::write(copy)?;
        thread::sleep(PASTE_DELAY);
        pressed_at = Instant::now();
        hyprland.dispatch(&press)?;
    }
    Ok(())
}

/// Whether wtype, which types a login, is installed.
pub fn can_type() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|folder| folder.join("wtype").is_file())
}

/// Gives focus back to `previous` and types a login there: the username, Tab,
/// then the password. Enter is left to you. Blocks until it is typed.
pub fn type_login(previous: isize, username: &str, password: &str) -> Result<()> {
    let window = window_selector(&format_address(previous));
    Hyprland::connect()?.dispatch(&format!("hl.dsp.focus({{ window = {window} }})"))?;
    thread::sleep(PASTE_DELAY);
    for keys in login_keys(username, password) {
        // A password must never land in a window that took the keyboard since.
        ensure!(foreground_window() == previous, "another window took the keyboard");
        press(keys)?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Keys<'a> {
    Text(&'a str),
    Tab,
}

fn login_keys<'a>(username: &'a str, password: &'a str) -> Vec<Keys<'a>> {
    match username {
        "" => vec![Keys::Text(password)],
        _ => vec![Keys::Text(username), Keys::Tab, Keys::Text(password)],
    }
}

/// Types with wtype. Text goes in through its input, since a command line
/// shows in every user's process list.
fn press(keys: Keys) -> Result<()> {
    let mut wtype = Command::new("wtype");
    let text = match keys {
        Keys::Text(text) => {
            wtype.arg("-");
            text
        }
        Keys::Tab => {
            wtype.args(["-k", "Tab"]);
            ""
        }
    };
    let mut typing = wtype.stdin(Stdio::piped()).spawn().context("wtype would not start")?;
    typing.stdin.take().context("wtype takes no input")?.write_all(text.as_bytes())?;
    let status = typing.wait()?;
    ensure!(status.success(), "wtype failed ({status})");
    Ok(())
}

fn is_terminal(class: &str) -> bool {
    let class = class.to_lowercase();
    TERMINAL_CLASSES.contains(&class.as_str())
}

/// Gives the pages malloc keeps for later back to the system. Nothing is
/// lost: memory is asked for again when it is needed.
pub fn release_unused_memory() {
    #[cfg(target_env = "gnu")]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        unsafe {
            malloc_trim(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use hyprland::fake::FakeHyprland;

    const SHAPE: Shape = Shape { width: 760.0, height: 56.0, bar: 56.0, full: 480.0, pixels_per_point: 1.5 };

    fn monitors() -> Value {
        json!([
            {
                "name": "DP-1", "x": 0, "y": 0, "width": 3840, "height": 2160, "scale": 2.0, "transform": 0,
                "reserved": [0, 40, 0, 0], "focused": false, "activeWorkspace": { "id": 3, "name": "3" }
            },
            {
                "name": "HDMI-A-1", "x": 1920, "y": 0, "width": 1920, "height": 1080, "scale": 1.0, "transform": 1,
                "reserved": [0, 0, 0, 0], "focused": true, "activeWorkspace": { "id": -1337, "name": "notes" }
            }
        ])
    }

    #[test]
    fn a_login_is_typed_as_username_tab_password_and_never_enter() {
        assert_eq!(login_keys("me", "hunter2"), [Keys::Text("me"), Keys::Tab, Keys::Text("hunter2")]);
        assert_eq!(login_keys("", "hunter2"), [Keys::Text("hunter2")]);
    }

    #[test]
    fn a_monitor_is_measured_in_layout_coordinates_without_its_bars() {
        let monitor = monitor_at(&monitors(), 100.0, 100.0).unwrap();
        let bounds = Area { left: 0, top: 0, right: 1920, bottom: 1080 };
        let area = Area { top: 40, ..bounds };
        assert_eq!(monitor, Monitor { workspace: "3".to_owned(), bounds, area });
    }

    #[test]
    fn a_turned_monitor_swaps_its_sides_and_a_named_workspace_keeps_its_name() {
        let monitor = monitor_at(&monitors(), 2000.0, 1500.0).unwrap();
        assert_eq!(monitor.area, Area { left: 1920, top: 0, right: 3000, bottom: 1920 });
        assert_eq!(monitor.workspace, "name:notes");
    }

    #[test]
    fn a_special_workspace_showing_is_in_front_unless_it_is_the_hiding_place() {
        let in_front = |special: &str| {
            let mut monitors = monitors();
            monitors[0]["specialWorkspace"] = json!({ "id": -98, "name": special });
            monitor_at(&monitors, 100.0, 100.0).unwrap().workspace
        };
        assert_eq!(in_front("special:whatsapp"), "special:whatsapp");
        assert_eq!(in_front(""), "3");
        assert_eq!(in_front(HIDING_PLACE), "3");
    }

    #[test]
    fn the_mouse_over_a_bar_counts_as_on_its_monitor() {
        assert_eq!(monitor_at(&monitors(), 100.0, 10.0).unwrap().workspace, "3");
    }

    #[test]
    fn with_the_mouse_off_every_monitor_the_focused_one_is_used() {
        assert_eq!(monitor_at(&monitors(), -500.0, 0.0).unwrap().workspace, "name:notes");
        assert!(monitor_at(&json!([]), 0.0, 0.0).is_none());
    }

    #[test]
    fn showing_moves_sizes_places_and_focuses_the_window() {
        let monitor = monitor_at(&monitors(), 100.0, 100.0).unwrap();
        let window = "'address:0xabc'";
        assert_eq!(
            show_dispatchers("0xabc", SHAPE, &monitor),
            [
                format!("hl.dsp.window.set_prop({{ prop = 'no_anim', value = '1', window = {window} }})"),
                format!("hl.dsp.window.move({{ workspace = '3', follow = false, window = {window} }})"),
                format!("hl.dsp.window.float({{ action = 'enable', window = {window} }})"),
                format!("hl.dsp.window.resize({{ x = 760, y = 56, window = {window} }})"),
                format!("hl.dsp.window.move({{ x = 580, y = 445, window = {window} }})"),
                format!("hl.dsp.focus({{ window = {window} }})"),
            ]
        );
    }

    #[test]
    fn showing_and_hiding_go_through_the_socket() {
        let fake = FakeHyprland::start(|request| match request {
            "j/cursorpos" => r#"{"x": 10, "y": 10}"#.to_owned(),
            "j/monitors" => monitors().to_string(),
            request if request.starts_with("[[BATCH]]") => {
                vec!["ok"; request.matches("dispatch ").count()].join("\n\n\n")
            }
            _ => "ok".to_owned(),
        });
        let state = State { address: Some("0xabc".to_owned()), shown: true, shape: Some(SHAPE) };
        show(&fake.hyprland, &state).unwrap();
        hide(&fake.hyprland, &state).unwrap();
        let requests = fake.requests();
        assert_eq!(requests.len(), 4, "{requests:?}");
        assert!(requests[2].contains("dispatch hl.dsp.window.move({ workspace = '3'"), "{}", requests[2]);
        assert_eq!(
            requests[3],
            "[[BATCH]]dispatch hl.dsp.window.set_prop({ prop = 'no_anim', value = '1', window = 'address:0xabc' });\
             dispatch hl.dsp.window.move({ workspace = 'special:rlauncher', follow = false, window = 'address:0xabc' })"
        );
    }

    #[test]
    fn a_resize_keeps_the_corner_where_it_is() {
        let fake = FakeHyprland::start(|request| match request {
            "j/clients" => r#"[{"address": "0x1", "at": [0, 0]}, {"address": "0xabc", "at": [580, 422]}]"#.to_owned(),
            _ => ["ok"; 3].join("\n\n\n"),
        });
        resize(&fake.hyprland, "0xabc", Shape { height: 300.0, ..SHAPE }, true).unwrap();
        assert!(resize(&fake.hyprland, "0xdef", SHAPE, true).is_err(), "a window that is gone has no corner");
        assert_eq!(
            fake.requests()[1],
            "[[BATCH]]dispatch hl.dsp.window.set_prop({ prop = 'no_anim', value = '0', window = 'address:0xabc' });\
             dispatch hl.dsp.window.resize({ x = 760, y = 300, window = 'address:0xabc' });\
             dispatch hl.dsp.window.move({ x = 580, y = 422, window = 'address:0xabc' })"
        );
    }

    #[test]
    fn nothing_is_asked_of_hyprland_before_the_window_is_found() {
        let fake = FakeHyprland::start(|_| "ok".to_owned());
        let state = State { address: None, shown: true, shape: Some(SHAPE) };
        show(&fake.hyprland, &state).unwrap();
        hide(&fake.hyprland, &state).unwrap();
        assert!(fake.requests().is_empty());
    }

    #[test]
    fn addresses_round_trip_through_isize() {
        assert_eq!(parse_address("0x55d1c0a3b2f0").map(format_address).as_deref(), Some("0x55d1c0a3b2f0"));
        assert_eq!(parse_address("55d1"), None);
    }

    #[test]
    fn terminals_are_known_by_their_class() {
        assert!(is_terminal("kitty") && is_terminal("Alacritty") && is_terminal("com.mitchellh.ghostty"));
        assert!(!is_terminal("firefox"));
    }
}
