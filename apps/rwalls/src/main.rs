//! rWalls: the wallpaper picker. The pictures in the wallpaper folder and
//! Wallhaven's search, as a grid with Vim keys; the one picked is cropped to
//! the focused monitor's size, as the Noctalia plugin did, and Noctalia shows
//! it. `rWalls --set <file>` does the same for one file, with no window.

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod config;
#[cfg(target_os = "linux")]
mod crop;
#[cfg(target_os = "linux")]
mod footer;
#[cfg(target_os = "linux")]
mod grid;
#[cfg(target_os = "linux")]
mod keys;
#[cfg(target_os = "linux")]
mod local;
#[cfg(target_os = "linux")]
mod monitor;
#[cfg(target_os = "linux")]
mod noctalia;
#[cfg(target_os = "linux")]
mod paths;
#[cfg(all(test, target_os = "linux"))]
mod testing;
#[cfg(target_os = "linux")]
mod thumbs;
#[cfg(target_os = "linux")]
mod wallhaven;
#[cfg(target_os = "linux")]
mod worker;

use std::process::ExitCode;

/// The workspace still builds for Windows, for the older apps, so rWalls
/// builds there too, as this.
#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("rWalls runs on Linux only.");
    ExitCode::FAILURE
}

#[cfg(target_os = "linux")]
const USAGE: &str = "rWalls: the wallpaper picker.

  rWalls               the wallpaper folder's pictures, Tab for Wallhaven's
  rWalls --wallhaven   opens on Wallhaven's search
  rWalls --set <file>  crops the picture to the focused monitor and sets it there
  rWalls --help        this
";

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    // Without a terminal a crash would close the window without a word.
    viewer::dialog::report_panics("rWalls");
    // HTTPS through rustls needs its cryptography chosen once, before any
    // call; ring, as rTasks explains.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.first().map(String::as_str) {
        None => window(app::Tab::Local),
        Some("--wallhaven") => window(app::Tab::Wallhaven),
        Some("--set") if arguments.len() == 2 => set(std::path::Path::new(&arguments[1])),
        Some("--help" | "-h") => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(_) => {
            eprint!("{USAGE}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(target_os = "linux")]
fn setup(config: &config::Config) -> worker::Setup {
    worker::Setup {
        address: config.wallhaven.address.clone(),
        api_key: config.wallhaven.api_key.trim().to_owned(),
        folder: paths::expand(&config.folders.wallpapers),
        full: paths::full_pictures(&paths::cache_folder()),
        noctalia: noctalia::Noctalia::default(),
        monitors: Box::new(monitor::read),
    }
}

/// `--set`: the crop Enter makes, for a script or a key of its own.
#[cfg(target_os = "linux")]
fn set(file: &std::path::Path) -> ExitCode {
    let (config, problem) = config::load(&paths::config_file());
    if let Some(problem) = problem {
        eprintln!("rWalls: {problem}");
    }
    let monitors = match monitor::read() {
        Ok(monitors) => monitors,
        Err(problem) => {
            eprintln!("rWalls: {problem}");
            return ExitCode::FAILURE;
        }
    };
    let names: Vec<String> = monitors.iter().map(|monitor| monitor.name.clone()).collect();
    let worker = worker::spawn(setup(&config), || {});
    // Absolute, so the path printed and the one Noctalia keeps hold from anywhere.
    let picked = worker::Picked::File(std::fs::canonicalize(file).unwrap_or_else(|_| file.to_owned()));
    let fit = Some((crop::Crop::default(), monitors[0].clone()));
    let _ = worker.jobs.send(worker::Job::Apply { picked, fit, monitors: names });
    loop {
        match worker.replies.recv() {
            Ok(worker::Reply::Applied(Ok(applied))) => {
                println!("{}", applied.path.display());
                return ExitCode::SUCCESS;
            }
            Ok(worker::Reply::Applied(Err(problem))) => {
                eprintln!("rWalls: {problem}");
                return ExitCode::FAILURE;
            }
            Ok(_) => {}
            Err(_) => return ExitCode::FAILURE,
        }
    }
}

#[cfg(target_os = "linux")]
fn window(tab: app::Tab) -> ExitCode {
    use gpui::{AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

    // A start while a copy runs is that copy's to show (the app menu, the
    // launcher), on the tab this start would have opened. The socket is held
    // until the window is gone.
    let (_resident, shows) = match resident::popup::take_over(&paths::socket(), tab.word(), 32, app::Tab::asked) {
        resident::popup::Start::HandedOver => return ExitCode::SUCCESS,
        resident::popup::Start::Running(resident, shows) => {
            // Pictures left by a preview that never closed, such as a crash.
            // Only the running copy clears them: `--set`, or a copy running
            // alone beside it, must not take its download.
            let _ = std::fs::remove_dir_all(paths::full_pictures(&paths::cache_folder()));
            (Some(resident), Some(shows))
        }
        resident::popup::Start::Alone => (None, None),
    };
    let (config, config_problem) = config::load(&paths::config_file());
    let folder = paths::expand(&config.folders.wallpapers);
    // One wake-up waiting is enough: the window takes every reply when it wakes.
    let (wake, woken) = async_channel::bounded::<()>(1);
    let thumbnail_wake = wake.clone();
    let worker = worker::spawn(setup(&config), move || _ = wake.try_send(()));
    let (thumbnails, thumbnail_replies) =
        thumbs::spawn(paths::thumbnails(&paths::cache_folder()), move || _ = thumbnail_wake.try_send(()));
    let threads = app::Threads {
        requests: worker.requests,
        jobs: worker.jobs,
        replies: worker.replies,
        thumbnails,
        thumbnail_replies,
        woken,
        shows,
    };
    gpui::Application::with_platform(gpui_platform_linux::current_platform(false)).run(move |cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1200.0), px(800.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("rWalls".into()), ..Default::default() }),
            app_id: Some("rWalls".to_owned()),
            window_min_size: Some(size(px(360.0), px(280.0))),
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            cx.new(|cx| app::WallWindow::new(window, cx, (config, config_problem), folder, threads, tab))
        });
        cx.spawn(async move |cx| {
            if let Err(problem) = opening.await {
                viewer::dialog::show_error("rWalls", &format!("rWalls could not open its window: {problem}"));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    ExitCode::SUCCESS
}
