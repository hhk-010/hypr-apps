//! rShelf: the vault's anime, books, games and movies as a grid of covers,
//! changed with Vim keys. Books, games and movies are written into their
//! notes; anime go to AniList, their source, and the note follows.

mod anilist;
mod app;
mod config;
mod covers;
mod edit;
mod footer;
mod frontmatter;
mod keys;
mod paths;
mod record;
mod shelf;
mod worker;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use bitwarden::secrets::Secrets;

use crate::app::{Library, Threads};

fn main() {
    // HTTPS through rustls needs its cryptography chosen once, before any call;
    // ring, as rTasks has it, since rustls marks it old only for want of
    // post-quantum key exchange.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (config, problem) = config::load(&paths::config_file());
    let worker_thread = Rc::new(Cell::new(None));
    let started = worker_thread.clone();
    viewer::run("rShelf", [1200.0, 820.0], move |cc| {
        let wake = cc.egui_ctx.clone();
        let covers = covers::spawn(paths::covers_folder(), move || wake.request_repaint());
        let setup = worker::Setup {
            api: anilist::API.to_owned(),
            user: config.anilist.user.clone(),
            secrets: Secrets::default(),
            token_name: config.bitwarden.anilist_item.clone(),
            anime_folder: config.vault_folder().join("03 Library").join("Anime"),
        };
        let wake = cc.egui_ctx.clone();
        let (requests, replies, thread) = worker::spawn(setup, move || wake.request_repaint());
        started.set(Some(thread));
        Box::new(Library::new(cc, &config, problem, Threads { covers, worker: (requests, replies) }))
    });
    // The window is gone, and with it the worker's channel. A change still on
    // its way to AniList (`q` pressed right after `+`) is waited for, so it
    // reaches AniList and its note rather than dying with the process.
    if let Some(thread) = worker_thread.take() {
        worker::finish(thread, Duration::from_secs(10));
    }
}
