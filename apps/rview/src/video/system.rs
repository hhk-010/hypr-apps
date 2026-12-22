//! Where libmpv and OpenGL come from. libmpv comes from the system's packages, built
//! against the system's FFmpeg and graphics drivers, so rView does not ship
//! one. The window draws through EGL, as every Wayland program does, so
//! OpenGL's functions are found through EGL too.

use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;

use libloading::Library;
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

/// libmpv's names, the versioned one first: the bare `.so` comes only with
/// the development package.
pub const LIBRARIES: &[&str] = &["libmpv.so.2", "libmpv.so"];

pub const GET_MPV: &str = "install mpv from the system's packages (pacman -S mpv, or apt install libmpv2)";

type GetProcAddress = unsafe extern "C" fn(*const c_char) -> *mut c_void;

static EGL: OnceLock<Option<(Library, GetProcAddress)>> = OnceLock::new();

/// The address of the OpenGL function `name`, or null.
pub fn gl_function(name: &CStr) -> *mut c_void {
    let egl = EGL.get_or_init(|| unsafe {
        let library = Library::new("libEGL.so.1").ok()?;
        let get: GetProcAddress = *library.get(b"eglGetProcAddress\0").ok()?;
        Some((library, get))
    });
    match egl {
        Some((_, get)) => unsafe { get(name.as_ptr()) },
        None => std::ptr::null_mut(),
    }
}

/// The window's Wayland connection, which mpv needs to decode on the
/// graphics card; null when the window is not on Wayland.
pub fn wayland_display(window: &impl HasDisplayHandle) -> *mut c_void {
    match window.display_handle().map(|handle| handle.as_raw()) {
        Ok(RawDisplayHandle::Wayland(wayland)) => wayland.display.as_ptr(),
        _ => std::ptr::null_mut(),
    }
}
