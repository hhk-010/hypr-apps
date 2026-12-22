//! The part of libmpv's C interface rView uses, loaded while running the way
//! rPDF loads PDFium: building needs no libmpv, and a missing one only stops
//! videos, with a message saying how to get it. The names and numbers follow
//! mpv's `client.h` and `render.h`, version 2 of the interface.

use std::ffi::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use libloading::Library;

#[repr(C)]
pub struct Handle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct RenderContext {
    _private: [u8; 0],
}

pub const FORMAT_STRING: c_int = 1;
pub const FORMAT_FLAG: c_int = 3;
pub const FORMAT_INT64: c_int = 4;
pub const FORMAT_DOUBLE: c_int = 5;

pub const EVENT_NONE: c_int = 0;
pub const EVENT_END_FILE: c_int = 7;
pub const EVENT_FILE_LOADED: c_int = 8;

pub const END_FILE_REASON_ERROR: c_int = 4;

pub const RENDER_PARAM_INVALID: c_int = 0;
pub const RENDER_PARAM_API_TYPE: c_int = 1;
pub const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const RENDER_PARAM_FLIP_Y: c_int = 4;
pub const RENDER_PARAM_WL_DISPLAY: c_int = 9;
pub const RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;

pub const RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
pub struct Event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct EventEndFile {
    pub reason: c_int,
    pub error: c_int,
    /// Which playlist entry ended (mpv 0.33 and later); the fields after it are not read.
    pub playlist_entry_id: i64,
}

#[repr(C)]
pub struct RenderParam {
    pub kind: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct OpenGlInitParams {
    pub get_proc_address: unsafe extern "C" fn(context: *mut c_void, name: *const c_char) -> *mut c_void,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct OpenGlFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

pub type Callback = unsafe extern "C" fn(data: *mut c_void);

/// The functions, looked up once. The library is kept with them so they stay valid.
pub struct Mpv {
    _library: Library,
    pub create: unsafe extern "C" fn() -> *mut Handle,
    pub initialize: unsafe extern "C" fn(*mut Handle) -> c_int,
    pub terminate_destroy: unsafe extern "C" fn(*mut Handle),
    pub set_option_string: unsafe extern "C" fn(*mut Handle, *const c_char, *const c_char) -> c_int,
    pub command: unsafe extern "C" fn(*mut Handle, *mut *const c_char) -> c_int,
    pub set_property_string: unsafe extern "C" fn(*mut Handle, *const c_char, *const c_char) -> c_int,
    pub get_property: unsafe extern "C" fn(*mut Handle, *const c_char, c_int, *mut c_void) -> c_int,
    pub free: unsafe extern "C" fn(*mut c_void),
    pub wait_event: unsafe extern "C" fn(*mut Handle, f64) -> *mut Event,
    pub set_wakeup_callback: unsafe extern "C" fn(*mut Handle, Option<Callback>, *mut c_void),
    pub error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    pub render_context_create: unsafe extern "C" fn(*mut *mut RenderContext, *mut Handle, *mut RenderParam) -> c_int,
    pub render_context_set_update_callback: unsafe extern "C" fn(*mut RenderContext, Option<Callback>, *mut c_void),
    pub render_context_update: unsafe extern "C" fn(*mut RenderContext) -> u64,
    pub render_context_render: unsafe extern "C" fn(*mut RenderContext, *mut RenderParam) -> c_int,
    pub render_context_free: unsafe extern "C" fn(*mut RenderContext),
}

static MPV: OnceLock<Result<Mpv, String>> = OnceLock::new();

/// libmpv, loaded on first use.
pub fn library() -> Result<&'static Mpv, String> {
    MPV.get_or_init(load).as_ref().map_err(Clone::clone)
}

/// Where libmpv is looked for, in order: beside the program, as the install
/// puts it; in `mpv/` beside Cargo.toml, where get-mpv puts it for a
/// development build; then wherever the system keeps libraries.
fn places() -> Vec<PathBuf> {
    let beside_program = std::env::current_exe().ok().and_then(|program| Some(program.parent()?.to_owned()));
    let downloaded = Path::new(env!("CARGO_MANIFEST_DIR")).join("mpv");
    let mut places = Vec::new();
    for name in super::system::LIBRARIES {
        places.extend(beside_program.iter().map(|folder| folder.join(name)));
        places.push(downloaded.join(name));
    }
    places.extend(super::system::LIBRARIES.iter().map(PathBuf::from));
    places
}

fn load() -> Result<Mpv, String> {
    for place in places() {
        // A bare name has the system search for it; a path must exist.
        let bare = place.components().count() == 1;
        if !bare && !place.exists() {
            continue;
        }
        match unsafe { Library::new(&place) } {
            Ok(library) => {
                return functions(library).map_err(|error| format!("{} is not libmpv 2: {error}", place.display()));
            }
            Err(_) if bare => {}
            Err(error) => return Err(format!("{} did not load: {error}", place.display())),
        }
    }
    Err(format!("libmpv was not found: {}", super::system::GET_MPV))
}

fn functions(library: Library) -> Result<Mpv, libloading::Error> {
    unsafe {
        Ok(Mpv {
            create: *library.get(b"mpv_create\0")?,
            initialize: *library.get(b"mpv_initialize\0")?,
            terminate_destroy: *library.get(b"mpv_terminate_destroy\0")?,
            set_option_string: *library.get(b"mpv_set_option_string\0")?,
            command: *library.get(b"mpv_command\0")?,
            set_property_string: *library.get(b"mpv_set_property_string\0")?,
            get_property: *library.get(b"mpv_get_property\0")?,
            free: *library.get(b"mpv_free\0")?,
            wait_event: *library.get(b"mpv_wait_event\0")?,
            set_wakeup_callback: *library.get(b"mpv_set_wakeup_callback\0")?,
            error_string: *library.get(b"mpv_error_string\0")?,
            render_context_create: *library.get(b"mpv_render_context_create\0")?,
            render_context_set_update_callback: *library.get(b"mpv_render_context_set_update_callback\0")?,
            render_context_update: *library.get(b"mpv_render_context_update\0")?,
            render_context_render: *library.get(b"mpv_render_context_render\0")?,
            render_context_free: *library.get(b"mpv_render_context_free\0")?,
            _library: library,
        })
    }
}
