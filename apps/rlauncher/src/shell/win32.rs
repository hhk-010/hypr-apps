//! Hands things to Windows to open.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

use crate::item::{Item, ItemKind};

/// `ShellExecuteW` reports success with any value above this.
const SHELL_EXECUTE_FAILURE_MAX: usize = 32;

/// Opens an app, file or folder the way a double-click in Explorer would,
/// a web address in the default browser, and another program's command by
/// its command line.
pub fn open(item: &Item) -> Result<()> {
    match item.kind {
        ItemKind::App => execute(&apps_folder_name(&item.target), ""),
        ItemKind::File | ItemKind::Folder => execute(&item.target, &item.subtitle),
        ItemKind::Web => execute(&item.target, ""),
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

/// Starts a command line and leaves it running. The arguments reach the
/// program exactly as written, since only it knows how to read them.
fn run(command_line: &str) -> Result<()> {
    let (program, arguments) = split_command_line(command_line);
    ensure!(!program.is_empty(), "There is no program to run in {command_line}");
    let mut command = Command::new(program);
    if !arguments.is_empty() {
        command.raw_arg(arguments);
    }
    command.spawn().with_context(|| format!("Windows could not run {program}"))?;
    Ok(())
}

/// The program and the rest, split as Windows does: the program is the
/// quoted part when the line starts with a quote, else the first word.
fn split_command_line(command_line: &str) -> (&str, &str) {
    let line = command_line.trim();
    let (program, rest) = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => line.split_once(char::is_whitespace).unwrap_or((line, "")),
    };
    (program, rest.trim_start())
}

/// How the shell addresses an app by its AppsFolder id.
pub fn apps_folder_name(id: &str) -> String {
    format!(r"shell:AppsFolder\{id}")
}

pub fn open_path(path: &Path) -> Result<()> {
    execute(&path.to_string_lossy(), "")
}

/// A null verb means the default action, which also works for file types
/// that have no "open" verb of their own.
fn execute(target: &str, working_folder: &str) -> Result<()> {
    let (target_wide, folder_wide) = (HSTRING::from(target), HSTRING::from(working_folder));
    let folder = if working_folder.is_empty() { PCWSTR::null() } else { PCWSTR(folder_wide.as_ptr()) };
    let outcome = unsafe { ShellExecuteW(None, PCWSTR::null(), &target_wide, PCWSTR::null(), folder, SW_SHOWNORMAL) };
    ensure!(outcome.0 as usize > SHELL_EXECUTE_FAILURE_MAX, "Windows could not open {target}");
    Ok(())
}

/// A command line for `cmd`, to read what it prints, without a console
/// window flashing up.
pub fn shell_command(command_line: &str) -> Command {
    let mut command = Command::new("cmd");
    command.arg("/C").raw_arg(command_line).stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0);
    command
}

/// `word` as one argument of a command line. Windows hands the line to the
/// program as it is, and nearly every program reads a quoted part as one
/// argument; a quote inside cannot be escaped in a way all of them read.
pub fn quoted(word: &str) -> String {
    format!("\"{}\"", word.replace('"', ""))
}

/// Opens the containing folder with the file or folder selected.
pub fn reveal(path: &str) -> Result<()> {
    Command::new("explorer.exe").raw_arg(select_argument(path)).spawn()?;
    Ok(())
}

/// Explorer wants the path quoted inside the switch, not the whole argument.
fn select_argument(path: &str) -> String {
    format!("/select,\"{path}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_ids_become_shell_names() {
        assert_eq!(
            apps_folder_name("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
            r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
        );
    }

    #[test]
    fn reveal_quotes_only_the_path() {
        assert_eq!(select_argument(r"D:\My Docs\a b.pdf"), r#"/select,"D:\My Docs\a b.pdf""#);
    }

    #[test]
    fn opening_something_that_does_not_exist_is_an_error() {
        let missing = Item::path(Path::new(r"C:\no\such\rlauncher-file.xyz"), false);
        assert!(open(&missing).is_err());
    }

    #[test]
    fn commands_are_not_handed_to_the_shell() {
        assert!(open(&Item::command(crate::item::Command::Quit)).is_ok());
    }

    #[test]
    fn a_command_line_splits_into_its_program_and_the_rest() {
        let quoted = r#""C:\Program Files\AHK\AutoHotkey64.exe" "D:\a b\run.ahk" t p"#;
        assert_eq!(split_command_line(quoted), (r"C:\Program Files\AHK\AutoHotkey64.exe", r#""D:\a b\run.ahk" t p"#));
        assert_eq!(split_command_line("  notepad.exe   a.txt "), ("notepad.exe", "a.txt"));
        assert_eq!(split_command_line("calc.exe"), ("calc.exe", ""));
        assert_eq!(split_command_line(r#""C:\x.exe""#), (r"C:\x.exe", ""));
        assert_eq!(split_command_line("   "), ("", ""));
    }

    #[test]
    fn another_programs_command_runs_with_its_arguments_untouched() {
        let folder = tempfile::tempdir().unwrap();
        let written = folder.path().join("ran it.txt");
        let cmd = std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".to_owned());
        let command_line = format!(r#""{cmd}" /d /c echo ran> "{}""#, written.display());
        open(&Item::external("Write a file", "", Vec::new(), &command_line)).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !written.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(written.exists(), "the command line did not run");
    }

    #[test]
    fn a_command_line_whose_program_is_missing_is_an_error() {
        let missing = Item::external("Nothing", "", Vec::new(), r#""C:\no\such\rlauncher-program.exe" t p"#);
        assert!(open(&missing).is_err());
        assert!(open(&Item::external("Blank", "", Vec::new(), "  ")).is_err());
    }
}
