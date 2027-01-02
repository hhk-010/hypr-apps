//! rLibrary: the vault's anime, manga, books, games, movies and series as a
//! grid of covers, changed with Vim keys. Anime and manga go to AniList, their
//! source, and the note follows; the others are written into their notes.

mod anilist;
mod app;
mod config;
mod covers;
mod edit;
mod footer;
mod keys;
mod menu;
mod paths;
mod status;
mod steam;
mod worker;

use std::time::Duration;

use bitwarden::secrets::Secrets;
use gpui::{AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

use crate::app::{Library, Threads};

fn main() {
    // Opened from a key or a menu, a crash would close the window without a word.
    viewer::dialog::report_panics("rLibrary");
    // HTTPS through rustls needs its cryptography chosen once, before any call;
    // ring, as rTasks has it, since rustls marks it old only for want of
    // post-quantum key exchange.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (config, problem) = config::load(&paths::config_file());
    // One wake-up waiting is enough: the window takes every reply when it wakes.
    let (wake, woken) = async_channel::bounded::<()>(1);
    let cover_wake = wake.clone();
    let covers = covers::spawn(paths::covers_folder(), move || _ = cover_wake.try_send(()));
    let setup = worker::Setup {
        api: anilist::API.to_owned(),
        user: config.anilist.user.clone(),
        secrets: Secrets::default(),
        token_name: config.bitwarden.anilist_item.clone(),
        library: config.vault_folder().join("02 Library"),
        steam_script: config.vault_folder().join(steam::SCRIPT),
    };
    let (requests, replies, thread) = worker::spawn(setup, move || _ = wake.try_send(()));
    let threads = Threads { covers, worker: (requests, replies), woken };
    gpui::Application::with_platform(gpui_platform_linux::current_platform(false)).run(move |cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1200.0), px(820.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("rLibrary".into()), ..Default::default() }),
            // The dotfiles' popup() and window rules find the window by this.
            app_id: Some("rLibrary".to_owned()),
            window_min_size: Some(size(px(320.0), px(240.0))),
            ..Default::default()
        };
        let opening =
            cx.open_window(options, move |window, cx| cx.new(|cx| Library::new(window, cx, &config, problem, threads)));
        cx.spawn(async move |cx| {
            if let Err(problem) = opening.await {
                viewer::dialog::show_error("rLibrary", &format!("rLibrary could not open its window: {problem}"));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    // The window is gone, and with it the worker's channel. A change still on
    // its way to AniList (`q` pressed right after `+`) is waited for, so it
    // reaches AniList and its note rather than dying with the process.
    worker::finish(thread, Duration::from_secs(10));
}
