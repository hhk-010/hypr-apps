//! A plain text log. rLauncher has no console, so problems that do not belong in
//! front of the user are written here instead.

use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::paths;

/// The log starts over once it grows past this, so it never needs tending.
const MAX_LOG_BYTES: u64 = 512 * 1024;

pub fn warn(message: impl Display) {
    // Unit tests cause problems on purpose, which are not the user's to read.
    if cfg!(test) {
        eprintln!("{message}");
        return;
    }
    let file = paths::log_file();
    if let Some(folder) = file.parent() {
        let _ = fs::create_dir_all(folder);
    }
    let is_full = fs::metadata(&file).is_ok_and(|metadata| metadata.len() > MAX_LOG_BYTES);
    let opened = OpenOptions::new().create(true).append(!is_full).write(true).truncate(is_full).open(&file);
    if let Ok(mut log) = opened {
        let _ = writeln!(log, "{} {message}", unix_seconds());
    }
}

pub fn unix_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0)
}

/// Sends panics to the log; without a console they would vanish.
pub fn record_panics() {
    std::panic::set_hook(Box::new(|panic| warn(format!("panic: {panic}"))));
}
