//! The two dialogs rPDF uses: picking a file to open, and saying why it
//! stopped, since it may have no console to say it in. Each system draws its
//! own, so the file dialog looks like every other one on the desktop.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win32;

#[cfg(target_os = "linux")]
pub use linux::{pick_pdf, show_error};
#[cfg(windows)]
pub use win32::{pick_pdf, show_error};

/// Without a console a panic would close the window without a word.
pub fn report_panics() {
    std::panic::set_hook(Box::new(|panic| show_error(&format!("rPDF stopped: {panic}"))));
}
