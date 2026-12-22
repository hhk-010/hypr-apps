//! Hands things to the system to open: desktop entries, `xdg-open` and the
//! file manager. Programs are started by Hyprland rather than by
//! rLauncher, so they get the session's environment and live on when
//! rLauncher quits, as a program started from the shell's own launcher would.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

use anyhow::{Context, Result, bail, ensure};

use crate::apps::linux::{DesktopEntry, find_program, shell_quote};
use crate::item::{Item, ItemKind};
use crate::paths::file_uri;
use hyprland::{Hyprland, lua_string};

/// Shell words that run without a program file of their own.
const SHELL_BUILTINS: [&str; 8] = ["cd", "exec", "export", "command", "eval", "test", "[", "."];
/// The file manager may take a moment to start when it is not running.
const REVEAL_TIMEOUT_MILLISECONDS: &str = "--reply-timeout=5000";

/// Opens an app by its desktop entry, a file, folder or web address with the
/// program chosen for its type, and another program's command by its
/// command line.
pub fn open(item: &Item) -> Result<()> {
    match item.kind {
        ItemKind::App => open_app(Path::new(&item.target)),
        ItemKind::File | ItemKind::Folder => open_path(Path::new(&item.target)),
        ItemKind::Web => launch(&format!("xdg-open {}", shell_quote(&item.target))),
        ItemKind::External => run(&item.target),
        ItemKind::Command(_)
        | ItemKind::Calculation
        | ItemKind::Status
        | ItemKind::Keyword
        | ItemKind::Hand
        | ItemKind::Login
        | ItemKind::Task
        | ItemKind::NewTask => Ok(()),
    }
}

/// The entry is read again now, since the app may have been updated or
/// removed since the list was made.
fn open_app(file: &Path) -> Result<()> {
    let entry = DesktopEntry::read(file).with_context(|| format!("{} is gone", file.display()))?;
    launch(&entry.command_line(file)?)
}

pub fn open_path(path: &Path) -> Result<()> {
    ensure!(path.exists(), "{} does not exist", path.display());
    launch(&format!("xdg-open {}", shell_quote(&path.to_string_lossy())))
}

/// Another program's command is a line for `sh`. Hyprland would only log a
/// program that is missing, so that is checked here, where it can be shown.
fn run(command_line: &str) -> Result<()> {
    let Some(program) = command_line.split_whitespace().next() else {
        bail!("There is no program to run in {command_line}");
    };
    let plain = !program.contains(['=', '$', ';', '|', '&', '(', ')', '{', '}', '<', '>', '`', '"', '\'', '\\']);
    if plain && !SHELL_BUILTINS.contains(&program) && find_program(program).is_none() {
        bail!("There is no program {program} to run");
    }
    launch(command_line)
}

/// Starts a command line for `sh` and leaves it running: through Hyprland
/// when it is there, else as a process of its own.
fn launch(command_line: &str) -> Result<()> {
    if let Ok(hyprland) = Hyprland::connect()
        && hyprland.dispatch(&format!("hl.dsp.exec_cmd({})", lua_string(command_line))).is_ok()
    {
        return Ok(());
    }
    spawn_detached(command_line)
}

/// In a process group of its own, so a signal meant for rLauncher does not
/// reach it. A thread waits for it, so it leaves nothing behind when it ends.
fn spawn_detached(command_line: &str) -> Result<()> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(command_line)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .context("sh could not be started")?;
    thread::spawn(move || child.wait());
    Ok(())
}

/// A command line for `sh`, to read what it prints.
pub fn shell_command(command_line: &str) -> Command {
    let mut command = Command::new("sh");
    command.arg("-c").arg(command_line).stdin(Stdio::null());
    command
}

/// `word` as one word of a command line for `sh`.
pub fn quoted(word: &str) -> String {
    shell_quote(word)
}

/// Opens the containing folder with the file or folder selected, through the
/// file manager interface that Nautilus, Dolphin, Thunar and Nemo share. A
/// file manager without it gets the folder alone. A file manager that is
/// not running yet can take seconds to answer, so it is asked on a thread of
/// its own and the window does not wait.
pub fn reveal(path: &str) -> Result<()> {
    let path = Path::new(path).to_path_buf();
    ensure!(path.exists(), "{} does not exist", path.display());
    thread::spawn(move || {
        if let Err(problem) = show_in_file_manager(&path) {
            crate::log::warn(format!("could not show {} in its folder: {problem:#}", path.display()));
        }
    });
    Ok(())
}

fn show_in_file_manager(path: &Path) -> Result<()> {
    let items = format!("array:string:{}", file_uri(path));
    let method = "org.freedesktop.FileManager1.ShowItems";
    let destination = "--dest=org.freedesktop.FileManager1";
    let arguments = ["--session", "--print-reply", REVEAL_TIMEOUT_MILLISECONDS, destination, "--type=method_call"];
    let shown = Command::new("dbus-send")
        .args(arguments)
        .args(["/org/freedesktop/FileManager1", method, &items, "string:"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if shown {
        return Ok(());
    }
    open_path(path.parent().unwrap_or(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_something_that_does_not_exist_is_an_error() {
        let missing = Item::path(Path::new("/no/such/rlauncher-file.xyz"), false);
        assert!(open(&missing).is_err());
        assert!(open(&Item::app("Gone", "/no/such/rlauncher.desktop")).is_err());
    }

    #[test]
    fn showing_something_that_does_not_exist_in_its_folder_is_an_error() {
        assert!(reveal("/no/such/rlauncher-file.xyz").is_err());
    }

    #[test]
    fn commands_are_not_handed_to_the_shell() {
        assert!(open(&Item::command(crate::item::Command::Quit)).is_ok());
    }

    #[test]
    fn a_command_line_whose_program_is_missing_is_an_error() {
        let missing = Item::external("Nothing", "", Vec::new(), "rlauncher-no-such-program t p");
        assert!(open(&missing).is_err());
        assert!(open(&Item::external("Blank", "", Vec::new(), "  ")).is_err());
    }

    #[test]
    fn another_programs_command_runs_through_the_shell() {
        let folder = tempfile::tempdir().unwrap();
        let written = folder.path().join("ran it.txt");
        let command_line = format!("echo ran > {}", shell_quote(&written.to_string_lossy()));
        spawn_detached(&command_line).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !written.exists() && std::time::Instant::now() < deadline {
            thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(written.exists(), "the command line did not run");
    }
}
