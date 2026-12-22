//! Videos, played by libmpv. mpv decodes, keeps time and plays the sound
//! itself; it draws each frame into a picture on the graphics card that rView
//! owns, through mpv's render interface, and the window copies that picture
//! into the view when it paints. mpv wakes the window for each new frame and
//! after each change it should look at, so a paused video costs nothing.
//!
//! What differs per system, the library's name and how OpenGL's functions are
//! found, is in `video/linux.rs` and `video/win32.rs`.

#[cfg(target_os = "linux")]
mod linux;
mod mpv;
#[cfg(windows)]
mod win32;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(windows)]
use win32 as system;

pub use system::wayland_display;

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr;

use eframe::egui;
use eframe::egui::epaint::ViewportInPixels;
use eframe::glow::{self, HasContext};

use mpv::{Handle, Mpv, OpenGlFbo, OpenGlInitParams, RenderContext, RenderParam};

/// What happened since the window last asked.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The file opened and is playing.
    Loaded,
    /// The file could not be played, and why.
    Failed(String),
}

/// What the status line shows about the video.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    /// Seconds from the start.
    pub position: Option<f64>,
    pub duration: Option<f64>,
    pub paused: bool,
    pub muted: bool,
    /// In percent, 100 as recorded.
    pub volume: Option<f64>,
    /// The size the video was recorded at, in pixels.
    pub size: Option<[i64; 2]>,
}

/// The picture mpv draws into, sized to the view in screen pixels.
struct Target {
    framebuffer: glow::Framebuffer,
    texture: glow::Texture,
    size: [i32; 2],
    /// Whether it holds a frame drawn at this size.
    drawn: bool,
}

pub struct Player {
    mpv: &'static Mpv,
    handle: *mut Handle,
    /// Null until `start_drawing`.
    render: *mut RenderContext,
    /// The window to wake, handed to mpv's callbacks; null in the tests.
    wake: *mut egui::Context,
    target: Option<Target>,
    /// mpv's playlist id for the file `load` opened last, so a failure of a
    /// file it was told to drop is not taken for the new one's.
    entry: Option<i64>,
}

// mpv's handle is safe to use from any thread; the window keeps the player
// behind a lock, which the paint callback takes on the window's own thread.
unsafe impl Send for Player {}

/// The window is woken from mpv's own threads, which is what egui's `Context` is for.
unsafe extern "C" fn wake_window(data: *mut c_void) {
    if let Some(ctx) = unsafe { data.cast::<egui::Context>().as_ref() } {
        ctx.request_repaint();
    }
}

unsafe extern "C" fn gl_function(_: *mut c_void, name: *const c_char) -> *mut c_void {
    system::gl_function(unsafe { CStr::from_ptr(name) })
}

impl Player {
    /// Starts mpv. `wake` is the window to wake when there is something to
    /// show; without one, as in the tests, mpv plays to nowhere.
    pub fn new(wake: Option<egui::Context>) -> Result<Self, String> {
        let mpv = mpv::library()?;
        let handle = unsafe { (mpv.create)() };
        if handle.is_null() {
            return Err("libmpv could not start".to_owned());
        }
        let windowed = wake.is_some();
        let wake = wake.map_or(ptr::null_mut(), |ctx| Box::into_raw(Box::new(ctx)));
        let player = Self { mpv, handle, render: ptr::null_mut(), wake, target: None, entry: None };
        let options = [
            // Frames go to rView's picture, or nowhere in the tests.
            ("vo", if windowed { "libmpv" } else { "null" }),
            ("ao", if windowed { "" } else { "null" }),
            // Stays on the last frame at the end, as a viewer should, rather than closing.
            ("keep-open", "yes"),
            ("idle", "yes"),
            // Decoding on the graphics card where mpv knows it to be reliable.
            ("hwdec", "auto-safe"),
            // Subtitles beside the video are found when their name starts with the video's.
            ("sub-auto", "fuzzy"),
            ("input-default-bindings", "no"),
            ("osc", "no"),
            ("terminal", "no"),
        ];
        for (name, value) in options.into_iter().filter(|(_, value)| !value.is_empty()) {
            player.option(name, value)?;
        }
        // The bars around a video match the window; mpv 0.38 renamed the
        // option, so the older name is tried after the newer.
        if player.option("background-color", BACKGROUND).is_err() {
            let _ = player.option("background", BACKGROUND);
        }
        player.check(unsafe { (mpv.initialize)(handle) })?;
        unsafe { (mpv.set_wakeup_callback)(handle, Some(wake_window), player.wake.cast()) };
        Ok(player)
    }

