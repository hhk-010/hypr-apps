//! rLauncher: a small keyboard launcher for apps, files in chosen folders, and
//! clipboard history.

mod accounts;
mod apps;
mod battery;
mod calculator;
mod clipboard;
mod command_files;
mod config;
mod events;
mod files;
mod hotkey;
mod icons;
mod indexer;
mod item;
mod keywords;
mod log;
mod paths;
mod search;
mod shell;
mod startup;
mod system;
mod system_theme;
mod ui;
mod usage;
mod web;
mod window;

use std::env;

use eframe::egui::ViewportBuilder;

use config::LoadedConfig;
use events::Mode;
use hotkey::Remote;

/// What the command line asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    /// Open the window in this mode, starting rLauncher if it is not running.
    Show(Mode),
    /// Start without opening the window, as at sign-in.
    Background,
    Quit,
}

impl Request {
    /// No argument means the launcher, so starting rLauncher by hand shows
    /// something. An argument rLauncher does not know is treated the same.
    fn parse(arguments: impl IntoIterator<Item = String>) -> Self {
        match arguments.into_iter().next().as_deref() {
            Some("--clipboard") => Self::Show(Mode::Clipboard),
            Some(startup::BACKGROUND_FLAG) => Self::Background,
            Some("--quit") => Self::Quit,
            _ => Self::Show(Mode::Launcher),
        }
    }

    /// What an rLauncher that is already running should do about it.
    fn for_running_instance(self) -> Option<Remote> {
        match self {
            Self::Show(mode) => Some(Remote::Toggle(mode)),
            Self::Background => None,
            Self::Quit => Some(Remote::Quit),
        }
    }

    fn first_mode(self) -> Option<Mode> {
        match self {
            Self::Show(mode) => Some(mode),
            Self::Background | Self::Quit => None,
        }
    }
}

fn main() {
    log::record_panics();
    let request = Request::parse(env::args().skip(1));
    if hotkey::is_running() {
        request.for_running_instance().map(hotkey::send_to_running_instance);
        return;
    }
    if request == Request::Quit {
        return;
    }
    // Todoist's HTTPS needs rustls' cryptography chosen once, before any call.
    // rustls marks ring's provider as old for lacking post-quantum key exchange;
    // it was chosen over the provider that has it, aws-lc-rs, because that one
    // needed CMake and NASM on Windows, where rLauncher ran until December 2026.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let loaded = config::load_or_create(&paths::config_file());
    if let Err(problem) = run(loaded, request.first_mode()) {
        log::warn(format!("window could not start: {problem}"));
    }
}

/// Creates the window and runs until rLauncher quits. Hyprland hides it from
/// the start by a window rule, which matches the app id. A Wayland window that
/// cannot be resized is held at its first size, so it stays resizable;
/// Hyprland floats it, so no one drags its edges.
fn run(loaded: LoadedConfig, first_mode: Option<Mode>) -> eframe::Result {
    let window = &loaded.config.window;
    let viewport = ViewportBuilder::default()
        .with_title("rLauncher")
        .with_inner_size([window.width, window.height])
        .with_decorations(false)
        .with_resizable(true)
        .with_app_id(window::APP_ID)
        .with_taskbar(false)
        .with_always_on_top()
        .with_visible(false);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        "rLauncher",
        options,
        Box::new(move |cc| Ok(Box::new(ui::RLauncherApp::new(cc, loaded, first_mode)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Request {
        Request::parse(arguments.iter().map(|argument| (*argument).to_owned()))
    }

    #[test]
    fn arguments_choose_what_to_do() {
        assert_eq!(parse(&[]), Request::Show(Mode::Launcher));
        assert_eq!(parse(&["--launcher"]), Request::Show(Mode::Launcher));
        assert_eq!(parse(&["--clipboard"]), Request::Show(Mode::Clipboard));
        assert_eq!(parse(&["--background"]), Request::Background);
        assert_eq!(parse(&["--quit", "--clipboard"]), Request::Quit);
        assert_eq!(parse(&["--nonsense"]), Request::Show(Mode::Launcher));
    }

    #[test]
    fn a_running_instance_is_told_only_what_concerns_it() {
        assert_eq!(Request::Show(Mode::Clipboard).for_running_instance(), Some(Remote::Toggle(Mode::Clipboard)));
        assert_eq!(Request::Quit.for_running_instance(), Some(Remote::Quit));
        assert_eq!(Request::Background.for_running_instance(), None);
    }

    #[test]
    fn only_a_show_request_opens_the_window_at_start() {
        assert_eq!(Request::Show(Mode::Launcher).first_mode(), Some(Mode::Launcher));
        assert_eq!(Request::Background.first_mode(), None);
        assert_eq!(Request::Quit.first_mode(), None);
    }
}
