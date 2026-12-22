//! Reads and writes the Windows clipboard.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::core::HSTRING;

use super::formats as windows_formats;
use crate::clipboard::formats;
use crate::clipboard::store::{Captured, Limits};

/// Another program may hold the clipboard for a moment after changing it.
const OPEN_ATTEMPTS: u32 = 10;
const OPEN_RETRY_DELAY: Duration = Duration::from_millis(20);

/// Password managers add one of these to keep a copy out of history tools.
const EXCLUDE_FORMAT: &str = "ExcludeClipboardContentFromMonitorProcessing";
const INCLUDE_IN_HISTORY_FORMAT: &str = "CanIncludeInClipboardHistory";
const PNG_FORMAT: &str = "PNG";
/// Tells Explorer whether pasted files are copied or moved.
const DROP_EFFECT_FORMAT: &str = "Preferred DropEffect";
const DROP_EFFECT_COPY: u32 = 1;
/// Marks a copy rLauncher put back from its own history and holds the
/// entry's id. Without it the watcher would store the copy again, and a
/// picture's file as a second entry.
const HISTORY_ENTRY_FORMAT: &str = "rLauncherHistoryEntry";

const FILE_LIST_MAX_BYTES: usize = 4 * 1024 * 1024;
const FLAG_MAX_BYTES: usize = 64;
const LINK_MAX_BYTES: usize = 16 * 1024;
const BYTES_PER_PIXEL: u64 = 4;
/// Room for the largest bitmap header and a full palette.
const BITMAP_HEADER_ALLOWANCE: u64 = 2048;

/// Keeps the clipboard open for this thread until dropped.
struct OpenClipboardGuard;

impl OpenClipboardGuard {
    fn open() -> Result<Self> {
        for _ in 1..OPEN_ATTEMPTS {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Self);
            }
            thread::sleep(OPEN_RETRY_DELAY);
        }
        unsafe { OpenClipboard(None) }.context("another program is holding the clipboard")?;
        Ok(Self)
    }
}

impl Drop for OpenClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// What is on the clipboard now, if it is something the history keeps:
/// copied files first, then text, then a picture. `None` covers an empty
/// clipboard, a copy marked private, and anything over the limits.
pub fn read(limits: &Limits) -> Result<Option<Captured>> {
    let (png, dib) = {
        let _clipboard = OpenClipboardGuard::open()?;
        if is_marked_private() {
            return Ok(None);
        }
        if let Some(block) = format_bytes(u32::from(CF_HDROP.0), FILE_LIST_MAX_BYTES) {
            return Ok(Some(Captured::Files(windows_formats::decode_file_list(&block)?)));
        }
        if has_format(u32::from(CF_UNICODETEXT.0)) && !is_picture_with_its_link() {
            return Ok(read_text(limits));
        }
        image_bytes(limits)
    };
    // Decoding a large picture takes a while, and no other program can copy
    // while the clipboard is open, so it is closed first.
    decode_image(png, dib, limits)
}

/// A browser's "Copy image" offers the picture and its address as text; the
/// picture is what was copied. Office does the reverse, offering copied text
/// with a rendering of it, and there the text is kept.
fn is_picture_with_its_link() -> bool {
    let has_picture = has_format(registered(PNG_FORMAT)) || has_format(u32::from(CF_DIB.0));
    let link = format_bytes(u32::from(CF_UNICODETEXT.0), LINK_MAX_BYTES);
    has_picture && link.is_some_and(|link| formats::is_link(&windows_formats::decode_text(&link)))
}

fn is_marked_private() -> bool {
    let history_flag = format_bytes(registered(INCLUDE_IN_HISTORY_FORMAT), FLAG_MAX_BYTES);
    let history_refused = history_flag.is_some_and(|flag| flag.starts_with(&[0, 0, 0, 0]));
    history_refused || has_format(registered(EXCLUDE_FORMAT))
}

/// UTF-16 takes at most two bytes for each byte of the text we would keep.
fn read_text(limits: &Limits) -> Option<Captured> {
    let max_bytes = limits.max_text_bytes.saturating_mul(2).saturating_add(2);
    let text = windows_formats::decode_text(&format_bytes(u32::from(CF_UNICODETEXT.0), max_bytes)?);
    Some(Captured::Text(text))
}

