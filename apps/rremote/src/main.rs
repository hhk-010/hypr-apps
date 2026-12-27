//! rRemote: this PC on your phone. It serves one page, which the phone keeps
//! on its home screen, with Claude Code's sessions and limits and the servers
//! with their downloads. It listens on 127.0.0.1 only; Tailscale Serve brings
//! the phone's requests there, and `access` lets in nobody but this PC's owner.

mod access;
mod config;
mod feed;
mod paths;
mod server;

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
    let remote = server::Remote {
        door: access::Door::new("tailscale".into()),
        state_file: paths::agents_state_file(&config.agents.state_file),
        servers: feed::Servers::new(paths::servers_config_file()),
    };
    for thread in server::serve(http, remote) {
        let _ = thread.join();
    }
    // They end only when the socket fails: systemd then starts it again.
    ExitCode::FAILURE
}
