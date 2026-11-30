//! Starts rLauncher at sign-in by keeping one value in the current user's Run
//! key in step with the config.

use std::env;
use std::ffi::c_void;

use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
use windows::core::{HSTRING, PCWSTR, w};

use crate::log;

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE_NAME: PCWSTR = w!("rLauncher");
/// Starts rLauncher without opening its window.
pub const BACKGROUND_FLAG: &str = "--background";

/// Adds or removes the sign-in entry so it matches `start_at_login`.
pub fn sync(start_at_login: bool) {
    let outcome = match (start_at_login, env::current_exe()) {
        (true, Ok(program)) => register(&command_line(&program.to_string_lossy())),
        (true, Err(problem)) => Err(problem.to_string()),
        (false, _) => unregister(),
    };
    if let Err(problem) = outcome {
        log::warn(format!("start at login not updated: {problem}"));
    }
}

/// Quoted, so a path with spaces is still one program. At sign-in rLauncher
/// starts in the background rather than opening its window.
fn command_line(program: &str) -> String {
    format!("\"{program}\" {BACKGROUND_FLAG}")
}

fn register(command: &str) -> Result<(), String> {
    let wide = HSTRING::from(command);
    let bytes = ((wide.len() + 1) * size_of::<u16>()) as u32;
    let data = Some(wide.as_ptr() as *const c_void);
    let status = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME, REG_SZ.0, data, bytes) };
    status.ok().map_err(|problem| problem.to_string())
}

/// Removing an entry that is not there is not a problem.
fn unregister() -> Result<(), String> {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_quotes_the_program_and_starts_in_the_background() {
        let command = command_line(r"C:\Program Files\rLauncher\rLauncher.exe");
        assert_eq!(command, r#""C:\Program Files\rLauncher\rLauncher.exe" --background"#);
    }
}
