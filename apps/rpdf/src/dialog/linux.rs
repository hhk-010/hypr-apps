//! The dialogs on Linux, made for Hyprland, which draws none of its own.
//!
//! The file dialog is asked of the desktop portal, the way sandboxed and
//! Wayland programs ask for files, so it is whichever picker the portal is set
//! up with: GTK's from xdg-desktop-portal-gtk, or a terminal one such as yazi
//! through xdg-desktop-portal-termfilechooser. Without a portal rfd falls back
//! to zenity. A problem is shown as a notification, which the shell (Noctalia)
//! draws, since a message box would be one more window for the tiler to place.

use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Asks for a PDF. Blocks until the dialog closes, so call it off the window's thread.
/// Gives `None` when the dialog was cancelled or neither a portal nor zenity is there.
pub fn pick_pdf() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Open a PDF")
        .add_filter("PDF documents", &["pdf", "PDF"])
        .add_filter("All files", &["*"])
        .pick_file()
}

/// Writes `text` to the terminal, if there is one, and shows it as a
/// notification for when rPDF was started from the launcher.
pub fn show_error(text: &str) {
    eprintln!("{text}");
    let notified = Command::new("notify-send")
        .args(["--app-name=rPDF", "--urgency=critical", "rPDF", text])
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !notified {
        let _ = Command::new("zenity").args(["--error", "--no-markup", "--title=rPDF", "--text", text]).status();
    }
}
