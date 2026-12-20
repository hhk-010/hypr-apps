//! Locking, suspending, restarting and shutting down through systemd,
//! signing out by ending Hyprland, and emptying the Trash.

use std::path::Path;
use std::process::Command;
use std::{fs, io, thread};

use anyhow::{Context, Result, ensure};

use crate::hyprland::Hyprland;
use crate::{log, paths};

/// logind tells the session to lock, and whatever locks the screen for it
/// does so: hypridle's `lock_cmd`, or the shell's own lock screen.
pub fn lock() -> Result<()> {
    let status = Command::new("loginctl").arg("lock-session").status().context("loginctl could not be started")?;
    ensure!(status.success(), "logind refused: loginctl lock-session ended with {status}");
    Ok(())
}

/// systemd may hold on to the call until the PC wakes, so it is made on a
/// thread of its own, after which the window is closed; a failure goes to
/// the log.
pub fn suspend_in_background() {
    thread::spawn(|| {
        if let Err(problem) = systemctl("suspend") {
            log::warn(format!("Could not suspend: {problem:#}"));
        }
    });
}

/// Apps that hold an inhibitor lock still get to object, as they do when the
/// shell's power menu is used.
pub fn restart() -> Result<()> {
    systemctl("reboot")
}

pub fn shut_down() -> Result<()> {
    systemctl("poweroff")
}

fn systemctl(action: &str) -> Result<()> {
    let status = Command::new("systemctl").arg(action).status().context("systemctl could not be started")?;
    ensure!(status.success(), "systemd refused: systemctl {action} ended with {status}");
    Ok(())
}

/// Ends the Hyprland session, which ends every app in it.
pub fn sign_out() -> Result<()> {
    Hyprland::connect()?.dispatch("hl.dsp.exit()")
}

/// A full Trash takes a while to empty, so it is emptied on its own thread.
/// The window is closed by then, so a failure goes to the log.
pub fn empty_recycle_bin_in_background() {
    thread::spawn(|| {
        if let Err(problem) = empty_trash() {
            log::warn(format!("Could not empty the Trash: {problem:#}"));
        }
    });
}

/// GLib's `gio` empties every Trash, those on other drives included. Without
/// it the home Trash is emptied by hand, as the specification lays it out.
fn empty_trash() -> Result<()> {
    if Command::new("gio").args(["trash", "--empty"]).status().is_ok_and(|status| status.success()) {
        return Ok(());
    }
    let trash = paths::xdg_folder("XDG_DATA_HOME", ".local/share").join("Trash");
    for folder in ["files", "info", "expunged"] {
        empty_folder(&trash.join(folder))?;
    }
    Ok(())
}

fn empty_folder(folder: &Path) -> io::Result<()> {
    let entries = match fs::read_dir(folder) {
        Err(problem) if problem.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() { fs::remove_dir_all(entry.path())? } else { fs::remove_file(entry.path())? }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_emptied_but_kept() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("files/a folder/inside")).unwrap();
        fs::write(folder.path().join("files/a.txt"), "a").unwrap();
        empty_folder(&folder.path().join("files")).unwrap();
        assert_eq!(fs::read_dir(folder.path().join("files")).unwrap().count(), 0);
        empty_folder(&folder.path().join("missing")).unwrap();
    }
}
