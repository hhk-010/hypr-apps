//! rServers: the media stack and the servers in one popup. `rServers` opens
//! the window, a row per server with its state and the download stack's work
//! under it; `rServers --status` prints the one line of JSON the bar's server
//! icons read, the line the dotfiles' servers.py printed. One copy of the
//! window runs per home: starting it again shows the running one.

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod ask;
#[cfg(target_os = "linux")]
mod board;
#[cfg(target_os = "linux")]
mod config;
#[cfg(target_os = "linux")]
mod footer;
#[cfg(target_os = "linux")]
mod jobs;
#[cfg(target_os = "linux")]
mod keys;
#[cfg(target_os = "linux")]
mod open;
#[cfg(target_os = "linux")]
mod paths;
#[cfg(target_os = "linux")]
mod servers;
#[cfg(target_os = "linux")]
mod status;
#[cfg(all(test, target_os = "linux"))]
mod testing;
#[cfg(target_os = "linux")]
mod worker;

use std::process::ExitCode;

/// The workspace still builds for Windows, for the older apps, so rServers
/// builds there too, as this.
#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("rServers runs on Linux only.");
    ExitCode::FAILURE
}

#[cfg(target_os = "linux")]
const USAGE: &str = "rServers: the media stack and the servers in one popup.

  rServers            the popup: every server's state, the downloads and the queues
  rServers --status   prints the servers' state as one line of JSON, for the bar
";

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    use std::io::Write;

    let argument = std::env::args().nth(1);
    match argument.as_deref() {
        None => popup(),
        Some("--status") => {
            // The bar reads only stdout; this says why it shows the defaults.
            let (config, problem) = config::load(&paths::config_file());
            if let Some(problem) = problem {
                eprintln!("rServers: {problem}");
            }
            let places = servers::Places::of(&config, &paths::home());
            let line = status::line(&servers::ask(&places, servers::Detail::Line));
            let mut stdout = std::io::stdout().lock();
            if writeln!(stdout, "{line}").and_then(|()| stdout.flush()).is_err() {
                return ExitCode::FAILURE;
            }
        }
        Some("--help" | "-h") => print!("{USAGE}"),
        Some(other) => {
            eprint!("rServers: unknown option {other}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

#[cfg(target_os = "linux")]
fn popup() {
    use std::time::Duration;

    use gpui::{AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

    // Without a console a crash would close the window without a word.
    viewer::dialog::report_panics("rServers");
    // A start while a copy runs is that copy's to show (a click on the bar's
    // server icons, the app menu): the running copy shows its window and asks
    // every server again.
    let (resident, shown) = match resident::popup::take_over(&paths::socket(), b"show", 16, resident::popup::show) {
        resident::popup::Start::HandedOver => return,
        resident::popup::Start::Running(resident, shown) => (Some(resident), Some(shown)),
        resident::popup::Start::Alone => (None, None),
    };
    let config = config::load(&paths::config_file());
    let home = paths::home();
    let places = servers::Places::of(&config.0, &home);
    let every = Duration::from_secs(config.0.asking.every_seconds.max(1));
    // One wake-up waiting is enough: the window takes every reply when it wakes.
    let (wake, woken) = async_channel::bounded(1);
    let worker = worker::Worker::spawn(places, every, paths::job_lock(), move || _ = wake.try_send(()));
    let commands = worker.commands();
    gpui::Application::with_platform(gpui_platform_linux::current_platform(false)).run(move |cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(760.0), px(640.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("rServers".into()), ..Default::default() }),
            app_id: Some("rServers".to_owned()),
            window_min_size: Some(size(px(360.0), px(240.0))),
            ..Default::default()
        };
        let threads = app::Threads { worker, woken, shown };
        let opening = cx.open_window(options, move |window, cx| {
            cx.new(|cx| app::ServerWindow::new(window, cx, config, home, threads))
        });
        cx.spawn(async move |cx| {
            if let Err(problem) = opening.await {
                viewer::dialog::show_error("rServers", &format!("rServers could not open its window: {problem}"));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    // The window is gone. A command still running (q pressed during
    // media-stack start or check) is waited for, so it is not cut off; the
    // socket goes first, so a start meanwhile opens a new window.
    drop(resident);
    commands.wait();
}
