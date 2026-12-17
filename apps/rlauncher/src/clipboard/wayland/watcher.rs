//! Listens for clipboard changes and records each one in the history.

use std::collections::HashMap;
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use rustix::pipe::{PipeFlags, pipe_with};
use wayland_client::backend::ObjectId;
use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1};

use super::{ENTRY_TYPE_PREFIX, GNOME_FILES, PNG, PRIVATE_HINT, Session, TEXT_TYPES, URI_LIST, connect, wait_readable};
use crate::clipboard::formats;
use crate::clipboard::store::{self, Captured, ClipboardStore, Limits};
use crate::events::{UiEvent, UiSender};
use crate::log;
use crate::paths::path_from_file_uri;

/// How long the clipboard must stay unchanged before it is read, so a burst
/// of copies is recorded once, as its final state.
const SETTLE: Duration = Duration::from_millis(150);
/// A program that owns the clipboard but does not hand its data over in
/// this time is given up on.
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const FILE_LIST_MAX_BYTES: usize = 4 * 1024 * 1024;
const LINK_MAX_BYTES: usize = 16 * 1024;
/// A PNG is smaller than its pixels; the allowance covers its headers.
const BYTES_PER_PIXEL: u64 = 4;
const IMAGE_HEADER_ALLOWANCE: u64 = 2048;

/// Starts the watcher thread, which runs until the process ends.
pub fn spawn(store: Arc<Mutex<ClipboardStore>>, ui: UiSender) {
    thread::spawn(move || {
        if let Err(problem) = watch(&store, &ui) {
            log::warn(format!("clipboard history is off: {problem:#}"));
        }
    });
}

fn watch(store: &Mutex<ClipboardStore>, ui: &UiSender) -> Result<()> {
    let mut session = connect::<WatcherState>()?;
    let mut state = WatcherState::default();
    // The clipboard as it was before rLauncher started is not a new copy.
    session.queue.roundtrip(&mut state)?;
    state.changed_at = None;
    while !state.finished {
        let wait = state.changed_at.map(|changed_at| SETTLE.saturating_sub(changed_at.elapsed()));
        session.dispatch(&mut state, wait)?;
        if state.changed_at.is_some_and(|changed_at| changed_at.elapsed() >= SETTLE) {
            state.changed_at = None;
            record_current(&session, &state, store, ui);
        }
    }
    anyhow::bail!("the compositor stopped the clipboard device")
}

fn record_current(session: &Session<WatcherState>, state: &WatcherState, store: &Mutex<ClipboardStore>, ui: &UiSender) {
    let limits = store.lock().unwrap().limits().clone();
    let Some(offer) = state.selection.as_ref().filter(|_| limits.enabled) else { return };
    let types = state.offers.get(&offer.id()).cloned().unwrap_or_default();
    let outcome = match history_entry(&types) {
        Some(id) => store.lock().unwrap().bring_entry_to_top(id),
        None => read(&session.connection, offer, &types, &limits)
            .and_then(|captured| captured.map_or(Ok(false), |captured| store::record(store, &captured))),
    };
    match outcome {
        Ok(true) => ui.send(UiEvent::ClipboardChanged),
        Ok(false) => {}
        Err(problem) => log::warn(format!("clipboard copy not recorded: {problem:#}")),
    }
}

/// The history entry on the clipboard, when rLauncher put it back itself.
fn history_entry(types: &[String]) -> Option<u64> {
    types.iter().find_map(|mime| mime.strip_prefix(ENTRY_TYPE_PREFIX)?.parse().ok())
}

