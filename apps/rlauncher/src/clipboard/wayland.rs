//! The clipboard on Wayland, through wlr-data-control, which Hyprland
//! offers: it lets a program watch and set the clipboard without having a
//! window in focus, which is all plain Wayland allows.
//!
//! The watcher and the owner of rLauncher's own copies each have their own
//! connection and thread. Reading the clipboard waits for its owner to
//! write the data, so when rLauncher owns it, the reading must not hold up
//! the thread that writes.

pub mod system;
pub mod watcher;

use std::os::fd::AsFd;
use std::time::Duration;

use anyhow::{Context, Result};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_device_v1::ZwlrDataControlDeviceV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1;

/// What text is offered as, the first one wanted most. Older X programs
/// running under XWayland ask for the last three.
pub const TEXT_TYPES: [&str; 5] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "TEXT", "STRING"];
/// Copied files: the standard list of addresses, and the one GNOME's Files
/// adds, which also says whether they were cut.
pub const URI_LIST: &str = "text/uri-list";
pub const GNOME_FILES: &str = "x-special/gnome-copied-files";
pub const PNG: &str = "image/png";
/// Password managers set this on a copy that should not be kept.
pub const PRIVATE_HINT: &str = "x-kde-passwordManagerHint";
/// rLauncher marks its own copies with the history entry's id in a type of
/// its own, so the watcher knows them without reading any data.
pub const ENTRY_TYPE_PREFIX: &str = "application/x-rlauncher-entry-";

/// A connection with a seat and its data-control device.
pub struct Session<State> {
    pub connection: Connection,
    pub queue: EventQueue<State>,
    pub manager: ZwlrDataControlManagerV1,
    pub device: ZwlrDataControlDeviceV1,
}

pub fn connect<State>() -> Result<Session<State>>
where
    State: Dispatch<WlRegistry, GlobalListContents>
        + Dispatch<WlSeat, ()>
        + Dispatch<ZwlrDataControlManagerV1, ()>
        + Dispatch<ZwlrDataControlDeviceV1, ()>
        + 'static,
{
    let connection = Connection::connect_to_env().context("no Wayland session")?;
    let (globals, queue) = registry_queue_init::<State>(&connection)?;
    let handle: QueueHandle<State> = queue.handle();
    let seat: WlSeat = globals.bind(&handle, 1..=1, ()).context("Wayland offers no seat")?;
    let manager: ZwlrDataControlManagerV1 =
        globals.bind(&handle, 1..=1, ()).context("the compositor does not offer wlr-data-control")?;
    let device = manager.get_data_device(&seat, &handle, ());
    Ok(Session { connection, queue, manager, device })
}

impl<State> Session<State> {
    /// Handles what has arrived, waiting up to `timeout` for something to
    /// arrive first; forever when it is `None`.
    pub fn dispatch(&mut self, state: &mut State, timeout: Option<Duration>) -> Result<()> {
        self.queue.dispatch_pending(state)?;
        self.queue.flush()?;
        if let Some(guard) = self.queue.prepare_read() {
            let ready = wait_readable(guard.connection_fd(), timeout)?;
            if ready {
                guard.read()?;
            }
        }
        self.queue.dispatch_pending(state)?;
        Ok(())
    }
}

/// True when `fd` has something to read before `timeout` runs out.
pub fn wait_readable(fd: impl AsFd, timeout: Option<Duration>) -> Result<bool> {
    let timeout = timeout.map(|timeout| Timespec::try_from(timeout).unwrap_or(Timespec { tv_sec: 1, tv_nsec: 0 }));
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    loop {
        match poll(&mut fds, timeout.as_ref()) {
            Ok(ready) => return Ok(ready > 0),
            Err(rustix::io::Errno::INTR) => continue,
            Err(problem) => return Err(problem.into()),
        }
    }
}
