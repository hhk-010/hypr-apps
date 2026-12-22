//! rTasks: Todoist in one window, driven by the keys of the Todoist panel and
//! the viewers. `rTasks` opens the lists and their tasks; `rTasks --add` opens
//! only a line for one new task, and closes once it is added.

// No console window on Windows; a crash is reported in a message box instead.
#![windows_subsystem = "windows"]

mod app;
mod board;
mod cache;
mod changes;
mod config;
mod footer;
mod instance;
mod keys;
mod paths;
mod worker;

use std::env;
use std::rc::Rc;
use std::time::Duration;

use gpui::{AppContext, Bounds, Platform, TitlebarOptions, WindowBounds, WindowOptions, px, size};

use crate::app::{Mode, TaskWindow, Worker};
use crate::board::Board;
use crate::worker::Setup;

/// The add window's own app id, so a window rule can float it apart from the
/// main window, which is `rTasks`.
const ADD_APP_ID: &str = "rTasks-add";
/// The longest quitting waits for changes still being sent, which may first
/// have to read the token from Bitwarden.
const FINISH_LIMIT: Duration = Duration::from_secs(10);

fn main() {
    // Without a console a crash would close the window without a word.
    viewer::dialog::report_panics("rTasks");
    // HTTPS through rustls needs its cryptography chosen once, before any call.
    // rustls marks ring's provider as old for lacking post-quantum key exchange;
    // the provider that has it, aws-lc-rs, would need CMake and NASM to build on Windows.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let arguments: Vec<String> = env::args().skip(1).collect();
    let mode = if arguments.iter().any(|argument| argument == "--add") { Mode::AddOnly } else { Mode::Full };
    // `--task <id>`, as rLauncher's todo keyword opens a task.
    let wanted_task =
        arguments.iter().position(|argument| argument == "--task").and_then(|at| arguments.get(at + 1)).cloned();
    // A start while a copy runs is that copy's to show (Linux).
    #[cfg(target_os = "linux")]
    let (resident, calls) = match mode {
        Mode::Full => {
            let call = wanted_task.clone().map_or(instance::Call::Show, instance::Call::Task);
            match instance::take_over(&paths::socket(), &call) {
                instance::Start::HandedOver => return,
                instance::Start::Running(resident, calls) => (Some(resident), Some(calls)),
                instance::Start::Alone => (None, None),
            }
        }
        Mode::AddOnly => (None, None),
    };
    #[cfg(not(target_os = "linux"))]
    let calls = None;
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
    // One wake-up waiting is enough: the window takes every reply when it wakes.
    let (wake, woken) = async_channel::bounded(1);
    let (requests, replies, finish) = worker::spawn(setup, move || _ = wake.try_send(()));
    let worker = Worker { requests, replies, woken };
    let (title, app_id, [width, height], [least_width, least_height]) = match mode {
        Mode::Full => ("rTasks", "rTasks", [900.0, 700.0], [320.0, 240.0]),
        // The add window: one line, under the main window's name in its title.
        Mode::AddOnly => ("New task — rTasks", ADD_APP_ID, [640.0, 130.0], [320.0, 100.0]),
    };
    gpui::Application::with_platform(platform()).run(move |cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(width), px(height)), cx))),
            titlebar: Some(TitlebarOptions { title: Some(title.into()), ..Default::default() }),
            app_id: Some(app_id.to_owned()),
            window_min_size: Some(size(px(least_width), px(least_height))),
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            cx.new(|cx| {
                TaskWindow::new(window, cx, mode, (config, config_problem), board, worker, (wanted_task, calls))
            })
        });
        cx.spawn(async move |cx| {
            if let Err(problem) = opening.await {
                viewer::dialog::show_error("rTasks", &format!("rTasks could not open its window: {problem}"));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    // The window is gone, the thread is not: a tick, a label or a new task
    // sent just before quitting is still on its way to Todoist. The socket
    // goes first, so a start meanwhile opens a window of its own rather than
    // handing over to this one, which has none.
    #[cfg(target_os = "linux")]
    drop(resident);
    finish.wait(FINISH_LIMIT);
}

/// This system's GPUI platform: Wayland on Linux, Direct3D 11 on Windows.
#[cfg(target_os = "linux")]
fn platform() -> Rc<dyn Platform> {
    gpui_platform_linux::current_platform(false)
}

#[cfg(windows)]
fn platform() -> Rc<dyn Platform> {
    match gpui_platform_windows::WindowsPlatform::new(false) {
        Ok(platform) => Rc::new(platform),
        Err(problem) => {
            viewer::dialog::show_error("rTasks", &format!("rTasks could not start its window: {problem}"));
            std::process::exit(1);
        }
    }
}