    /// Connects mpv to the window's OpenGL. Call it on the window's thread
    /// while its OpenGL is current, before the first video is loaded: mpv
    /// shows no video that was loaded before it could draw. On Wayland,
    /// `wayland_display` lets mpv decode on the graphics card.
    pub fn start_drawing(&mut self, wayland_display: *mut c_void) -> Result<(), String> {
        if !self.render.is_null() {
            return Ok(());
        }
        let mut init = OpenGlInitParams { get_proc_address: gl_function, get_proc_address_ctx: ptr::null_mut() };
        let mut params = vec![
            RenderParam { kind: mpv::RENDER_PARAM_API_TYPE, data: c"opengl".as_ptr().cast_mut().cast() },
            RenderParam { kind: mpv::RENDER_PARAM_OPENGL_INIT_PARAMS, data: (&raw mut init).cast() },
        ];
        if !wayland_display.is_null() {
            params.push(RenderParam { kind: mpv::RENDER_PARAM_WL_DISPLAY, data: wayland_display });
        }
        params.push(RenderParam { kind: mpv::RENDER_PARAM_INVALID, data: ptr::null_mut() });
        let mut render = ptr::null_mut();
        self.check(unsafe { (self.mpv.render_context_create)(&mut render, self.handle, params.as_mut_ptr()) })?;
        self.render = render;
        unsafe { (self.mpv.render_context_set_update_callback)(render, Some(wake_window), self.wake.cast()) };
        Ok(())
    }

    /// Plays `path` from its start, upright and playing, in place of what
    /// was playing. The volume and mute carry over, as in any player.
    pub fn load(&mut self, path: &Path) -> Result<(), String> {
        if let Some(target) = &mut self.target {
            target.drawn = false;
        }
        self.set("pause", "no")?;
        self.set("video-rotate", "0")?;
        let path = path_text(path)?;
        self.run(&[c"loadfile", &path])?;
        // `loadfile` clears the playlist and adds the file at its end.
        let last = self.property::<i64>(c"playlist-count", mpv::FORMAT_INT64).unwrap_or(1) - 1;
        let id = CString::new(format!("playlist/{last}/id")).map_err(|error| error.to_string())?;
        self.entry = self.property(&id, mpv::FORMAT_INT64);
        Ok(())
    }

    /// Steps `count` frames on, or back when it is negative, then pauses. It is
    /// one counted step: mpv does not add up back steps sent one after another,
    /// and a large count would otherwise be as many commands on the window's thread.
    /// Only a seek can go back.
    pub fn step_frames(&self, count: i32) -> Result<(), String> {
        let frames = count.to_string();
        if count > 0 { self.command(&["frame-step", &frames]) } else { self.command(&["frame-step", &frames, "seek"]) }
    }

    pub fn stop(&self) {
        let _ = self.run(&[c"stop"]);
    }

    /// Runs an mpv command, such as `seek 5 relative`.
    pub fn command(&self, words: &[&str]) -> Result<(), String> {
        let words: Vec<CString> = words
            .iter()
            .map(|word| CString::new(*word).map_err(|error| error.to_string()))
            .collect::<Result<_, _>>()?;
        let words: Vec<&CStr> = words.iter().map(CString::as_c_str).collect();
        self.run(&words)
    }

    fn run(&self, words: &[&CStr]) -> Result<(), String> {
        let mut pointers: Vec<*const c_char> = words.iter().map(|word| word.as_ptr()).collect();
        pointers.push(ptr::null());
        self.check(unsafe { (self.mpv.command)(self.handle, pointers.as_mut_ptr()) })
    }

    pub fn set(&self, name: &str, value: &str) -> Result<(), String> {
        let (name, value) = (text(name)?, text(value)?);
        self.check(unsafe { (self.mpv.set_property_string)(self.handle, name.as_ptr(), value.as_ptr()) })
    }

