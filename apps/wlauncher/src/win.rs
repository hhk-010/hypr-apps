//! Win32 calls shared by the hotkey listener, the clipboard watcher and the
//! launcher window. Window handles cross threads as plain `isize` values.

use std::ffi::c_void;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::LRESULT;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL,
    VK_V,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, FindWindowExW, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_MESSAGE, IsWindowVisible, PostMessageW,
    STYLESTRUCT, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_STYLECHANGING, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::{HSTRING, Result, w};

use crate::config::Rgb;

/// Any number; it only tells our subclass apart from others on the window.
const TOOL_WINDOW_SUBCLASS_ID: usize = 1;

/// How far down the screen the window's top edge sits, as a share of the
/// space left over, so the window reads as slightly above centre.
const TOP_SHARE: f32 = 0.3;
/// Long enough for the previous window to take focus before the keystroke.
const PASTE_DELAY: Duration = Duration::from_millis(90);

pub fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

pub fn raw(window: HWND) -> isize {
    window.0 as isize
}

/// An invisible window that exists only to receive posted messages.
pub fn create_message_window(title: &str) -> Result<HWND> {
    let (no_style, no_ex_style) = (WINDOW_STYLE(0), WINDOW_EX_STYLE(0));
    let title = HSTRING::from(title);
    let parent = Some(HWND_MESSAGE);
    unsafe { CreateWindowExW(no_ex_style, w!("STATIC"), &title, no_style, 0, 0, 0, 0, parent, None, None, None) }
}

pub fn find_message_window(title: &str) -> Option<HWND> {
    let title = HSTRING::from(title);
    let found = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, w!("STATIC"), &title) };
    found.ok().filter(|window| !window.is_invalid())
}

pub fn post(window: HWND, message: u32, value: usize) -> Result<()> {
    unsafe { PostMessageW(Some(window), message, WPARAM(value), LPARAM(0)) }
}

/// Lets the process that owns `window` take the foreground on our behalf.
pub fn allow_foreground_for(window: HWND) {
    let mut process_id = 0u32;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut process_id));
        let _ = AllowSetForegroundWindow(process_id);
    }
}

/// Hands every page wLauncher is not using right now back to Windows. Nothing
/// is lost: a page is read back in the moment it is touched again.
pub fn release_unused_memory() {
    let everything = usize::MAX;
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), everything, everything);
    }
}

pub fn is_visible(window: HWND) -> bool {
    unsafe { IsWindowVisible(window) }.as_bool()
}

pub fn foreground_window() -> isize {
    raw(unsafe { GetForegroundWindow() })
}

/// Marks the window as a tool window for good: no taskbar button, no Alt+Tab
/// entry, and tiling window managers such as GlazeWM leave it alone. The
/// windowing library rewrites the window's styles whenever it shows or hides
/// it, so the mark is put back each time a style change is about to land.
/// Must be called on the thread that owns the window.
pub fn keep_as_tool_window(window: HWND) {
    unsafe {
        let _ = SetWindowSubclass(window, Some(keep_tool_style), TOOL_WINDOW_SUBCLASS_ID, 0);
        let current = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(window, GWL_EXSTYLE, tool_window_style(current) as isize);
    }
}

