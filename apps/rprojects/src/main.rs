//! rProjects: every project and its git state in one popup. `rProjects` opens
//! the list: each git repository tmux-sessionizer would offer, with its
//! branch, uncommitted changes, unpushed commits, how far it is behind, and
//! its Claude Code sessions from rAgents. Enter opens a project in tmux as
//! `tmux-project open` does. `rProjects --status` prints the JSON the bar's
//! repos.py printed, for repos.luau.

#[cfg(target_os = "linux")]
mod agents;
#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod board;
#[cfg(target_os = "linux")]
mod config;
#[cfg(target_os = "linux")]
mod footer;
#[cfg(target_os = "linux")]
mod git;
#[cfg(target_os = "linux")]
mod keys;
#[cfg(target_os = "linux")]
mod open;
#[cfg(target_os = "linux")]
mod paths;
#[cfg(target_os = "linux")]
mod pool;
#[cfg(target_os = "linux")]
mod projects;
#[cfg(target_os = "linux")]
mod status;

use std::process::ExitCode;

/// The workspace still builds for Windows, for the older apps, so rProjects
/// builds there too, as this.
#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("rProjects runs on Linux only.");
    ExitCode::FAILURE
}

#[cfg(target_os = "linux")]
const USAGE: &str = "rProjects: every project and its git state.

  rProjects            the popup that lists the projects
  rProjects --status   prints each project's branch and counts as JSON, as the
                       bar's repos.py did, and exits
";

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => window(),
        Some("--status") => return status(),
        Some("--help" | "-h") => print!("{USAGE}"),
        Some(other) => {
            eprint!("rProjects: unknown option {other}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

/// Reads every project at once and prints the JSON. Nothing is fetched, as
/// repos.py fetched nothing.
#[cfg(target_os = "linux")]
fn status() -> ExitCode {
    let (config, problem) = config::load(&paths::config_file());
    if let Some(problem) = problem {
        eprintln!("rProjects: {problem}");
    }
    let found = projects::find(&config.projects.root_folders(), config.projects.depth);
    let timeout = std::time::Duration::from_secs(config.git.read_timeout_seconds.max(1));
    let read = pool::read_all(found, config.git.thread_count(), timeout);
    println!("{}", status::json(&read));
    ExitCode::SUCCESS
}

#[cfg(target_os = "linux")]
fn window() {
    use gpui::{AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

    // A popup has no console, so a crash would close it without a word.
    viewer::dialog::report_panics("rProjects");
    // A start while a copy runs is that copy's to show (the app menu, the
    // launcher, a key that misses the popup): the running copy shows its
    // window and reads the projects again. The socket is held until the
    // window is gone.
    let (_resident, shows) = match resident::popup::take_over(&paths::socket(), b"show", 16, resident::popup::show) {
        resident::popup::Start::HandedOver => return,
        resident::popup::Start::Running(resident, shows) => (Some(resident), Some(shows)),
        resident::popup::Start::Alone => (None, None),
    };
    let (config, problem) = config::load(&paths::config_file());
    // One wake-up waiting is enough: the window takes every reply when it wakes.
    let (wake, woken) = async_channel::bounded(1);
    let (pool, replies) = pool::Pool::spawn(pool::Setup::of(&config), move || _ = wake.try_send(()));
    let threads = app::Threads { pool, replies, woken };
    gpui::Application::with_platform(gpui_platform_linux::current_platform(false)).run(move |cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(900.0), px(620.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("rProjects".into()), ..Default::default() }),
            // The dotfiles' popup() and window rules find the window by this.
            app_id: Some("rProjects".to_owned()),
            window_min_size: Some(size(px(380.0), px(240.0))),
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            cx.new(|cx| app::ProjectsWindow::new(window, cx, (config, problem), threads, shows))
        });
        cx.spawn(async move |cx| {
            if let Err(problem) = opening.await {
                viewer::dialog::show_error("rProjects", &format!("rProjects could not open its window: {problem}"));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
