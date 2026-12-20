//! Locking, sleeping, restarting, shutting down and signing out of Windows,
//! and emptying the Recycle Bin.

use std::os::windows::process::CommandExt;
use std::process::Command;
use std::thread;

use anyhow::{Context, Result, ensure};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::{SHERB_NOCONFIRMATION, SHEmptyRecycleBinW, SHQUERYRBINFO, SHQueryRecycleBinW};
use windows::core::PCWSTR;

use crate::log;

pub fn lock() -> Result<()> {
    unsafe { LockWorkStation() }.context("Windows would not lock")
}

/// Sleep, not hibernation, and apps may still object. The call returns only
/// once the PC wakes up, so it is made on a thread of its own, after which
/// the window is closed; a failure goes to the log.
pub fn suspend_in_background() {
    thread::spawn(|| {
        if !unsafe { SetSuspendState(false, false, false) } {
            log::warn("Windows would not go to sleep");
        }
    });
}

pub fn restart() -> Result<()> {
    shutdown_exe(&["/r", "/t", "0"])
}

pub fn shut_down() -> Result<()> {
    shutdown_exe(&["/s", "/t", "0"])
}

pub fn sign_out() -> Result<()> {
    shutdown_exe(&["/l"])
}

/// Without `/f`, apps with unsaved work still get to ask, as they do when
/// the Start menu shuts down. The tool only starts the shutdown and returns.
fn shutdown_exe(arguments: &[&str]) -> Result<()> {
    let status = Command::new("shutdown.exe").args(arguments).creation_flags(CREATE_NO_WINDOW.0).status()?;
    ensure!(status.success(), "Windows refused: shutdown {} ended with {status}", arguments.join(" "));
    Ok(())
}

/// A full bin takes a while to empty, so it is emptied on its own thread. The
/// window is closed by then, so a failure goes to the log.
pub fn empty_recycle_bin_in_background() {
    thread::spawn(|| {
        if let Err(problem) = empty_recycle_bin() {
            log::warn(format!("Could not empty the Recycle Bin: {problem}"));
        }
    });
}

/// Every drive's bin, without Explorer's own question, since the launcher
/// has asked already. Windows reports emptying an empty bin as a failure, so
/// an empty one is left alone.
fn empty_recycle_bin() -> Result<()> {
    if recycle_bin_item_count()? == 0 {
        return Ok(());
    }
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION)? };
    Ok(())
}

fn recycle_bin_item_count() -> Result<i64> {
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info)? };
    Ok(info.i64NumItems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recycle_bin_can_be_counted() {
        assert!(recycle_bin_item_count().unwrap() >= 0);
    }
}
