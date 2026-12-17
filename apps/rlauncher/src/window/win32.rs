//! Windows shows and hides the window itself; rLauncher only keeps it out of
//! the taskbar, rounds it and moves it under the mouse.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{Heights, Shape};
use crate::config::Rgb;
use crate::win;

pub use crate::win::{foreground_window, paste_into, release_unused_memory};

/// The window's handle, which other threads hold as a plain number.
pub fn handle(cc: &eframe::CreationContext<'_>) -> isize {
    match cc.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => 0,
    }
}

/// The window's look that lasts: a tool window with round corners.
pub fn style(handle: isize, border: Rgb) {
    win::keep_as_tool_window(win::hwnd(handle));
    restyle(handle, border);
}

/// Applies a changed theme.
pub fn restyle(handle: isize, border: Rgb) {
    win::round_corners(win::hwnd(handle), border);
}

/// Win32 places windows in pixels, while egui sizes them in points.
pub fn place(handle: isize, shape: Shape) {
    let pixels = |points: f32| (points * shape.pixels_per_point).round() as i32;
    let heights = Heights { bar: pixels(shape.bar), full: pixels(shape.full) };
    win::place_on_cursor_monitor(win::hwnd(handle), heights);
}

/// The windowing library resizes the window by itself on Windows.
pub fn resized(_handle: isize, _shape: Shape) {}

/// The windowing library hides the window by itself on Windows.
pub fn hidden(_handle: isize) {}

pub fn is_visible(handle: isize) -> bool {
    win::is_visible(win::hwnd(handle))
}