unsafe extern "system" fn keep_tool_style(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let changes_ex_style = message == WM_STYLECHANGING && wparam.0 as i32 == GWL_EXSTYLE.0;
    if changes_ex_style && lparam.0 != 0 {
        let styles = lparam.0 as *mut STYLESTRUCT;
        unsafe { (*styles).styleNew = tool_window_style((*styles).styleNew) };
    }
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

/// `WS_EX_APPWINDOW` would force a taskbar button, undoing the tool style.
fn tool_window_style(ex_style: u32) -> u32 {
    (ex_style | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0
}

/// Rounds the corners and tints the border; both need Windows 11 and are
/// simply skipped on older systems.
pub fn round_corners(window: HWND, border: Rgb) {
    let colour = COLORREF(u32::from(border.0) | u32::from(border.1) << 8 | u32::from(border.2) << 16);
    unsafe {
        let _ = set_dwm_attribute(window, DWMWA_WINDOW_CORNER_PREFERENCE.0, &DWMWCP_ROUND.0);
        let _ = set_dwm_attribute(window, DWMWA_BORDER_COLOR.0, &colour.0);
    }
}

unsafe fn set_dwm_attribute<T>(window: HWND, attribute: i32, value: &T) -> Result<()> {
    use windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE;
    let (pointer, size) = (value as *const T as *const c_void, size_of::<T>() as u32);
    unsafe { DwmSetWindowAttribute(window, DWMWINDOWATTRIBUTE(attribute), pointer, size) }
}

/// Moves the window onto the monitor under the mouse, a little above centre.
/// It is placed as if it were `full_height` pixels tall, the tallest it
/// gets, so its top edge stays where it is while the window grows and shrinks.
pub fn place_on_cursor_monitor(window: HWND, full_height: i32) {
    let (Some(area), Some((width, _))) = (cursor_monitor_work_area(), window_size(window)) else {
        return;
    };
    let (x, y) = placement(area, (width, full_height));
    let keep = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    unsafe {
        let _ = SetWindowPos(window, None, x, y, 0, 0, keep);
    }
}

/// Top-left corner for a window of `size` inside `area`, kept on screen.
fn placement(area: RECT, size: (i32, i32)) -> (i32, i32) {
    let spare_width = (area.right - area.left - size.0).max(0);
    let spare_height = (area.bottom - area.top - size.1).max(0);
    let x = area.left + spare_width / 2;
    let y = area.top + (spare_height as f32 * TOP_SHARE) as i32;
    (x, y)
}

fn cursor_monitor_work_area() -> Option<RECT> {
    let mut cursor = POINT::default();
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        GetCursorPos(&mut cursor).ok()?;
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).as_bool().then_some(info.rcWork)
    }
}

fn window_size(window: HWND) -> Option<(i32, i32)> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect).ok()? };
    Some((rect.right - rect.left, rect.bottom - rect.top))
}

/// Gives focus back to `previous` and presses Ctrl+V there. Runs on its own
/// thread so the launcher can finish hiding first.
pub fn paste_into(previous: isize) {
    thread::spawn(move || {
        if previous != 0 {
            unsafe {
                let _ = SetForegroundWindow(hwnd(previous));
            }
        }
        thread::sleep(PASTE_DELAY);
        press_ctrl_v();
    });
}

fn press_ctrl_v() {
    let keys =
        [key_event(VK_CONTROL, false), key_event(VK_V, false), key_event(VK_V, true), key_event(VK_CONTROL, true)];
    unsafe {
        SendInput(&keys, size_of::<INPUT>() as i32);
    }
}

fn key_event(key: VIRTUAL_KEY, released: bool) -> INPUT {
    let flags = if released { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    let keyboard = KEYBDINPUT { wVk: key, dwFlags: flags, ..Default::default() };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: keyboard } }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn window_is_centred_horizontally_and_above_the_middle() {
        assert_eq!(placement(area(0, 0, 1920, 1080), (760, 480)), (580, 180));
    }

    #[test]
    fn placement_follows_a_monitor_that_does_not_start_at_zero() {
        assert_eq!(placement(area(-1920, 100, 0, 1180), (760, 480)), (-1340, 280));
    }

    #[test]
    fn a_window_larger_than_the_screen_starts_at_its_corner() {
        assert_eq!(placement(area(0, 0, 640, 400), (760, 480)), (0, 0));
    }

    #[test]
    fn tool_style_is_added_and_the_taskbar_style_removed() {
        let (tool, app, other) = (WS_EX_TOOLWINDOW.0, WS_EX_APPWINDOW.0, 0x10);
        assert_eq!(tool_window_style(app | other), tool | other);
        assert_eq!(tool_window_style(tool | other), tool | other);
        assert_eq!(tool_window_style(0), tool);
    }

    #[test]
    fn handles_round_trip_through_isize() {
        assert_eq!(raw(hwnd(0x1234)), 0x1234);
    }
}
