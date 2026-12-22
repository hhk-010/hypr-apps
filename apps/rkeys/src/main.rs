//! rKeys: a searchable sheet of every key on this desktop. Hyprland's binds
//! under the headings of the bind files, the leader's key sequences submap by
//! submap, and tmux's noted binds, with Vim keys and `/` to search them all.
//! It replaces the Noctalia keybinds plugin and `hypr-keybind-index`'s list.

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod config;
#[cfg(target_os = "linux")]
mod footer;
#[cfg(target_os = "linux")]
mod hypr;
#[cfg(target_os = "linux")]
mod keys;
#[cfg(target_os = "linux")]
mod loader;
#[cfg(target_os = "linux")]
mod merge;
#[cfg(target_os = "linux")]
mod paths;
#[cfg(target_os = "linux")]
mod sheet;
#[cfg(target_os = "linux")]
mod tmux;

/// The workspace still builds for Windows, for the older apps, so rKeys
/// builds there too, as this.
#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("rKeys runs on Linux only.");
    std::process::ExitCode::FAILURE
}

#[cfg(target_os = "linux")]
const USAGE: &str = "rKeys: a searchable sheet of every key.

  rKeys           the sheet: Hyprland's binds, the leader keys and tmux's
  rKeys --help    this text

The config is ~/.config/rKeys/config.toml, or config.toml in $RKEYS_HOME.
";

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    use gpui::{AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

    if let Some(argument) = std::env::args().nth(1) {
        let help = argument == "--help" || argument == "-h";
        if help {
            print!("{USAGE}");
        } else {
            eprint!("rKeys: no such flag: {argument}\n\n{USAGE}");
        }
        return if help { std::process::ExitCode::SUCCESS } else { std::process::ExitCode::FAILURE };
    }
    // Started from a key, with no terminal, a crash would close the window without a word.
    viewer::dialog::report_panics("rKeys");
    // A start while a copy runs is that copy's to show (the app menu, the
    // launcher), so one window keeps the app id the dotfiles' popup() toggles.
    // The socket is held until the window is gone.
    let (_resident, shows) = match resident::popup::take_over(&paths::socket(), b"show", 16, resident::popup::show) {
        resident::popup::Start::HandedOver => return std::process::ExitCode::SUCCESS,
        resident::popup::Start::Running(resident, shows) => (Some(resident), Some(shows)),
        resident::popup::Start::Alone => (None, None),
    };
    let (config, problem) = config::load(&paths::config_file());
    let home = paths::home();
    let expand = |files: &[String]| files.iter().map(|file| settings::expand_in(file, &home)).collect();
    let sources = loader::Sources {
        places: config.places.clone(),
        hyprland: hyprland::Hyprland::connect().ok(),
        hypr_files: expand(&config.hyprland.files),
        tmux_files: expand(&config.tmux.files),
        tmux: config.tmux.program.clone(),
    };
    // One wake-up waiting is enough: the window takes every sheet when it wakes.
    let (wake, woken) = async_channel::bounded(1);
    let (requests, sheets) = loader::spawn(sources, move || _ = wake.try_send(()));
    let loader = app::Loader { requests, sheets, woken, shows };
    gpui::Application::with_platform(gpui_platform_linux::current_platform(false)).run(move |cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1000.0), px(680.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("rKeys".into()), ..Default::default() }),
            // The dotfiles' popup() finds the window by this.
            app_id: Some("rKeys".to_owned()),
            window_min_size: Some(size(px(420.0), px(240.0))),
            ..Default::default()
        };
        let opening =
            cx.open_window(options, move |window, cx| cx.new(|cx| app::KeySheet::new(window, cx, loader, problem)));
        cx.spawn(async move |cx| {
            if let Err(problem) = opening.await {
                viewer::dialog::show_error("rKeys", &format!("rKeys could not open its window: {problem}"));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    std::process::ExitCode::SUCCESS
}