    fn option(&self, name: &str, value: &str) -> Result<(), String> {
        let (name, value) = (text(name)?, text(value)?);
        self.check(unsafe { (self.mpv.set_option_string)(self.handle, name.as_ptr(), value.as_ptr()) })
    }

    fn property<T: Default>(&self, name: &CStr, format: c_int) -> Option<T> {
        let mut value = T::default();
        let code = unsafe { (self.mpv.get_property)(self.handle, name.as_ptr(), format, (&raw mut value).cast()) };
        (code >= 0).then_some(value)
    }

    /// A property as text, such as `sid`, the subtitle track shown.
    pub fn text(&self, name: &CStr) -> Option<String> {
        let pointer: *mut c_char = self.property::<usize>(name, mpv::FORMAT_STRING)? as *mut c_char;
        if pointer.is_null() {
            return None;
        }
        let text = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned();
        unsafe { (self.mpv.free)(pointer.cast()) };
        Some(text)
    }

    pub fn state(&self) -> State {
        let flag = |name| self.property::<c_int>(name, mpv::FORMAT_FLAG).is_some_and(|flag| flag != 0);
        let width = self.property::<i64>(c"width", mpv::FORMAT_INT64);
        let height = self.property::<i64>(c"height", mpv::FORMAT_INT64);
        State {
            position: self.property(c"time-pos", mpv::FORMAT_DOUBLE),
            duration: self.property(c"duration", mpv::FORMAT_DOUBLE),
            paused: flag(c"pause"),
            muted: flag(c"mute"),
            volume: self.property(c"volume", mpv::FORMAT_DOUBLE),
            size: width.zip(height).map(|(width, height)| [width, height]),
        }
    }

    /// What has happened since the last call, without waiting.
    pub fn events(&self) -> Vec<Event> {
        let mut events = Vec::new();
        loop {
            let event = unsafe { &*(self.mpv.wait_event)(self.handle, 0.0) };
            match event.event_id {
                mpv::EVENT_NONE => return events,
                mpv::EVENT_FILE_LOADED => events.push(Event::Loaded),
                mpv::EVENT_END_FILE if !event.data.is_null() => {
                    let ended = unsafe { &*event.data.cast::<mpv::EventEndFile>() };
                    let ours = self.entry.is_none_or(|entry| entry == ended.playlist_entry_id);
                    if ended.reason == mpv::END_FILE_REASON_ERROR && ours {
                        events.push(Event::Failed(self.error(ended.error)));
                    }
                }
                _ => {}
            }
        }
    }

