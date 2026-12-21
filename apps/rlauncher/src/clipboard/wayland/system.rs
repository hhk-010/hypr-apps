//! Puts things on the Wayland clipboard. A Wayland clipboard holds no data:
//! its owner hands the data over each time a program pastes, so rLauncher
//! keeps a thread that answers those requests for as long as its copy is
//! the current one.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use anyhow::{Result, anyhow};
use image::RgbaImage;
use wayland_client::globals::GlobalListContents;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_offer_v1::ZwlrDataControlOfferV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1};

use super::{ENTRY_TYPE_PREFIX, GNOME_FILES, PNG, PRIVATE_HINT, TEXT_TYPES, URI_LIST, connect};
use crate::log;
use crate::paths::file_uri;

/// One type the clipboard is offered as, and its data.
pub type Block = (String, Vec<u8>);

/// The data of one copy, shared with the threads that write it out.
type Offers = Arc<Vec<(String, Arc<Vec<u8>>)>>;

pub fn write_text(text: &str) -> Result<()> {
    write(&[text_block(text)])
}

/// Offered under every name text goes by; see [`write`].
pub fn text_block(text: &str) -> Block {
    (TEXT_TYPES[0].to_owned(), text.as_bytes().to_vec())
}

/// Files as file managers copy them, and their paths as text for terminals.
pub fn file_blocks(paths: &[PathBuf]) -> Vec<Block> {
    let uris: Vec<String> = paths.iter().map(|path| file_uri(path)).collect();
    let text: Vec<String> = paths.iter().map(|path| path.to_string_lossy().into_owned()).collect();
    vec![
        (GNOME_FILES.to_owned(), format!("copy\n{}", uris.join("\n")).into_bytes()),
        (URI_LIST.to_owned(), format!("{}\r\n", uris.join("\r\n")).into_bytes()),
        text_block(&text.join("\n")),
    ]
}

/// The picture as PNG, and as its stored file, which a terminal pastes as a
/// path: that is how a picture reaches a program running in one.
pub fn image_blocks(png: &[u8], _image: &RgbaImage, file: &Path) -> Result<Vec<Block>> {
    let mut blocks = vec![(PNG.to_owned(), png.to_vec())];
    blocks.extend(file_blocks(&[file.to_path_buf()]));
    Ok(blocks)
}

pub fn history_entry_block(id: u64) -> Block {
    (format!("{ENTRY_TYPE_PREFIX}{id}"), Vec::new())
}

/// Makes `blocks` the clipboard. Text is offered under each of its names.
pub fn write(blocks: &[Block]) -> Result<()> {
    offer(owner()?, blocks).map(|_| ())
}

/// The secret copy still on the clipboard, until another copy takes its
/// place or it is cleared.
static SECRET: Mutex<Option<ZwlrDataControlSourceV1>> = Mutex::new(None);

/// Puts a password or a code on the clipboard, marked as one so that
/// clipboard histories, rLauncher's own included, leave it out, and takes it
/// off again after `keep_for` unless something else was copied since.
pub fn write_secret(text: &str, keep_for: Duration) -> Result<()> {
    let owner = owner()?;
    let source = offer(owner, &[text_block(text), (PRIVATE_HINT.to_owned(), b"secret".to_vec())])?;
    *SECRET.lock().unwrap() = Some(source.clone());
    thread::spawn(move || {
        thread::sleep(keep_for);
        let mut secret = SECRET.lock().unwrap();
        if secret.as_ref() == Some(&source) {
            *secret = None;
            owner.device.set_selection(None);
            source.destroy();
            let _ = owner.connection.flush();
        }
    });
    Ok(())
}

fn offer(owner: &Owner, blocks: &[Block]) -> Result<ZwlrDataControlSourceV1> {
    let offers: Offers = Arc::new(with_text_names(blocks));
    let source = owner.manager.create_data_source(&owner.handle, Arc::clone(&offers));
    for (mime, _) in offers.iter() {
        source.offer(mime.clone());
    }
    owner.device.set_selection(Some(&source));
    owner.connection.flush()?;
    Ok(source)
}

fn with_text_names(blocks: &[Block]) -> Vec<(String, Arc<Vec<u8>>)> {
    let mut offers: Vec<(String, Arc<Vec<u8>>)> = Vec::new();
    for (mime, bytes) in blocks {
        let bytes = Arc::new(bytes.clone());
        let names: &[&str] = if mime == TEXT_TYPES[0] { &TEXT_TYPES } else { &[mime.as_str()] };
        for name in names {
            if !offers.iter().any(|(offered, _)| offered == name) {
                offers.push(((*name).to_owned(), Arc::clone(&bytes)));
            }
        }
    }
    offers
}

