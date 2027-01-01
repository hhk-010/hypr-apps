//! Puts things on the Wayland clipboard. A Wayland clipboard holds no data:
//! its owner hands the data over each time a program pastes, so rLauncher
//! keeps a thread that answers those requests for as long as its copy is
//! the current one.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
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
pub fn image_blocks(png: Vec<u8>, file: &Path) -> Result<Vec<Block>> {
    let mut blocks = vec![(PNG.to_owned(), png)];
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

/// How other programs are getting on with reading rLauncher's copies.
#[derive(Debug, Default, Clone, Copy)]
struct Reads {
    going: usize,
    last_ended: Option<Instant>,
}

static READS: Mutex<Reads> = Mutex::new(Reads { going: 0, last_ended: None });
static READS_CHANGED: Condvar = Condvar::new();

/// A program may read a copy as several types, one after another; once it
/// has asked for nothing this long, it has what it wants.
const READS_SETTLE: Duration = Duration::from_millis(150);

impl Reads {
    /// How much longer to wait for a copy pasted at `since` to have been
    /// read; `None` once it has been.
    fn left(&self, since: Instant, now: Instant) -> Option<Duration> {
        match self.last_ended.filter(|ended| self.going == 0 && *ended >= since) {
            Some(ended) => READS_SETTLE.checked_sub(now - ended).filter(|left| !left.is_zero()),
            None => Some(Duration::MAX),
        }
    }
}

fn reads() -> MutexGuard<'static, Reads> {
    READS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Blocks until a program has read the clipboard since `since`, or for
/// `at_most`: one that has no use for what is on it never does.
pub fn wait_until_read(since: Instant, at_most: Duration) {
    let deadline = since + at_most;
    let mut current = reads();
    loop {
        let now = Instant::now();
        let Some(left) = current.left(since, now) else { return };
        let left = left.min(deadline.saturating_duration_since(now));
        if left.is_zero() {
            return;
        }
        current = READS_CHANGED.wait_timeout(current, left).unwrap_or_else(PoisonError::into_inner).0;
    }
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
                reads().going += 1;
                thread::spawn(move || {
                    let _ = File::from(fd).write_all(&bytes);
                    let mut reads = reads();
                    reads.going -= 1;
                    reads.last_ended = Some(Instant::now());
                    READS_CHANGED.notify_all();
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
    fn a_copy_is_read_once_nothing_has_been_asked_for_in_a_while() {
        let pasted = Instant::now();
        let after = |millis| pasted + Duration::from_millis(millis);
        let reads = |going, last_ended| Reads { going, last_ended };
        assert_eq!(reads(0, None).left(pasted, after(500)), Some(Duration::MAX));
        assert_eq!(reads(1, Some(after(10))).left(pasted, after(500)), Some(Duration::MAX), "one is still going");
        assert_eq!(reads(0, Some(after(10))).left(after(20), after(500)), Some(Duration::MAX), "that was before");
        assert_eq!(reads(0, Some(after(10))).left(pasted, after(60)), Some(Duration::from_millis(100)));
        assert_eq!(reads(0, Some(after(10))).left(pasted, after(160)), None);
    }

    #[test]
    fn a_history_entry_is_marked_by_its_type() {
        assert_eq!(history_entry_block(42), ("application/x-rlauncher-entry-42".to_owned(), Vec::new()));
    }
}