/// The picture as PNG, or as a plain bitmap when there is none. The
/// clipboard must be open.
fn image_bytes(limits: &Limits) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let max_bytes = limits
        .max_image_pixels
        .saturating_mul(BYTES_PER_PIXEL)
        .saturating_add(BITMAP_HEADER_ALLOWANCE)
        .min(usize::MAX as u64) as usize;
    let png = format_bytes(registered(PNG_FORMAT), max_bytes);
    // The bitmap is only needed when there is no PNG worth reading.
    let png_is_a_picture = png.as_deref().is_some_and(|png| image::guess_format(png).is_ok());
    let dib = if png_is_a_picture { None } else { format_bytes(u32::from(CF_DIB.0), max_bytes) };
    (png, dib)
}

/// Prefers PNG, which keeps transparency, over the plain bitmap, and falls
/// back on the bitmap when the PNG cannot be read.
fn decode_image(png: Option<Vec<u8>>, dib: Option<Vec<u8>>, limits: &Limits) -> Result<Option<Captured>> {
    if let Some(picture) = png.and_then(|png| formats::read_picture(png, limits).ok()) {
        return Ok(picture);
    }
    match dib {
        Some(dib) => Ok(Some(Captured::Image(windows_formats::dib_to_image(&dib)?, None))),
        None => Ok(None),
    }
}

/// The history entry on the clipboard, when rLauncher put it back itself.
pub fn history_entry() -> Result<Option<u64>> {
    let _clipboard = OpenClipboardGuard::open()?;
    let marker = format_bytes(registered(HISTORY_ENTRY_FORMAT), FLAG_MAX_BYTES);
    Ok(marker.and_then(|bytes| Some(u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?))))
}

fn registered(name: &str) -> u32 {
    unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) }
}

