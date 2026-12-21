//! The dialogs on Linux, made for Hyprland, which draws none of its own.
//!
//! The file dialog is asked of the desktop portal, the way sandboxed and
//! Wayland programs ask for files, so it is whichever picker the portal is set
//! up with: GTK's from xdg-desktop-portal-gtk, or a terminal one such as yazi
//! through xdg-desktop-portal-termfilechooser. Without a portal rfd falls back
//! to zenity. A problem is shown as a notification, which the shell (Noctalia)
//! draws, since a message box would be one more window for the tiler to place.

#[cfg(feature = "file-dialog")]
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[cfg(feature = "file-dialog")]
use super::Filter;

/// Asks for a file. Blocks until the dialog closes, so call it off the window's thread.
/// Gives `None` when the dialog was cancelled or neither a portal nor zenity is there.
#[cfg(feature = "file-dialog")]
pub fn pick_file(filter: &Filter) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(filter.title)
        .add_filter(filter.name, &filter.both_cases())
        .add_filter("All files", &["*"])
        .pick_file()
}

/// Writes `text` to the terminal, if there is one, and shows it as a
/// notification for when the viewer was started from the launcher.
pub fn show_error(app: &str, text: &str) {
    eprintln!("{text}");
    let notified = Command::new("notify-send")
        .args([&format!("--app-name={app}"), "--urgency=critical", app, text])
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !notified {
        let _ =
            Command::new("zenity").args(["--error", "--no-markup", &format!("--title={app}"), "--text", text]).status();
    }
}
