//! A launcher hands its environment to everything it opens. Started from a
//! terminal or a script, wLauncher would pass on that shell's private variables
//! and its out-of-date PATH, so it swaps what it inherited for the environment
//! a new sign-in gets, which is what Explorer gives the programs it starts.

use std::env;
use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::{ptr, slice};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_QUERY};
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::{log, paths};

type Variables = Vec<(OsString, OsString)>;

const EQUALS: u16 = b'=' as u16;

/// Call this before any thread is started: the environment is shared by the
/// whole process. On failure the inherited environment stays.
pub fn start_fresh() {
    match sign_in_variables() {
        Ok(fresh) => replace_inherited_with(&fresh),
        Err(problem) => log::warn(format!("environment left as inherited: {problem}")),
    }
}

fn replace_inherited_with(fresh: &Variables) {
    let inherited: Vec<OsString> = env::vars_os().map(|(name, _)| name).collect();
    // SAFETY: `start_fresh` runs while the main thread is the only one.
    unsafe {
        inherited.iter().filter(|name| is_replaceable(name)).for_each(|name| env::remove_var(name));
        fresh.iter().filter(|(name, _)| is_replaceable(name)).for_each(|(name, value)| env::set_var(name, value));
    }
}

/// Two kinds stay as inherited: names starting with `=`, where Windows keeps
/// each drive's current folder, and the home override that sets a test copy
/// apart from the real one.
fn is_replaceable(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    !name.starts_with('=') && !name.eq_ignore_ascii_case(paths::HOME_OVERRIDE)
}

/// The variables Windows would give this user at sign-in, read from the
/// registry rather than from whoever started this process.
fn sign_in_variables() -> Result<Variables, String> {
    let token = process_token()?;
    let mut block: *mut c_void = ptr::null_mut();
    let created = unsafe { CreateEnvironmentBlock(&mut block, Some(token), false) };
    unsafe {
        let _ = CloseHandle(token);
    }
    created.map_err(|problem| problem.to_string())?;
    let variables = unsafe { parse_block(slice::from_raw_parts(block.cast(), block_length(block.cast()))) };
    unsafe {
        let _ = DestroyEnvironmentBlock(block);
    }
    Ok(variables)
}

fn process_token() -> Result<HANDLE, String> {
    let mut token = HANDLE::default();
    let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut token) };
    opened.map(|()| token).map_err(|problem| problem.to_string())
}

/// How many units come before the empty string that closes the block.
///
/// # Safety
/// `block` must point at an environment block: `NAME=value` strings, each
/// ending in a zero, followed by one more zero.
unsafe fn block_length(block: *const u16) -> usize {
    let mut length = 0;
    unsafe {
        if *block == 0 {
            return 0;
        }
        while *block.add(length) != 0 || *block.add(length + 1) != 0 {
            length += 1;
        }
    }
    length
}

fn parse_block(units: &[u16]) -> Variables {
    units.split(|&unit| unit == 0).filter_map(split_entry).collect()
}

/// Splits `NAME=value`. The search skips the first unit because a leading `=`
/// is part of the name.
fn split_entry(entry: &[u16]) -> Option<(OsString, OsString)> {
    let separator = 1 + entry.iter().skip(1).position(|&unit| unit == EQUALS)?;
    Some((OsString::from_wide(&entry[..separator]), OsString::from_wide(&entry[separator + 1..])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn value_of<'a>(variables: &'a Variables, wanted: &str) -> Option<&'a OsString> {
        variables.iter().find(|(name, _)| name.to_string_lossy().eq_ignore_ascii_case(wanted)).map(|(_, value)| value)
    }

    #[test]
    fn block_is_split_into_names_and_values() {
        let variables = parse_block(&wide("A=1\0Path=C:\\x;D:\\y\0EMPTY=\0URL=a=b"));
        assert_eq!(variables.len(), 4);
        assert_eq!(value_of(&variables, "A").unwrap(), "1");
        assert_eq!(value_of(&variables, "path").unwrap(), r"C:\x;D:\y");
        assert_eq!(value_of(&variables, "EMPTY").unwrap(), "");
        assert_eq!(value_of(&variables, "URL").unwrap(), "a=b");
    }

    #[test]
    fn leading_equals_sign_is_part_of_the_name() {
        let variables = parse_block(&wide("=C:=C:\\work"));
        assert_eq!(variables, [(OsString::from("=C:"), OsString::from(r"C:\work"))]);
    }

    #[test]
    fn entries_without_a_value_are_dropped() {
        assert!(parse_block(&wide("")).is_empty());
        assert!(parse_block(&wide("NOVALUE\0\0=")).is_empty());
    }

    #[test]
    fn block_length_stops_at_the_closing_empty_string() {
        let block = wide("A=1\0B=2\0\0ignored");
        assert_eq!(unsafe { block_length(block.as_ptr()) }, 7);
        assert_eq!(unsafe { block_length(wide("\0\0").as_ptr()) }, 0);
    }

    #[test]
    fn drive_folders_and_the_home_override_are_kept() {
        assert!(is_replaceable(OsStr::new("PATH")));
        assert!(is_replaceable(OsStr::new("CLAUDE_CODE_CHILD_SESSION")));
        assert!(!is_replaceable(OsStr::new("=C:")));
        assert!(!is_replaceable(OsStr::new("wlauncher_home")));
    }

    #[test]
    fn sign_in_variables_come_from_windows_not_from_this_process() {
        // SAFETY: Windows locks its environment itself, and no other test reads this name.
        unsafe { env::set_var("WLAUNCHER_ONLY_IN_THIS_PROCESS", "1") };
        let variables = sign_in_variables().unwrap();
        for expected in ["APPDATA", "LOCALAPPDATA", "USERPROFILE", "SystemRoot", "Path", "TEMP"] {
            assert!(value_of(&variables, expected).is_some_and(|value| !value.is_empty()), "{expected}");
        }
        assert_eq!(value_of(&variables, "WLAUNCHER_ONLY_IN_THIS_PROCESS"), None);
    }
}