fn has_format(format: u32) -> bool {
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// Copies one format's data out. `None` when the format is absent or larger
/// than `max_bytes`. The clipboard must be open.
fn format_bytes(format: u32, max_bytes: usize) -> Option<Vec<u8>> {
    if !has_format(format) {
        return None;
    }
    unsafe {
        let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
        let size = GlobalSize(memory);
        if size > max_bytes {
            return None;
        }
        let start = GlobalLock(memory) as *const u8;
        if start.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(start, size).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

/// One clipboard format and its data, ready to write.
pub type Block = (u32, Vec<u8>);

pub fn write_text(text: &str) -> Result<()> {
    write(&[text_block(text)])
}

/// The pw keyword copies secrets only on Linux, where rLauncher is made for
/// now; on Windows it says so rather than leave a password on the clipboard.
pub fn write_secret(_text: &str, _keep_for: std::time::Duration) -> Result<()> {
    anyhow::bail!("rLauncher copies passwords only on Linux")
}

pub fn text_block(text: &str) -> Block {
    (u32::from(CF_UNICODETEXT.0), windows_formats::encode_text(text))
}

/// Files the way Explorer puts them on the clipboard for Ctrl+C.
pub fn file_blocks(paths: &[PathBuf]) -> Vec<Block> {
    let copy_effect = DROP_EFFECT_COPY.to_le_bytes().to_vec();
    vec![
        (u32::from(CF_HDROP.0), windows_formats::encode_file_list(paths)),
        (registered(DROP_EFFECT_FORMAT), copy_effect),
    ]
}

/// The picture as PNG and as a plain bitmap, so any program can paste it,
/// and as its stored file, which a terminal pastes as a path. Windows
/// Terminal pastes only text and files, so the file is how a picture
/// reaches Claude Code or any other program running in it.
pub fn image_blocks(png: Vec<u8>, file: &Path) -> Result<Vec<Block>> {
    // Only the plain bitmap needs the pixels.
    let dib = windows_formats::image_to_dib(&formats::decode_png(&png)?)?;
    let mut blocks = vec![(registered(PNG_FORMAT), png), (u32::from(CF_DIB.0), dib)];
    blocks.extend(file_blocks(&[file.to_path_buf()]));
    Ok(blocks)
}

pub fn history_entry_block(id: u64) -> Block {
    (registered(HISTORY_ENTRY_FORMAT), id.to_le_bytes().to_vec())
}

pub fn write(blocks: &[Block]) -> Result<()> {
    let _clipboard = OpenClipboardGuard::open()?;
    unsafe { EmptyClipboard() }?;
    for (format, bytes) in blocks {
        set_format(*format, bytes)?;
    }
    Ok(())
}

/// Hands the clipboard its own copy of `bytes`. The system owns the memory
/// once it accepts it, so it is only freed here when it is refused.
fn set_format(format: u32, bytes: &[u8]) -> Result<()> {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
        let start = GlobalLock(memory) as *mut u8;
        if start.is_null() {
            let _ = GlobalFree(Some(memory));
            anyhow::bail!("could not lock clipboard memory");
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), start, bytes.len());
        let _ = GlobalUnlock(memory);
        if let Err(refused) = SetClipboardData(format, Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(refused.into());
        }
    }
    Ok(())
}

/// These tests use the real clipboard, so they replace whatever is on it and
/// must not run in parallel. Run them on purpose:
/// `cargo test -- --ignored --test-threads=1`
#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use super::*;
    use crate::config::ClipboardConfig;

    fn limits() -> Limits {
        Limits::from(&ClipboardConfig::default())
    }

    #[test]
    #[ignore = "replaces the real clipboard"]
    fn text_round_trips_through_the_clipboard() {
        let text = "rLauncher test — naïve 日本語 🎉\r\nsecond line";
        write_text(text).unwrap();
        assert_eq!(read(&limits()).unwrap(), Some(Captured::Text(text.to_owned())));
    }

    #[test]
    #[ignore = "replaces the real clipboard"]
    fn files_round_trip_through_the_clipboard() {
        let paths = vec![
            PathBuf::from(r"C:\Windows\System32\notepad.exe"),
            PathBuf::from(r"C:\rLauncher test\Résumé — final.pdf"),
        ];
        write(&file_blocks(&paths)).unwrap();
        assert_eq!(read(&limits()).unwrap(), Some(Captured::Files(paths)));
    }

    #[test]
    #[ignore = "replaces the real clipboard"]
    fn images_round_trip_through_the_clipboard_as_png_and_as_bitmap() {
        let image = RgbaImage::from_fn(7, 5, |x, y| Rgba([(x * 30) as u8, (y * 50) as u8, 99, 255]));
        let png = formats::encode_png(&image).unwrap();
        let dib = (u32::from(CF_DIB.0), windows_formats::image_to_dib(&image).unwrap());
        write(&[(registered(PNG_FORMAT), png.clone()), dib.clone()]).unwrap();
        assert_eq!(read(&limits()).unwrap(), Some(Captured::Image(image.clone(), Some(png))));

        // Without the PNG, the bitmap alone must give the same picture.
        write(&[dib]).unwrap();
        assert_eq!(read(&limits()).unwrap(), Some(Captured::Image(image, None)));
    }

    #[test]
    #[ignore = "replaces the real clipboard"]
    fn copies_marked_private_are_not_read() {
        let secret = (u32::from(CF_UNICODETEXT.0), windows_formats::encode_text("hunter2"));
        write(&[secret.clone(), (registered(EXCLUDE_FORMAT), vec![0])]).unwrap();
        assert_eq!(read(&limits()).unwrap(), None);
        write(&[secret.clone(), (registered(INCLUDE_IN_HISTORY_FORMAT), vec![0, 0, 0, 0])]).unwrap();
        assert_eq!(read(&limits()).unwrap(), None);
        write(&[secret, (registered(INCLUDE_IN_HISTORY_FORMAT), vec![1, 0, 0, 0])]).unwrap();
        assert_eq!(read(&limits()).unwrap(), Some(Captured::Text("hunter2".to_owned())));
    }

    #[test]
    #[ignore = "replaces the real clipboard"]
    fn an_entry_put_back_from_the_history_is_known_by_its_id() {
        write(&[text_block("from the history"), history_entry_block(742)]).unwrap();
        assert_eq!(history_entry().unwrap(), Some(742));
        write_text("copied elsewhere").unwrap();
        assert_eq!(history_entry().unwrap(), None);
    }

    #[test]
    #[ignore = "replaces the real clipboard"]
    fn text_over_the_limit_is_not_read() {
        write_text("far too long").unwrap();
        let tight = Limits { max_text_bytes: 3, ..limits() };
        assert_eq!(read(&tight).unwrap(), None);
    }
}
