//! libmpv and OpenGL on Windows. get-mpv.ps1 downloads libmpv, which carries
//! its own FFmpeg, and the install copies it beside the program. The window
//! draws through WGL, whose lookup finds only the functions newer than OpenGL
//! 1.1; the older ones come straight from opengl32.dll.

use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;

use libloading::Library;
use raw_window_handle::HasDisplayHandle;

pub const LIBRARIES: &[&str] = &["libmpv-2.dll"];

pub const GET_MPV: &str = "run get-mpv.ps1 or the install script";

type GetProcAddress = unsafe extern "system" fn(*const c_char) -> *mut c_void;

static OPENGL: OnceLock<Option<(Library, GetProcAddress)>> = OnceLock::new();

/// The address of the OpenGL function `name`, or null.
pub fn gl_function(name: &CStr) -> *mut c_void {
    let opengl = OPENGL.get_or_init(|| unsafe {
        let library = Library::new("opengl32.dll").ok()?;
        let get: GetProcAddress = *library.get(b"wglGetProcAddress\0").ok()?;
        Some((library, get))
    });
    let Some((library, get)) = opengl else { return std::ptr::null_mut() };
    let address = unsafe { get(name.as_ptr()) };
    // WGL answers 0 to 3 or -1, not only 0, for a function it does not have.
    if !matches!(address as isize, -1..=3) {
        return address;
    }
    unsafe {
        library.get::<*mut c_void>(name.to_bytes_with_nul()).map(|symbol| *symbol).unwrap_or(std::ptr::null_mut())
    }
}

/// Only Wayland has a display for mpv; on Windows it finds its own way to the graphics card.
pub fn wayland_display(_: &impl HasDisplayHandle) -> *mut c_void {
    std::ptr::null_mut()
}
