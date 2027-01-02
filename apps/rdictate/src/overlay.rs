//! The voice's light (`glow.rs`) on the screen, along the bottom edge of the
//! focused window: a layer surface that takes no clicks and no keys, on a thread
//! of its own for as long as a recording lasts.
//!
//! The picture is small and soft, so the processor draws it, and the compositor
//! enlarges it on a scaled screen. Each recording connects afresh, as
//! `keyboard.rs` does, so the running copy lives through compositor restarts.

use std::fs::{self, File, OpenOptions};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use hyprland::Hyprland;
use serde_json::Value;
use viewer::palette;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

use crate::glow::{self, Glow};
use crate::microphone::Ear;

/// The light's size in the compositor's pixels; a narrower window narrows it.
const WIDEST: u32 = 1152;
const HIGH: u32 = 88;
/// How often Hyprland is asked where the window is: it says nothing of a window
/// that is moved or resized.
const LOOK_AGAIN: Duration = Duration::from_millis(200);
/// A picture being shown, one waiting, and one to draw in.
const PICTURES: usize = 3;
/// Bytes to a pixel.
const PIXEL: u32 = 4;

/// Where the light stands.
#[derive(Debug, Clone, PartialEq)]
struct Place {
    /// The monitor's name, or `None` for the one the compositor picks.
    monitor: Option<String>,
    /// From the monitor's left and bottom edges; `None` is its middle.
    left: Option<i32>,
    up: i32,
    wide: u32,
}

/// The middle of the screen's bottom edge, when no window has the focus or there
/// is no Hyprland to say which has.
const BOTTOM_OF_THE_SCREEN: Place = Place { monitor: None, left: None, up: 0, wide: WIDEST };

/// On the bottom edge of `window` (Hyprland's `activewindow`), or of its monitor
/// where the window hangs below that.
fn place(window: &Value, monitors: &Value) -> Option<Place> {
    let number = |value: &Value| value.as_f64();
    let (left, top) = (number(&window["at"][0])?, number(&window["at"][1])?);
    let (wide, high) = (number(&window["size"][0])?, number(&window["size"][1])?);
    let monitor = monitors.as_array()?.iter().find(|monitor| monitor["id"] == window["monitor"])?;
    // A monitor's size is in its own pixels, before it is turned; a window's is not.
    let turned = number(&monitor["transform"]).is_some_and(|turn| turn % 2.0 == 1.0);
    let screen_high = number(&monitor[if turned { "width" } else { "height" }])? / number(&monitor["scale"])?;
    let bottom = (top + high - number(&monitor["y"])?).min(screen_high);
    let light = wide.clamp(1.0, f64::from(WIDEST));
    Some(Place {
        monitor: Some(monitor["name"].as_str()?.to_owned()),
        left: Some((left - number(&monitor["x"])? + (wide - light) / 2.0).round() as i32),
        up: (screen_high - bottom).round() as i32,
        wide: light as u32,
    })
}

fn find_place() -> Place {
    let asked = || {
        let hyprland = Hyprland::connect().ok()?;
        place(&hyprland.json("activewindow").ok()?, &hyprland.json("monitors").ok()?)
    };
    asked().unwrap_or(BOTTOM_OF_THE_SCREEN)
}

/// The light while it shows. Dropped, it fades and its thread ends.
pub struct Overlay {
    over: Arc<AtomicBool>,
}