    /// Copies the newest frame into `onto` over `viewport`, the view's place
    /// in screen pixels, having mpv draw it first if it is new or the view
    /// changed size. Called from the window's paint callback.
    pub fn paint(&mut self, gl: &glow::Context, viewport: ViewportInPixels, onto: Option<glow::Framebuffer>) {
        let size = [viewport.width_px, viewport.height_px];
        if self.render.is_null() || size[0] <= 0 || size[1] <= 0 {
            return;
        }
        if self.target.as_ref().is_none_or(|target| target.size != size) {
            self.release(gl);
            match unsafe { make_target(gl, size) } {
                Ok(target) => self.target = Some(target),
                Err(_) => return,
            }
        }
        let Some(target) = &mut self.target else { return };
        let new_frame = unsafe { (self.mpv.render_context_update)(self.render) } & mpv::RENDER_UPDATE_FRAME != 0;
        unsafe {
            // egui clips with the scissor test, which would clip mpv's drawing and the copy.
            gl.disable(glow::SCISSOR_TEST);
            if new_frame || !target.drawn {
                let mut fbo =
                    OpenGlFbo { fbo: target.framebuffer.0.get() as c_int, w: size[0], h: size[1], internal_format: 0 };
                // The picture is copied as it lies, and OpenGL counts rows from the bottom.
                let mut flip: c_int = 1;
                // mpv would otherwise hold up the window until the frame is due.
                let mut block: c_int = 0;
                let mut params = [
                    RenderParam { kind: mpv::RENDER_PARAM_OPENGL_FBO, data: (&raw mut fbo).cast() },
                    RenderParam { kind: mpv::RENDER_PARAM_FLIP_Y, data: (&raw mut flip).cast() },
                    RenderParam { kind: mpv::RENDER_PARAM_BLOCK_FOR_TARGET_TIME, data: (&raw mut block).cast() },
                    RenderParam { kind: mpv::RENDER_PARAM_INVALID, data: ptr::null_mut() },
                ];
                (self.mpv.render_context_render)(self.render, params.as_mut_ptr());
                target.drawn = true;
            }
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(target.framebuffer));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, onto);
            let (left, bottom) = (viewport.left_px, viewport.from_bottom_px);
            gl.blit_framebuffer(
                0,
                0,
                size[0],
                size[1],
                left,
                bottom,
                left + size[0],
                bottom + size[1],
                glow::COLOR_BUFFER_BIT,
                glow::NEAREST,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, onto);
        }
    }

    /// Lets go of the picture mpv draws into. Call it with the window's
    /// OpenGL current, before the player is dropped.
    pub fn release(&mut self, gl: &glow::Context) {
        if let Some(target) = self.target.take() {
            unsafe {
                gl.delete_framebuffer(target.framebuffer);
                gl.delete_texture(target.texture);
            }
        }
    }

    fn check(&self, code: c_int) -> Result<(), String> {
        if code >= 0 { Ok(()) } else { Err(self.error(code)) }
    }

    fn error(&self, code: c_int) -> String {
        unsafe { CStr::from_ptr((self.mpv.error_string)(code)) }.to_string_lossy().into_owned()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            // The drawing side goes first, as mpv requires.
            if !self.render.is_null() {
                (self.mpv.render_context_free)(self.render);
            }
            (self.mpv.terminate_destroy)(self.handle);
            if !self.wake.is_null() {
                drop(Box::from_raw(self.wake));
            }
        }
    }
}

/// The colour of the bars beside a video that does not fill the view: the
/// window's own background, `viewer::bars::BACKGROUND`.
const BACKGROUND: &str = "#1a1b26";

unsafe fn make_target(gl: &glow::Context, size: [i32; 2]) -> Result<Target, String> {
    unsafe {
        let texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        let empty = glow::PixelUnpackData::Slice(None);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            size[0],
            size[1],
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            empty,
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
        let framebuffer = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(texture), 0);
        let complete = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        if !complete {
            gl.delete_framebuffer(framebuffer);
            gl.delete_texture(texture);
            return Err("the graphics card would not draw into a picture".to_owned());
        }
        Ok(Target { framebuffer, texture, size, drawn: false })
    }
}

fn text(text: &str) -> Result<CString, String> {
    CString::new(text).map_err(|error| error.to_string())
}

/// A path as mpv takes it: its bytes on Linux, UTF-8 on Windows.
fn path_text(path: &Path) -> Result<CString, String> {
    #[cfg(unix)]
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec();
    #[cfg(windows)]
    let bytes =
        path.to_str().ok_or_else(|| format!("{} is not a name mpv can open", path.display()))?.as_bytes().to_vec();
    CString::new(bytes).map_err(|error| error.to_string())
}

