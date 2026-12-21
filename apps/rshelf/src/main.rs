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

use crate::app::{Library, Threads};

fn main() {
    // HTTPS through rustls needs its cryptography chosen once, before any call;
    // ring, as rTasks has it, since rustls marks it old only for want of
    // post-quantum key exchange.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (config, problem) = config::load(&paths::config_file());
    viewer::run("rShelf", [1200.0, 820.0], move |cc| {
        let wake = cc.egui_ctx.clone();
        let covers = covers::spawn(paths::covers_folder(), move || wake.request_repaint());
        let setup = worker::Setup {
            api: anilist::API.to_owned(),
            user: config.anilist.user.clone(),
            bitwarden_port: config.bitwarden.port,
            token_item: config.bitwarden.anilist_item.clone(),
            anime_folder: config.vault_folder().join("03 Library").join("Anime"),
        };
        let wake = cc.egui_ctx.clone();
        let worker = worker::spawn(setup, move || wake.request_repaint());
        Box::new(Library::new(cc, &config, problem, Threads { covers, worker }))
    });
}
