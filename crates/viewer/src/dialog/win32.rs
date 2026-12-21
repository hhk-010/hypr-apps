//! The dialogs on Windows, from Win32 itself.

#[cfg(feature = "file-dialog")]
use std::ffi::OsString;
#[cfg(feature = "file-dialog")]
use std::os::windows::ffi::OsStringExt;
#[cfg(feature = "file-dialog")]
use std::path::PathBuf;

#[cfg(feature = "file-dialog")]
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
#[cfg(feature = "file-dialog")]
use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::HSTRING;
#[cfg(feature = "file-dialog")]
use windows::core::{PCWSTR, PWSTR};

#[cfg(feature = "file-dialog")]
use super::Filter;

/// Room for a long path in the file box.
#[cfg(feature = "file-dialog")]
const PATH_ROOM: usize = 32_768;

/// Asks for a file. Blocks until the dialog closes, so call it off the window's thread.
#[cfg(feature = "file-dialog")]
pub fn pick_file(filter: &Filter) -> Option<PathBuf> {
    unsafe {
        // The dialog shows shell folders, which need COM on this thread.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let filters = filter_text(filter).encode_utf16().collect::<Vec<u16>>();
    let title = HSTRING::from(filter.title);
    let mut path = vec![0u16; PATH_ROOM];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filters.as_ptr()),
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: PATH_ROOM as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    let picked = unsafe { GetOpenFileNameW(&mut dialog) }.as_bool();
    let length = path.iter().position(|unit| *unit == 0).unwrap_or(0);
    (picked && length > 0).then(|| PathBuf::from(OsString::from_wide(&path[..length])))
}

/// The dialog's list of types: pairs of a name and its patterns, each ended
/// by a nul, and the list ended by one more. Windows matches without case.
#[cfg(feature = "file-dialog")]
fn filter_text(filter: &Filter) -> String {
    let patterns: Vec<String> = filter.extensions.iter().map(|extension| format!("*.{extension}")).collect();
    format!("{}\0{}\0All files\0*.*\0\0", filter.name, patterns.join(";"))
}

/// Shows `text` in a message box.
pub fn show_error(app: &str, text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(app), MB_OK | MB_ICONERROR);
    }
}

#[cfg(all(test, feature = "file-dialog"))]
mod tests {
    use super::*;

    #[test]
    fn the_type_list_names_every_extension() {
        let filter = Filter { title: "", name: "Pictures", extensions: &["png", "jpg"] };
        assert_eq!(filter_text(&filter), "Pictures\0*.png;*.jpg\0All files\0*.*\0\0");
    }
}
