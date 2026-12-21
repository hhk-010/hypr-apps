//! rTasks: Todoist in one window, driven by the keys of the Todoist panel and
//! the viewers. `rTasks` opens the lists and their tasks; `rTasks --add` opens
//! only a line for one new task, and closes once it is added.

// No console window on Windows; a crash is reported in a message box instead.
#![windows_subsystem = "windows"]

mod app;
mod bitwarden;
mod board;
mod cache;
mod config;
#[cfg(test)]
mod fake_server;
mod footer;
mod keys;
mod paths;
mod todoist;
mod worker;

use std::env;

use eframe::egui::ViewportBuilder;

use crate::app::{App, Mode};
use crate::board::Board;
use crate::worker::Setup;

/// The add window's own app id, so a window rule can float it apart from the
/// main window, which is `rTasks`.
const ADD_APP_ID: &str = "rTasks-add";

fn main() {
    // HTTPS through rustls needs its cryptography chosen once, before any call.
    // rustls marks ring's provider as old for lacking post-quantum key exchange;
    // the provider that has it, aws-lc-rs, would need CMake and NASM to build on Windows.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mode = if env::args().skip(1).any(|argument| argument == "--add") { Mode::AddOnly } else { Mode::Full };
    let (config, config_problem) = config::load(&paths::config_file());
    let board = match mode {
        Mode::Full => cache::load(&paths::cache_file())
            .map(|snapshot| snapshot.into_board(&config.lists.hidden_projects))
            .unwrap_or_default(),
        Mode::AddOnly => Board::default(),
    };
    let setup = Setup {
        api: todoist::API.to_owned(),
        bitwarden_port: config.bitwarden.port,
        bitwarden_item: config.bitwarden.item.clone(),
        cache: paths::cache_file(),
    };
    let start = move |cc: &eframe::CreationContext<'_>| -> Box<dyn eframe::App> {
        let wake = cc.egui_ctx.clone();
        let worker = worker::spawn(setup, move || wake.request_repaint());
        Box::new(App::new(cc, mode, config, config_problem, board, worker))
    };
    match mode {
        Mode::Full => viewer::run("rTasks", [900.0, 700.0], start),
        Mode::AddOnly => run_add_window(start),
    }
}

/// The add window: one line, under the main window's name in its title.
fn run_add_window(start: impl FnOnce(&eframe::CreationContext<'_>) -> Box<dyn eframe::App> + 'static) {
    viewer::dialog::report_panics("rTasks");
    let viewport = ViewportBuilder::default()
        .with_title("New task — rTasks")
        .with_app_id(ADD_APP_ID)
        .with_inner_size([640.0, 130.0])
        .with_min_inner_size([320.0, 100.0]);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    if let Err(problem) = eframe::run_native("rTasks", options, Box::new(move |cc| Ok(start(cc)))) {
        viewer::dialog::show_error("rTasks", &format!("rTasks could not open its window: {problem}"));
    }
}
