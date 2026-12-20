//! rView: a small viewer for pictures and videos driven by Vim keys.

// No console window on Windows; a crash is reported in a message box instead.
#![windows_subsystem = "windows"]

mod app;
mod folder;
mod footer;
mod keys;
mod loader;
mod picture;
mod video;
mod view;

use std::env;
use std::path::PathBuf;

fn main() {
    let file = env::args_os().nth(1).map(PathBuf::from);
    viewer::run("rView", [1100.0, 800.0], move |cc| Box::new(app::Viewer::new(cc, file)));
}