/// What is on the clipboard, if it is something the history keeps: copied
/// files first, then text, then a picture. `None` covers a copy marked
/// private and anything over the limits.
fn read(
    connection: &Connection,
    offer: &ZwlrDataControlOfferV1,
    types: &[String],
    limits: &Limits,
) -> Result<Option<Captured>> {
    let has = |mime: &str| types.iter().any(|offered| offered == mime);
    let receive = |mime: &str, max_bytes: usize| receive(connection, offer, mime, max_bytes);
    if has(PRIVATE_HINT) {
        return Ok(None);
    }
    for (mime, parse) in [(GNOME_FILES, gnome_files as fn(&str) -> Option<Vec<PathBuf>>), (URI_LIST, file_list)] {
        if has(mime)
            && let Some(paths) =
                receive(mime, FILE_LIST_MAX_BYTES)?.and_then(|bytes| parse(&String::from_utf8_lossy(&bytes)))
        {
            return Ok(Some(Captured::Files(paths)));
        }
    }
    let text_type = TEXT_TYPES.iter().find(|mime| has(mime));
    let image_type = image_type(types);
    if let Some(text_type) = text_type {
        // A browser's "Copy image" offers the picture and its address as
        // text; the picture is what was copied.
        let is_picture_with_its_link = image_type.is_some()
            && receive(text_type, LINK_MAX_BYTES)?
                .is_some_and(|link| formats::is_link(&String::from_utf8_lossy(&link)));
        if !is_picture_with_its_link {
            let text = receive(text_type, limits.max_text_bytes.saturating_add(1))?;
            return Ok(
                text.map(|bytes| Captured::Text(String::from_utf8_lossy(&bytes).trim_end_matches('\0').to_owned()))
            );
        }
    }
    let Some(image_type) = image_type else { return Ok(None) };
    let max_bytes = limits
        .max_image_pixels
        .saturating_mul(BYTES_PER_PIXEL)
        .saturating_add(IMAGE_HEADER_ALLOWANCE)
        .min(usize::MAX as u64);
    let Some(bytes) = receive(image_type, max_bytes as usize)? else { return Ok(None) };
    let image = image::load_from_memory(&bytes).context("the copied picture could not be read")?;
    Ok(Some(Captured::Image(image.into_rgba8())))
}

/// PNG keeps transparency, so it is preferred; BMP is the other kind the
/// image reader knows.
fn image_type(types: &[String]) -> Option<&'static str> {
    [PNG, "image/bmp"].into_iter().find(|wanted| types.iter().any(|offered| offered == wanted))
}

/// Asks the clipboard's owner for its data as `mime` and reads it through a
/// pipe. `None` when there is more than `max_bytes` of it.
fn receive(
    connection: &Connection,
    offer: &ZwlrDataControlOfferV1,
    mime: &str,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>> {
    let (reader, writer) = pipe_with(PipeFlags::CLOEXEC)?;
    offer.receive(mime.to_owned(), writer.as_fd());
    connection.flush()?;
    // The owner has its own copy now; ours must go, or the end never comes.
    drop(writer);
    read_all(reader, max_bytes)
}

fn read_all(reader: OwnedFd, max_bytes: usize) -> Result<Option<Vec<u8>>> {
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut data = Vec::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || !wait_readable(&reader, Some(left))? {
            anyhow::bail!("the program that copied did not hand the data over");
        }
        let read = rustix::io::read(&reader, &mut buffer)?;
        if read == 0 {
            return Ok(Some(data));
        }
        data.extend_from_slice(&buffer[..read]);
        if data.len() > max_bytes {
            return Ok(None);
        }
    }
}

/// GNOME's list: `copy` or `cut`, then one address a line.
fn gnome_files(text: &str) -> Option<Vec<PathBuf>> {
    let mut lines = text.lines();
    let action = lines.next()?.trim();
    if action != "copy" && action != "cut" {
        return None;
    }
    paths_from(lines)
}

/// A `text/uri-list` is files only when every address in it is a local one:
/// a browser offers a link the same way.
fn file_list(text: &str) -> Option<Vec<PathBuf>> {
    paths_from(text.lines().filter(|line| !line.starts_with('#')))
}

fn paths_from<'a>(lines: impl Iterator<Item = &'a str>) -> Option<Vec<PathBuf>> {
    let lines = lines.map(str::trim).filter(|line| !line.is_empty());
    let paths: Option<Vec<PathBuf>> = lines.map(path_from_file_uri).collect();
    paths.filter(|paths| !paths.is_empty())
}