impl Overlay {
    /// Shows the light of what `ear` hears. An error means the compositor cannot
    /// show one, before anything is on the screen.
    pub fn show(ear: Ear, scratch: &Path) -> Result<Overlay, String> {
        let mut screen = Screen::connect(scratch)?;
        let over = Arc::new(AtomicBool::new(false));
        let ended = Arc::clone(&over);
        thread::spawn(move || {
            // Once shown, a light that fails just goes: the recording matters more.
            let _ = screen.follow(ear, &ended);
        });
        Ok(Overlay { over })
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

/// The connection to the compositor and the surface on it.
struct Screen {
    queue: EventQueue<State>,
    state: State,
    compositor: WlCompositor,
    shm: WlShm,
    shell: ZwlrLayerShellV1,
    surface: Surface,
    place: Place,
    pictures: Option<Pictures>,
    file: File,
}

impl Screen {
    fn connect(scratch: &Path) -> Result<Screen, String> {
        let connection = Connection::connect_to_env().map_err(|error| format!("no Wayland display: {error}"))?;
        let (globals, mut queue) =
            registry_queue_init::<State>(&connection).map_err(|error| format!("Wayland: {error}"))?;
        let handle = queue.handle();
        let missing = |what: &str| format!("the compositor offers no {what}");
        let compositor = globals.bind(&handle, 1..=4, ()).map_err(|_| missing("wl_compositor"))?;
        let shm = globals.bind(&handle, 1..=1, ()).map_err(|_| missing("wl_shm"))?;
        let shell = globals.bind(&handle, 1..=4, ()).map_err(|_| missing("zwlr_layer_shell_v1"))?;
        let mut state = State::default();
        // An output says its name from version 4 on.
        for global in globals.contents().clone_list() {
            if global.interface == WlOutput::interface().name && global.version >= 4 {
                let output = globals.registry().bind(global.name, 4, &handle, state.monitors.len());
                state.monitors.push((output, String::new()));
            }
        }
        queue.roundtrip(&mut state).map_err(|error| format!("Wayland: {error}"))?;
        let place = find_place();
        let surface = Surface::new(&compositor, &shell, &place, &state, &handle);
        Ok(Screen {
            queue,
            state,
            compositor,
            shm,
            shell,
            surface,
            place,
            pictures: None,
            file: scratch_file(scratch)?,
        })
    }

    /// Draws until the recording is over and the light has gone.
    fn follow(&mut self, mut ear: Ear, over: &AtomicBool) -> Result<(), String> {
        let mut glow = Glow::new();
        let mut picture = Vec::new();
        let step = Duration::from_secs(1) / glow::STEPS;
        let (mut next, mut looked) = (Instant::now(), Instant::now());
        palette::refresh();
        while !glow.is_gone() {
            if over.load(Ordering::Relaxed) {
                glow.leave();
            } else if looked.elapsed() >= LOOK_AGAIN {
                looked = Instant::now();
                self.move_to(find_place());
            }
            glow.step(ear.peak());
            self.draw(&glow, &mut picture)?;
            self.queue.roundtrip(&mut self.state).map_err(|error| format!("Wayland: {error}"))?;
            if self.state.closed {
                break;
            }
            // A late step is not made up for with a burst of them.
            next = (next + step).max(Instant::now());
            thread::sleep(next - Instant::now());
        }
        self.surface.remove();
        self.queue.roundtrip(&mut self.state).map_err(|error| format!("Wayland: {error}"))?;
        Ok(())
    }

    fn move_to(&mut self, place: Place) {
        if place == self.place {
            return;
        }
        if place.monitor == self.place.monitor {
            self.surface.put(&place);
        } else {
            // A surface stays on the monitor it was made for.
            self.surface.remove();
            self.state.size = None;
            self.surface = Surface::new(&self.compositor, &self.shell, &place, &self.state, &self.queue.handle());
        }
        self.place = place;
    }

    fn draw(&mut self, glow: &Glow, picture: &mut Vec<u8>) -> Result<(), String> {
        // Nothing may be shown before the compositor has said the size.
        let Some(size) = self.state.size else { return Ok(()) };
        if self.pictures.as_ref().is_none_or(|pictures| pictures.size != size) {
            self.state.busy = [false; PICTURES];
            self.state.generation += 1;
            self.pictures =
                Some(Pictures::new(&self.file, &self.shm, size, self.state.generation, &self.queue.handle())?);
        }
        let (Some(pictures), Some(free)) = (&self.pictures, self.state.busy.iter().position(|busy| !busy)) else {
            return Ok(());
        };
        let colours = glow::colours(palette::ACCENT.get(), palette::TEXT.get());
        glow.paint(size.0 as usize, size.1 as usize, colours, picture);
        self.file.write_all_at(picture, (free * picture.len()) as u64).map_err(|error| error.to_string())?;
        self.surface.surface.attach(Some(&pictures.buffers[free]), 0, 0);
        self.surface.surface.damage(0, 0, i32::MAX, i32::MAX);
        self.surface.surface.commit();
        self.state.busy[free] = true;
        Ok(())
    }
}

/// A file in memory that only the compositor and this copy can reach.
fn scratch_file(scratch: &Path) -> Result<File, String> {
    let path = scratch.join(format!("rDictate-glow-{}", std::process::id()));
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path);
    let _ = fs::remove_file(&path);
    file.map_err(|error| format!("{}: {error}", path.display()))
}

struct Surface {
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
}

impl Surface {
    fn new(
        compositor: &WlCompositor,
        shell: &ZwlrLayerShellV1,
        place: &Place,
        state: &State,
        handle: &QueueHandle<State>,
    ) -> Surface {
        let surface = compositor.create_surface(handle, ());
        // An empty region: every click goes to what is under the light.
        let nowhere = compositor.create_region(handle, ());
        surface.set_input_region(Some(&nowhere));
        nowhere.destroy();
        let monitor = state.monitors.iter().find(|(_, name)| Some(name) == place.monitor.as_ref());
        let output = monitor.map(|(output, _)| output);
        let layer = shell.get_layer_surface(&surface, output, Layer::Overlay, "rDictate".to_owned(), handle, ());
        // Over the bar too, if that is where the window ends.
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        let made = Surface { surface, layer };
        made.put(place);
        made
    }

    fn put(&self, place: &Place) {
        self.layer.set_anchor(place.left.map_or(Anchor::Bottom, |_| Anchor::Bottom | Anchor::Left));
        self.layer.set_margin(0, 0, place.up, place.left.unwrap_or(0));
        self.layer.set_size(place.wide, HIGH);
        self.surface.commit();
    }

