//! rPDF: a small PDF viewer driven by Vim keys.

// No console window on Windows; a crash is reported in a message box instead.
#![windows_subsystem = "windows"]

mod app;
mod dialog;
mod document;
mod footer;
mod found;
mod keys;
mod layout;
mod outline;

use std::env;
use std::path::PathBuf;

use eframe::egui::ViewportBuilder;

fn main() {
    dialog::report_panics();
    let file = env::args_os().nth(1).map(PathBuf::from);
    let viewport = ViewportBuilder::default()
        .with_title("rPDF")
        .with_app_id("rPDF")
        .with_inner_size([900.0, 1000.0])
        .with_min_inner_size([320.0, 240.0]);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let started = eframe::run_native("rPDF", options, Box::new(move |cc| Ok(Box::new(app::Viewer::new(cc, file)))));
    if let Err(problem) = started {
        dialog::show_error(&format!("rPDF could not open its window: {problem}"));
    }
}
