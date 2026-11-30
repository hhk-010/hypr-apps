//! Fetches the icon Explorer would show for an app or a file. The shell can
//! be slow, so icons are loaded on their own thread and arrive as events.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP,
    ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, IBindCtx};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY};
use windows::core::HSTRING;

use crate::events::{UiEvent, UiSender};

/// Icons are fetched at this size and scaled down, so they stay sharp on a
/// high-DPI screen.
const ICON_SIDE: i32 = 64;
const BYTES_PER_PIXEL: usize = 4;
const RETRY_DELAY: Duration = Duration::from_millis(120);

/// RGBA with colour already multiplied by alpha, as the shell provides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconPixels {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

pub struct IconRequest {
    /// Names the icon in the cache; several items can share one.
    pub key: String,
    /// A path, or `shell:AppsFolder\<id>` for an app.
    pub shell_name: String,
}

/// Starts the loader thread. Each request is answered with `UiEvent::Icon`.
pub fn spawn_loader(ui: UiSender) -> Sender<IconRequest> {
    let (requests, queue) = channel::<IconRequest>();
    thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let mut waiting = Vec::new();
        while let Some(request) = newest_request(&queue, &mut waiting) {
            let pixels = load(&request.shell_name);
            ui.send(UiEvent::Icon { key: request.key, pixels });
        }
    });
    requests
}

/// The request asked for last, since that is the row on screen right now;
/// older ones wait in `waiting`. Blocks while there is nothing to do, and
/// returns `None` once the window is gone and everything is served.
fn newest_request(queue: &Receiver<IconRequest>, waiting: &mut Vec<IconRequest>) -> Option<IconRequest> {
    waiting.extend(queue.try_iter());
    if waiting.is_empty() {
        waiting.extend(queue.recv().ok());
        waiting.extend(queue.try_iter());
    }
    waiting.pop()
}

/// The shell now and then fails the first request for an icon it has not
/// cached yet, so a miss is tried once more before it counts.
/// The calling thread must have COM initialised.
pub fn load(shell_name: &str) -> Option<IconPixels> {
    load_once(shell_name).or_else(|| {
        thread::sleep(RETRY_DELAY);
        load_once(shell_name)
    })
}

fn load_once(shell_name: &str) -> Option<IconPixels> {
    let size = SIZE { cx: ICON_SIDE, cy: ICON_SIDE };
    unsafe {
        let name = HSTRING::from(shell_name);
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&name, None::<&IBindCtx>).ok()?;
        let bitmap = factory.GetImage(size, SIIGBF_ICONONLY).ok()?;
        let pixels = bitmap_pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}

unsafe fn bitmap_pixels(bitmap: HBITMAP) -> Option<IconPixels> {
    let (width, height) = unsafe { bitmap_size(bitmap) }?;
    let mut bgra = vec![0u8; width * height * BYTES_PER_PIXEL];
    let mut layout = top_down_32_bit(width, height);
    let copied_rows = unsafe {
        let screen = GetDC(None);
        let rows =
            GetDIBits(screen, bitmap, 0, height as u32, Some(bgra.as_mut_ptr().cast()), &mut layout, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
        rows
    };
    (copied_rows as usize == height).then(|| IconPixels { width, height, rgba: bgra_to_rgba(bgra) })
}

unsafe fn bitmap_size(bitmap: HBITMAP) -> Option<(usize, usize)> {
    let mut details = BITMAP::default();
    let wanted = size_of::<BITMAP>() as i32;
    let written = unsafe { GetObjectW(bitmap.into(), wanted, Some((&raw mut details).cast())) };
    let is_usable = written == wanted && details.bmWidth > 0 && details.bmHeight > 0;
    is_usable.then_some((details.bmWidth as usize, details.bmHeight as usize))
}

/// A negative height asks for rows from the top down, the order RGBA uses.
fn top_down_32_bit(width: usize, height: usize) -> BITMAPINFO {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width as i32,
        biHeight: -(height as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    BITMAPINFO { bmiHeader: header, ..Default::default() }
}

/// Swaps blue and red. An icon without an alpha channel comes back with
/// every alpha at zero, which would draw nothing, so it is made opaque.
fn bgra_to_rgba(mut pixels: Vec<u8>) -> Vec<u8> {
    let has_alpha = pixels.as_chunks::<BYTES_PER_PIXEL>().0.iter().any(|pixel| pixel[3] != 0);
    for pixel in pixels.as_chunks_mut::<BYTES_PER_PIXEL>().0 {
        pixel.swap(0, 2);
        if !has_alpha {
            pixel[3] = 255;
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    fn com() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
    }

    fn request(key: &str) -> IconRequest {
        IconRequest { key: key.to_owned(), shell_name: String::new() }
    }

    #[test]
    fn the_newest_request_is_served_first_and_none_is_lost() {
        let (requests, queue) = channel();
        let mut waiting = Vec::new();
        for key in ["first", "second", "third"] {
            requests.send(request(key)).unwrap();
        }
        assert_eq!(newest_request(&queue, &mut waiting).unwrap().key, "third");
        requests.send(request("fourth")).unwrap();
        let mut order = Vec::new();
        drop(requests);
        while let Some(next) = newest_request(&queue, &mut waiting) {
            order.push(next.key);
        }
        assert_eq!(order, ["fourth", "second", "first"]);
    }

    #[test]
    fn blue_and_red_are_swapped_and_alpha_is_kept() {
        assert_eq!(bgra_to_rgba(vec![1, 2, 3, 200, 4, 5, 6, 0]), [3, 2, 1, 200, 6, 5, 4, 0]);
    }

    #[test]
    fn an_icon_with_no_alpha_at_all_becomes_opaque() {
        assert_eq!(bgra_to_rgba(vec![1, 2, 3, 0, 4, 5, 6, 0]), [3, 2, 1, 255, 6, 5, 4, 255]);
    }

    #[test]
    fn a_real_file_has_an_icon_with_visible_pixels() {
        com();
        let icon = load(r"C:\Windows\System32\notepad.exe").expect("notepad.exe has an icon");
        assert_eq!((icon.width, icon.height), (ICON_SIDE as usize, ICON_SIDE as usize));
        assert_eq!(icon.rgba.len(), icon.width * icon.height * BYTES_PER_PIXEL);
        assert!(icon.rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
    }

    #[test]
    fn a_folder_and_an_app_id_have_icons() {
        com();
        assert!(load(r"C:\Windows").is_some());
        assert!(load(r"shell:AppsFolder\Microsoft.Windows.Explorer").is_some());
    }

    #[test]
    fn a_missing_file_has_no_icon() {
        com();
        assert_eq!(load(r"C:\no\such\wlauncher-file.xyz"), None);
    }
}
