//! Listens for clipboard changes and records each one in the history.

use std::sync::{Arc, Mutex};
use std::thread;

use anyhow::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::DataExchange::AddClipboardFormatListener;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, KillTimer, MSG, SetTimer, WM_CLIPBOARDUPDATE, WM_TIMER,
};

use super::system;
use crate::clipboard::store::{self, ClipboardStore, Limits};
use crate::events::{UiEvent, UiSender};
use crate::{log, win};

const SETTLE_TIMER: usize = 1;
/// How long the clipboard must stay unchanged before it is read.
///
/// Many programs copy in two steps: they announce the data, then hand it
/// over. Reading in between makes the second step fail, and the program
/// reports that it could not copy. Waiting also means a burst of changes is
/// recorded once, as its final state.
const SETTLE_MILLISECONDS: u32 = 150;

/// Starts the watcher thread, which runs until the process ends.
pub fn spawn(store: Arc<Mutex<ClipboardStore>>, ui: UiSender) {
    thread::spawn(move || watch(&store, &ui));
}

fn watch(store: &Mutex<ClipboardStore>, ui: &UiSender) {
    let window = match listening_window() {
        Ok(window) => window,
        Err(problem) => return log::warn(format!("clipboard history is off, cannot listen: {problem}")),
    };
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        match message.message {
            WM_CLIPBOARDUPDATE => restart_settle_timer(window),
            WM_TIMER if message.wParam.0 == SETTLE_TIMER => {
                stop_settle_timer(window);
                record_current(store, ui);
            }
            _ => unsafe {
                DispatchMessageW(&message);
            },
        }
    }
}

fn listening_window() -> windows::core::Result<HWND> {
    let window = win::create_message_window("rLauncherClipboardWatcher")?;
    unsafe { AddClipboardFormatListener(window) }?;
    Ok(window)
}

/// Setting a timer that is already running starts its wait over.
fn restart_settle_timer(window: HWND) {
    unsafe {
        SetTimer(Some(window), SETTLE_TIMER, SETTLE_MILLISECONDS, None);
    }
}

fn stop_settle_timer(window: HWND) {
    unsafe {
        let _ = KillTimer(Some(window), SETTLE_TIMER);
    }
}

fn record_current(store: &Mutex<ClipboardStore>, ui: &UiSender) {
    let limits = store.lock().unwrap().limits().clone();
    if !limits.enabled {
        return;
    }
    match record(store, &limits) {
        Ok(true) => ui.send(UiEvent::ClipboardChanged),
        Ok(false) => {}
        Err(problem) => log::warn(format!("clipboard copy not recorded: {problem}")),
    }
}

/// Lifts the entry rLauncher itself put back from the history, or stores
/// what another program copied. True when the history changed.
fn record(store: &Mutex<ClipboardStore>, limits: &Limits) -> Result<bool> {
    if let Some(id) = system::history_entry()? {
        return store.lock().unwrap().bring_entry_to_top(id);
    }
    system::read(limits)?.map_or(Ok(false), |captured| store::record(store, &captured))
}
