//! The dialogs on Linux. Linux has no dialogs of its own, so these ask zenity
//! (GNOME's) or kdialog (KDE's), whichever is installed, the way shell scripts
//! do. That keeps GTK and Qt out of rPDF itself.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Asks for a PDF. Blocks until the dialog closes, so call it off the window's thread.
/// Gives `None` when the dialog was cancelled or neither program is installed.
pub fn pick_pdf() -> Option<PathBuf> {
    let zenity = || {
        let mut command = Command::new("zenity");
        command.args(["--file-selection", "--title=Open a PDF"]);
        command.args(["--file-filter=PDF documents | *.pdf *.PDF", "--file-filter=All files | *"]);
        command
    };
    let kdialog = || {
        let mut command = Command::new("kdialog");
        command.args(["--title", "Open a PDF", "--getopenfilename", ".", "PDF documents (*.pdf *.PDF)"]);
        command
    };
    [zenity(), kdialog()].into_iter().find_map(chosen_path).flatten()
}

/// What the dialog printed: `None` when the program is missing, so the next
/// one is tried, and `Some(None)` when it ran but nothing was chosen.
fn chosen_path(mut command: Command) -> Option<Option<PathBuf>> {
    let output = command.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    if !output.status.success() {
        return Some(None);
    }
    let mut path = output.stdout;
    while path.last() == Some(&b'\n') {
        path.pop();
    }
    Some((!path.is_empty()).then(|| PathBuf::from(OsString::from_vec(path))))
}

/// Writes `text` to the terminal, if there is one, and shows it in a message
/// box for when rPDF was started from the desktop.
pub fn show_error(text: &str) {
    eprintln!("{text}");
    let zenity = Command::new("zenity").args(["--error", "--no-markup", "--title=rPDF", "--text", text]).status();
    if zenity.is_err() {
        let _ = Command::new("kdialog").args(["--title", "rPDF", "--error", text]).status();
    }
}
