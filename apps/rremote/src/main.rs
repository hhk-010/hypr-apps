//! rRemote: this PC on your phone. It serves one page, which the phone keeps
//! on its home screen, with Claude Code's sessions and limits and the servers
//! with their downloads, and tells the phone when a session waits or a download
//! finishes. It shows the Obsidian vault as well, and logs habits and money in
//! it. It listens on 127.0.0.1 only; Tailscale Serve brings
//! the phone's requests there, and `access` lets in nobody but this PC's owner.

mod access;
mod bases;
mod config;
mod devices;
mod drawn;
mod feed;
mod keeper;
mod markdown;
mod news;
mod notify;
mod paths;
mod pc;
mod push;
mod server;
mod switches;
mod vault;

use std::process::ExitCode;
use std::sync::Arc;

const USAGE: &str = "rRemote: this PC on your phone, over Tailscale.

  rRemote    serves the page on 127.0.0.1 until it is stopped

rremote.service runs it, and `tailscale serve --bg 7710` lets your phone in.
";

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => serve(),
        Some("--help" | "-h") => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprint!("rRemote: unknown option {other}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn serve() -> ExitCode {
    // HTTPS through rustls needs its cryptography chosen once, before any call.
    // rustls marks ring's provider as old for lacking post-quantum key exchange;
    // ring is what the other apps use and `push` needs anyway, and what a
    // message says is encrypted for the phone before it gets here.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (config, problem) = config::load(&paths::config_file());
    if let Some(problem) = problem {
        eprintln!("rRemote: {problem}");
    }
    let port = config.listen.port;
    let http = match tiny_http::Server::http(("127.0.0.1", port)) {
        Ok(http) => Arc::new(http),
        Err(error) => {
            eprintln!("rRemote: could not listen on 127.0.0.1:{port}: {error}");
            return ExitCode::FAILURE;
        }
    };
    println!("rRemote: http://localhost:{port}");
    let (devices, problem) = devices::Devices::open(paths::push_file());
    if let Some(problem) = problem {
        eprintln!("rRemote: {problem}");
    }
    let remote = Arc::new(server::Remote {
        door: access::Door::new("tailscale".into(), config.guests.logins),
        state_file: paths::agents_state_file(&config.agents.state_file),
        servers: feed::Servers::new(paths::servers_config_file()),
        projects: feed::Projects::new(paths::projects_config_file()),
        keeper: keeper::Keeper::new("python3".into(), &settings::expand(&config.vault.folder)),
        vault: vault::Vault::new(settings::expand(&config.vault.folder), paths::covers_folder()),
        pc: pc::here(),
        switches: switches::Switches::new(switches::Programs::default()),
        devices,
        post: Box::new(notify::Https::default()),
    });
    notify::start(remote.clone(), config.notify);
    for thread in server::serve(http, remote) {
        let _ = thread.join();
    }
    // They end only when the socket fails: systemd then starts it again.
    ExitCode::FAILURE
}
