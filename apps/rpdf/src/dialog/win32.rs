//! The dialogs on Windows, from Win32 itself.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

/// Room for a long path in the file box.
const PATH_ROOM: usize = 32_768;

/// Asks for a PDF. Blocks until the dialog closes, so call it off the window's thread.
pub fn pick_pdf() -> Option<PathBuf> {
    unsafe {
        // The dialog shows shell folders, which need COM on this thread.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let filter: Vec<u16> = "PDF documents\0*.pdf\0All files\0*.*\0\0".encode_utf16().collect();
    let mut path = vec![0u16; PATH_ROOM];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: PATH_ROOM as u32,
        lpstrTitle: w!("Open a PDF"),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    let picked = unsafe { GetOpenFileNameW(&mut dialog) }.as_bool();
    let length = path.iter().position(|unit| *unit == 0).unwrap_or(0);
    (picked && length > 0).then(|| PathBuf::from(OsString::from_wide(&path[..length])))
}

/// Shows `text` in a message box.
pub fn show_error(text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("rPDF"), MB_OK | MB_ICONERROR);
    }
}