/// The offers the compositor has announced and their types, and which one
/// is the clipboard now.
#[derive(Default)]
struct WatcherState {
    offers: HashMap<ObjectId, Vec<String>>,
    selection: Option<ZwlrDataControlOfferV1>,
    /// When the clipboard last changed, until it has been read.
    changed_at: Option<Instant>,
    finished: bool,
}

impl WatcherState {
    fn forget(&mut self, offer: &ZwlrDataControlOfferV1) {
        self.offers.remove(&offer.id());
        offer.destroy();
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for WatcherState {
    fn event(
        state: &mut Self,
        _: &ZwlrDataControlDeviceV1,
        event: zwlr_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_data_control_device_v1::Event::DataOffer { id } => {
                state.offers.insert(id.id(), Vec::new());
            }
            zwlr_data_control_device_v1::Event::Selection { id } => {
                if let Some(previous) = state.selection.take() {
                    state.forget(&previous);
                }
                state.selection = id;
                state.changed_at = Some(Instant::now());
            }
            // The selection made by highlighting text is not a copy.
            zwlr_data_control_device_v1::Event::PrimarySelection { id: Some(offer) } => state.forget(&offer),
            zwlr_data_control_device_v1::Event::Finished => state.finished = true,
            _ => {}
        }
    }

    event_created_child!(WatcherState, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for WatcherState {
    fn event(
        state: &mut Self,
        offer: &ZwlrDataControlOfferV1,
        event: zwlr_data_control_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
            state.offers.entry(offer.id()).or_default().push(mime_type);
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for WatcherState {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for WatcherState {
    fn event(_: &mut Self, _: &WlSeat, _: <WlSeat as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwlrDataControlManagerV1, ()> for WatcherState {
    fn event(
        _: &mut Self,
        _: &ZwlrDataControlManagerV1,
        _: <ZwlrDataControlManagerV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn types(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn rlaunchers_own_copy_is_known_by_its_type() {
        assert_eq!(history_entry(&types(&["text/plain", "application/x-rlauncher-entry-17"])), Some(17));
        assert_eq!(history_entry(&types(&["text/plain"])), None);
    }

    #[test]
    fn copied_files_are_read_from_either_list() {
        let expected = vec![PathBuf::from("/tmp/a b.txt"), PathBuf::from("/tmp/c")];
        assert_eq!(gnome_files("copy\nfile:///tmp/a%20b.txt\nfile:///tmp/c"), Some(expected.clone()));
        assert_eq!(file_list("# from Dolphin\r\nfile:///tmp/a%20b.txt\r\nfile:///tmp/c\r\n"), Some(expected));
        assert_eq!(gnome_files("nautilus\nfile:///tmp/c"), None);
    }

    #[test]
    fn a_link_is_not_a_file() {
        assert_eq!(file_list("https://example.com/\r\n"), None);
        assert_eq!(file_list("file:///tmp/a\r\nhttps://example.com/\r\n"), None);
        assert_eq!(file_list(""), None);
    }

    #[test]
    fn png_is_preferred_to_bmp() {
        assert_eq!(image_type(&types(&["image/bmp", "image/png"])), Some("image/png"));
        assert_eq!(image_type(&types(&["image/jpeg"])), None);
    }

    #[test]
    fn data_is_read_to_its_end_unless_it_is_too_much() {
        let (reader, writer) = pipe_with(PipeFlags::CLOEXEC).unwrap();
        let mut writer = std::fs::File::from(writer);
        writer.write_all(b"hello").unwrap();
        drop(writer);
        assert_eq!(read_all(reader, 10).unwrap().as_deref(), Some(&b"hello"[..]));
        let (reader, writer) = pipe_with(PipeFlags::CLOEXEC).unwrap();
        std::fs::File::from(writer).write_all(b"too long").unwrap();
        assert_eq!(read_all(reader, 3).unwrap(), None);
    }
}
