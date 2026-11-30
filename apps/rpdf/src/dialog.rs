//! The two Windows dialogs rPDF uses: picking a file to open, and saying why
//! it stopped, since it has no console to say it in.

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

pub fn show_error(text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("rPDF"), MB_OK | MB_ICONERROR);
    }
}

/// Without a console a panic would close the window without a word.
pub fn report_panics() {
    std::panic::set_hook(Box::new(|panic| show_error(&format!("rPDF stopped: {panic}"))));
}