/// The owner's connection, made on the first copy. Requests go out from the
/// calling thread; its own thread answers the compositor.
struct Owner {
    connection: Connection,
    handle: QueueHandle<OwnerState>,
    manager: ZwlrDataControlManagerV1,
    device: ZwlrDataControlDeviceV1,
}

fn owner() -> Result<&'static Owner> {
    static OWNER: OnceLock<Result<Owner, String>> = OnceLock::new();
    let owner = OWNER.get_or_init(|| start_owner().map_err(|problem| format!("{problem:#}")));
    owner.as_ref().map_err(|problem| anyhow!("the clipboard cannot be set: {problem}"))
}

fn start_owner() -> Result<Owner> {
    let session = connect::<OwnerState>()?;
    let owner = Owner {
        connection: session.connection.clone(),
        handle: session.queue.handle(),
        manager: session.manager.clone(),
        device: session.device.clone(),
    };
    let mut queue = session.queue;
    thread::spawn(move || {
        while queue.blocking_dispatch(&mut OwnerState).is_ok() {}
        log::warn("the clipboard owner lost its Wayland connection");
    });
    Ok(owner)
}

struct OwnerState;

impl Dispatch<ZwlrDataControlSourceV1, Offers> for OwnerState {
    fn event(
        _: &mut Self,
        source: &ZwlrDataControlSourceV1,
        event: zwlr_data_control_source_v1::Event,
        offers: &Offers,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            // A large picture takes a while to write, and a program that
            // reads slowly must not hold up the next request.
            zwlr_data_control_source_v1::Event::Send { mime_type, fd } => {
                let Some((_, bytes)) = offers.iter().find(|(mime, _)| *mime == mime_type) else { return };
                let bytes = Arc::clone(bytes);
                thread::spawn(move || {
                    let _ = File::from(fd).write_all(&bytes);
                });
            }
            // Another copy took over; the data goes with the source.
            zwlr_data_control_source_v1::Event::Cancelled => {
                let mut secret = SECRET.lock().unwrap();
                if secret.as_ref() == Some(source) {
                    *secret = None;
                }
                source.destroy();
            }
            _ => {}
        }
    }
}

/// The owner never reads, so every offer it is told about is let go at once.
impl Dispatch<ZwlrDataControlDeviceV1, ()> for OwnerState {
    fn event(
        _: &mut Self,
        _: &ZwlrDataControlDeviceV1,
        event: zwlr_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_device_v1::Event::DataOffer { id } = event {
            id.destroy();
        }
    }

    event_created_child!(OwnerState, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for OwnerState {
    fn event(
        _: &mut Self,
        _: &ZwlrDataControlOfferV1,
        _: <ZwlrDataControlOfferV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for OwnerState {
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

impl Dispatch<WlSeat, ()> for OwnerState {
    fn event(_: &mut Self, _: &WlSeat, _: <WlSeat as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwlrDataControlManagerV1, ()> for OwnerState {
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
    use super::*;

    #[test]
    fn text_is_offered_under_each_of_its_names_once() {
        let offers = with_text_names(&[text_block("hi"), (PNG.to_owned(), vec![1]), text_block("again")]);
        let names: Vec<&str> = offers.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "TEXT", "STRING", "image/png"]);
        assert_eq!(offers[4].1.as_slice(), b"hi");
    }

    #[test]
    fn files_are_offered_as_addresses_and_as_paths() {
        let blocks = file_blocks(&[PathBuf::from("/tmp/a b.txt"), PathBuf::from("/tmp/c")]);
        let text =
            |mime: &str| String::from_utf8(blocks.iter().find(|(each, _)| each == mime).unwrap().1.clone()).unwrap();
        assert_eq!(text(GNOME_FILES), "copy\nfile:///tmp/a%20b.txt\nfile:///tmp/c");
        assert_eq!(text(URI_LIST), "file:///tmp/a%20b.txt\r\nfile:///tmp/c\r\n");
        assert_eq!(text(TEXT_TYPES[0]), "/tmp/a b.txt\n/tmp/c");
    }

    #[test]
    fn a_history_entry_is_marked_by_its_type() {
        assert_eq!(history_entry_block(42), ("application/x-rlauncher-entry-42".to_owned(), Vec::new()));
    }
}
