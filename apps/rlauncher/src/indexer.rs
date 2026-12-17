//! Keeps the lists of apps and files fresh on a background thread.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

#[cfg(windows)]
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

use crate::config::FilesConfig;
use crate::events::{UiEvent, UiSender};
use crate::{apps, files, log};

const SECONDS_PER_MINUTE: u64 = 60;

/// Starts the indexer. It scans at once, again every `refresh_minutes`, and
/// whenever a config is sent, which also replaces the folders it scans.
pub fn spawn(config: FilesConfig, ui: UiSender) -> Sender<FilesConfig> {
    let (requests, queue) = channel();
    thread::spawn(move || run(config, &queue, &ui));
    requests
}

fn run(mut config: FilesConfig, queue: &Receiver<FilesConfig>, ui: &UiSender) {
    // Windows lists the installed apps through the shell, which needs COM.
    #[cfg(windows)]
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    loop {
        scan(&config, ui);
        let pause = Duration::from_secs(config.refresh_minutes.saturating_mul(SECONDS_PER_MINUTE));
        match queue.recv_timeout(pause) {
            Ok(requested) => config = newest(requested, queue),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Apps go out first: they are quick to list and what is launched most.
fn scan(config: &FilesConfig, ui: &UiSender) {
    match apps::installed() {
        Ok(apps) => ui.send(UiEvent::Apps(apps)),
        Err(problem) => log::warn(format!("apps not listed: {problem}")),
    }
    ui.send(UiEvent::Files(files::index(config)));
}

/// Several requests may have queued up during a scan; only the last matters.
fn newest(first: FilesConfig, queue: &Receiver<FilesConfig>) -> FilesConfig {
    queue.try_iter().last().unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::item::Item;

    fn folder_config(folder: &std::path::Path) -> FilesConfig {
        FilesConfig { folders: vec![folder.to_string_lossy().into_owned()], ..FilesConfig::default() }
    }

    fn next_files(events: &Receiver<UiEvent>) -> Vec<Item> {
        loop {
            match events.recv_timeout(Duration::from_secs(30)).expect("indexer went quiet") {
                UiEvent::Files(files) => return files,
                _ => continue,
            }
        }
    }

    #[test]
    fn only_the_last_queued_request_is_used() {
        let (requests, queue) = channel();
        let named = |name: &str| FilesConfig { folders: vec![name.to_owned()], ..FilesConfig::default() };
        requests.send(named("second")).unwrap();
        requests.send(named("third")).unwrap();
        assert_eq!(newest(named("first"), &queue).folders, ["third"]);
        assert_eq!(newest(named("alone"), &queue).folders, ["alone"]);
    }

    #[test]
    fn scans_at_start_and_again_when_given_new_folders() {
        let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(first.path().join("one.txt"), "").unwrap();
        fs::write(second.path().join("two.txt"), "").unwrap();
        let (ui, events) = UiSender::new(|| {});
        let requests = spawn(folder_config(first.path()), ui);

        let has = |files: &[Item], name: &str| files.iter().any(|file| file.title == name);
        assert!(has(&next_files(&events), "one.txt"));
        requests.send(folder_config(second.path())).unwrap();
        let rescanned = next_files(&events);
        assert!(has(&rescanned, "two.txt") && !has(&rescanned, "one.txt"));
    }
}