    fn remove(&self) {
        self.layer.destroy();
        self.surface.destroy();
    }
}

/// The pictures of one size, one after another in the file.
struct Pictures {
    size: (u32, u32),
    buffers: Vec<WlBuffer>,
}

impl Pictures {
    fn new(
        file: &File,
        shm: &WlShm,
        size: (u32, u32),
        generation: u32,
        handle: &QueueHandle<State>,
    ) -> Result<Pictures, String> {
        let (row, whole) = (size.0 * PIXEL, size.0 * size.1 * PIXEL);
        let all = whole * PICTURES as u32;
        // It only ever grows: the compositor may still be reading the last ones.
        if file.metadata().map_err(|error| error.to_string())?.len() < u64::from(all) {
            file.set_len(u64::from(all)).map_err(|error| error.to_string())?;
        }
        let pool = shm.create_pool(file.as_fd(), all as i32, handle, ());
        let buffer = |index: usize| {
            let start = (whole * index as u32) as i32;
            let (wide, high) = (size.0 as i32, size.1 as i32);
            pool.create_buffer(start, wide, high, row as i32, Format::Argb8888, handle, (generation, index))
        };
        let buffers = (0..PICTURES).map(buffer).collect();
        pool.destroy();
        Ok(Pictures { size, buffers })
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.buffers.iter().for_each(WlBuffer::destroy);
    }
}

/// What the compositor has said.
#[derive(Default)]
struct State {
    monitors: Vec<(WlOutput, String)>,
    /// The size the surface is to have, once it is known.
    size: Option<(u32, u32)>,
    /// The pictures the compositor still reads.
    busy: [bool; PICTURES],
    /// Which pictures those are, so a word about older ones is not taken for them.
    generation: u32,
    closed: bool,
}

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

impl Dispatch<WlOutput, usize> for State {
    fn event(
        state: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        &index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event {
            state.monitors[index].1 = name;
        }
    }
}

impl Dispatch<WlBuffer, (u32, usize)> for State {
    fn event(
        state: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        &(generation, index): &(u32, usize),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) && generation == state.generation {
            state.busy[index] = false;
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for State {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, width, height } => {
                layer.ack_configure(serial);
                state.size = Some((width.max(1), height.max(1)));
            }
            zwlr_layer_surface_v1::Event::Closed => state.closed = true,
            _ => {}
        }
    }
}

delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlRegion);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlShmPool);
delegate_noop!(State: ignore WlSurface);
delegate_noop!(State: ignore ZwlrLayerShellV1);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn monitors() -> Value {
        json!([
            { "id": 0, "name": "HDMI-A-1", "x": 5120, "y": 0, "width": 1920, "height": 1080, "scale": 1.0, "transform": 1 },
            { "id": 1, "name": "DP-1", "x": 0, "y": 0, "width": 7680, "height": 2160, "scale": 1.5, "transform": 0 },
        ])
    }

    fn window(at: [i32; 2], size: [i32; 2], monitor: i32) -> Value {
        json!({ "at": at, "size": size, "monitor": monitor })
    }

    fn placed(monitor: &str, left: i32, up: i32, wide: u32) -> Option<Place> {
        Some(Place { monitor: Some(monitor.to_owned()), left: Some(left), up, wide })
    }

    #[test]
    fn the_light_stands_in_the_middle_of_a_windows_bottom_edge_on_a_scaled_screen() {
        let window = window([1289, 54], [2542, 1376], 1);
        assert_eq!(place(&window, &monitors()), placed("DP-1", 1984, 10, 1152));
    }

    #[test]
    fn a_narrow_window_gets_a_light_of_its_own_width_on_its_own_turned_screen() {
        let window = window([5220, 100], [400, 300], 0);
        assert_eq!(place(&window, &monitors()), placed("HDMI-A-1", 100, 1520, 400));
    }

    #[test]
    fn a_window_that_hangs_below_the_screen_is_lit_at_the_screens_edge() {
        let window = window([0, 1000], [1000, 900], 1);
        assert_eq!(place(&window, &monitors()), placed("DP-1", 0, 0, 1000));
    }

    #[test]
    fn with_no_window_there_is_no_place_by_one() {
        assert_eq!(place(&json!({}), &monitors()), None);
        assert_eq!(place(&window([0, 0], [10, 10], 7), &monitors()), None);
    }

    #[test]
    #[ignore = "shows the light on the screen for five seconds"]
    fn the_light_shows_on_the_screen() {
        let (ear, sound) = Ear::fed();
        let overlay = Overlay::show(ear, &std::env::temp_dir()).unwrap();
        for moment in 0..250 {
            // Syllables, four a second, in a room that is not quite silent.
            let syllable = (moment as f32 * 0.02 * 4.0 * std::f32::consts::PI).sin().max(0.0);
            sound.lock().unwrap().extend([0.002 + 0.4 * syllable; 320]);
            thread::sleep(Duration::from_millis(20));
        }
        drop(overlay);
        thread::sleep(Duration::from_millis(500));
    }
}