/// `seconds` as the status line shows it: `1:05`, or `1:02:05` past an hour.
pub fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (whole / 3600, whole / 60 % 60, whole % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::{Duration, Instant};

    /// mpv itself makes the test video: two seconds of a test pattern.
    const TEST_VIDEO: &str = "av://lavfi:testsrc=duration=2:size=320x240:rate=25";

    fn player() -> Player {
        Player::new(None).unwrap_or_else(|problem| panic!("{problem}; the video tests need libmpv"))
    }

    fn wait_for(player: &Player, wanted: impl Fn(&Event) -> bool) -> Event {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(20) {
            if let Some(event) = player.events().into_iter().find(|event| wanted(event)) {
                return event;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("mpv sent no such event in time");
    }

    #[test]
    fn a_video_loads_and_reports_its_size() {
        let mut player = player();
        player.load(Path::new(TEST_VIDEO)).unwrap();
        assert_eq!(wait_for(&player, |event| *event == Event::Loaded), Event::Loaded);
        // Where it is becomes known with its first frame, a moment after it loads.
        let start = Instant::now();
        let mut state = player.state();
        while state.position.is_none() && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
            state = player.state();
        }
        assert!(state.position.is_some(), "{state:?}");
        assert_eq!(state.size, Some([320, 240]));
    }

    #[test]
    fn pausing_and_muting_show_in_the_state() {
        let mut player = player();
        player.load(Path::new(TEST_VIDEO)).unwrap();
        wait_for(&player, |event| *event == Event::Loaded);
        player.command(&["set", "pause", "yes"]).unwrap();
        player.command(&["cycle", "mute"]).unwrap();
        let state = player.state();
        assert!(state.paused && state.muted, "{state:?}");
        player.set("volume", "50").unwrap();
        assert_eq!(player.state().volume, Some(50.0));
    }

    #[test]
    fn a_file_that_will_not_play_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("broken.mp4");
        std::fs::write(&path, b"not a video").unwrap();
        let mut player = player();
        player.load(&path).unwrap();
        let Event::Failed(problem) = wait_for(&player, |event| matches!(event, Event::Failed(_))) else {
            unreachable!()
        };
        assert!(!problem.is_empty());
    }

    #[test]
    fn a_failure_of_the_file_before_is_not_taken_for_the_one_now_playing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("broken.mp4");
        std::fs::write(&path, b"not a video").unwrap();
        let mut player = player();
        player.load(&path).unwrap();
        // mpv is idle once it has given up on the file, its failure still unread.
        let start = Instant::now();
        while player.property::<c_int>(c"idle-active", mpv::FORMAT_FLAG) != Some(1) {
            assert!(start.elapsed() < Duration::from_secs(20), "mpv never gave up on the file");
            std::thread::sleep(Duration::from_millis(20));
        }
        player.load(Path::new(TEST_VIDEO)).unwrap();
        let mut seen = Vec::new();
        while !seen.contains(&Event::Loaded) {
            assert!(start.elapsed() < Duration::from_secs(20), "the video never loaded");
            seen.extend(player.events());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!seen.iter().any(|event| matches!(event, Event::Failed(_))), "{seen:?}");
    }

    /// Plays the test video half a second in, pauses it, steps `frames` and
    /// checks it lands that many frames of its 25 a second away.
    fn step_and_check(frames: i32) {
        let mut player = player();
        // A lavfi source cannot seek, so a step back goes through mpv's cache.
        player.set("cache", "yes").unwrap();
        player.load(Path::new(TEST_VIDEO)).unwrap();
        wait_for(&player, |event| *event == Event::Loaded);
        let start = Instant::now();
        let mut state = player.state();
        while state.position.is_none_or(|position| position < 0.5) {
            assert!(start.elapsed() < Duration::from_secs(20), "the video never played: {state:?}");
            std::thread::sleep(Duration::from_millis(20));
            state = player.state();
        }
        player.command(&["set", "pause", "yes"]).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let paused = player.state().position.unwrap();
        player.step_frames(frames).unwrap();
        let wanted = paused + f64::from(frames) / 25.0;
        let mut position = player.state().position;
        while position.is_none_or(|position| (position - wanted).abs() > 0.01) {
            assert!(start.elapsed() < Duration::from_secs(20), "{paused} s went to {position:?}, not {wanted}");
            std::thread::sleep(Duration::from_millis(20));
            position = player.state().position;
        }
    }

    #[test]
    fn a_counted_step_back_goes_back_that_many_frames() {
        step_and_check(-5);
    }

    #[test]
    fn a_counted_step_on_goes_on_that_many_frames() {
        step_and_check(5);
    }

    #[test]
    fn subtitles_start_off_without_a_track() {
        let mut player = player();
        player.load(Path::new(TEST_VIDEO)).unwrap();
        wait_for(&player, |event| *event == Event::Loaded);
        assert_eq!(player.text(c"sid").as_deref(), Some("no"));
    }

    #[test]
    fn the_clock_shows_minutes_and_hours() {
        assert_eq!(clock(5.9), "0:05");
        assert_eq!(clock(65.0), "1:05");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(clock(-1.0), "0:00");
    }
}
