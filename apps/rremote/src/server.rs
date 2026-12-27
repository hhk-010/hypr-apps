//! The HTTP side: each request through the door (`access`), then the page's
//! files, which are part of the program, or a feed. Nothing here changes
//! anything on this PC, and only GET and HEAD are answered.

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use tiny_http::{Header, Method, Request, Response, StatusCode};

use crate::access::{Door, Sender};
use crate::feed;

/// Requests answered at once. Asking the servers can take a few seconds, and
/// the sessions must not wait behind it.
const THREADS: usize = 4;

/// The page takes everything from here and nothing from elsewhere, and no
/// other page may show it in a frame.
const POLICY: &str = "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

type Reply = Response<Cursor<Vec<u8>>>;

/// The page's files: address, type, contents.
const FILES: [(&str, &str, &[u8]); 8] = [
    ("/", "text/html; charset=utf-8", include_bytes!("../web/index.html")),
    ("/app.js", "text/javascript; charset=utf-8", include_bytes!("../web/app.js")),
    ("/style.css", "text/css; charset=utf-8", include_bytes!("../web/style.css")),
    ("/worker.js", "text/javascript; charset=utf-8", include_bytes!("../web/worker.js")),
    ("/manifest.webmanifest", "application/manifest+json", include_bytes!("../web/manifest.webmanifest")),
    ("/icon.svg", "image/svg+xml", include_bytes!("../web/icon.svg")),
    ("/icon-192.png", "image/png", include_bytes!("../web/icon-192.png")),
    ("/icon-512.png", "image/png", include_bytes!("../web/icon-512.png")),
];

pub struct Remote {
    pub door: Door,
    pub state_file: PathBuf,
    pub servers: feed::Servers,
}

/// Answers requests on `http` from now on; the threads end only when it does.
pub fn serve(http: Arc<tiny_http::Server>, remote: Remote) -> Vec<JoinHandle<()>> {
    let remote = Arc::new(remote);
    (0..THREADS)
        .map(|_| {
            let (http, remote) = (http.clone(), remote.clone());
            thread::spawn(move || {
                while let Ok(request) = http.recv() {
                    let reply = remote.answer(&request);
                    // The phone went away before the answer: nothing to do.
                    let _ = request.respond(reply);
                }
            })
        })
        .collect()
}

impl Remote {
    fn answer(&self, request: &Request) -> Reply {
        if !self.door.admits(&sender(request)) {
            return text(403, "Only this PC's own Tailscale account can open rRemote.");
        }
        if !matches!(request.method(), Method::Get | Method::Head) {
            return text(405, "rRemote only shows things.");
        }
        let path = request.url().split('?').next().unwrap_or_default();
        match path {
            "/api/now" => json(&feed::now(&self.state_file)),
            "/api/servers" => json(&self.servers.board()),
            _ => match FILES.iter().find(|(address, ..)| *address == path) {
                // Asked about each time, so an update shows at the next opening.
                Some((_, kind, contents)) => reply(200, kind, "no-cache", contents.to_vec()),
                None => text(404, "Not found."),
            },
        }
    }
}

fn sender(request: &Request) -> Sender {
    let mut sender = Sender::default();
    for header in request.headers() {
        let name = header.field.as_str().as_str().to_ascii_lowercase();
        let value = header.value.as_str().to_owned();
        match name.as_str() {
            "host" => sender.host = Some(value),
            "tailscale-user-login" => sender.logins.push(value),
            _ => {}
        }
        sender.forwarded |= name == "forwarded" || name.starts_with("x-forwarded-") || name.starts_with("tailscale-");
    }
    sender
}

fn json(value: &impl serde::Serialize) -> Reply {
    match serde_json::to_vec(value) {
        // Prompts and downloads are nothing for a cache to keep.
        Ok(body) => reply(200, "application/json", "no-store", body),
        Err(error) => text(500, &error.to_string()),
    }
}

fn text(status: u16, says: &str) -> Reply {
    reply(status, "text/plain; charset=utf-8", "no-store", says.as_bytes().to_vec())
}

fn reply(status: u16, kind: &str, cache: &str, body: Vec<u8>) -> Reply {
    let headers = [
        ("Content-Type", kind),
        ("Cache-Control", cache),
        ("Content-Security-Policy", POLICY),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "no-referrer"),
    ];
    let mut reply = Response::from_data(body).with_status_code(StatusCode(status));
    for (name, value) in headers {
        reply.add_header(Header::from_bytes(name, value).expect("a header written here is valid"));
    }
    reply
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use fake_server::script;

    use super::*;

    /// A server of the test's own on a free port, in front of a state file with
    /// one session, and the folder that holds it.
    fn start() -> (tempfile::TempDir, u16) {
        let folder = tempfile::tempdir().unwrap();
        let tailscale = r#"echo '{"Self": {"UserID": 7, "DNSName": "pc.tail1.ts.net."}, "User": {"7": {"LoginName": "me@example.com"}}}'"#;
        let state_file = folder.path().join("state.json");
        fs::write(
            &state_file,
            r#"{"rows": [{"key": "a", "name": "fix-bar", "folder": "/p/bar", "state": "working"}]}"#,
        )
        .unwrap();
        let remote = Remote {
            door: Door::new(script(folder.path(), "tailscale", tailscale)),
            state_file,
            servers: feed::Servers::new(folder.path().join("rServers.toml")),
        };
        let http = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let port = http.server_addr().to_ip().unwrap().port();
        serve(http, remote);
        (folder, port)
    }

    /// The status and the whole answer to a request with these header lines.
    fn ask(port: u16, method: &str, path: &str, headers: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(stream, "{method} {path} HTTP/1.1\r\n{headers}Connection: close\r\n\r\n").unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let answer = String::from_utf8_lossy(&answer).into_owned();
        (answer.split(' ').nth(1).unwrap().parse().unwrap(), answer)
    }

    const HERE: &str = "Host: localhost\r\n";
    const PHONE: &str =
        "Host: pc.tail1.ts.net\r\nX-Forwarded-For: 100.64.0.2\r\nTailscale-User-Login: me@example.com\r\n";

    #[test]
    fn my_phone_gets_the_page_and_the_sessions() {
        let (_folder, port) = start();
        let (status, page) = ask(port, "GET", "/", PHONE);
        assert_eq!(status, 200);
        assert!(
            page.contains("<title>rRemote</title>") && page.contains("Content-Security-Policy: default-src 'self'")
        );
        let (status, now) = ask(port, "GET", "/api/now?x=1", PHONE);
        assert_eq!(status, 200);
        assert!(now.contains(r#""name":"fix-bar","project":"bar","state":"working""#), "{now}");
        assert!(now.contains("Cache-Control: no-store"));
    }

    #[test]
    fn every_path_is_refused_to_anyone_else() {
        let (_folder, port) = start();
        let friend = PHONE.replace("me@", "friend@");
        let internet = "Host: pc.tail1.ts.net\r\nX-Forwarded-For: 203.0.113.9\r\n";
        for path in ["/", "/api/now", "/api/servers", "/nothing"] {
            for headers in [
                friend.as_str(),
                internet,
                "Host: evil.example\r\n",
                "Host: localhost\r\nX-Forwarded-For: 100.64.0.3\r\n",
            ] {
                let (status, answer) = ask(port, "GET", path, headers);
                assert_eq!(status, 403, "{path} {headers}");
                assert!(!answer.contains("fix-bar"));
            }
        }
    }

    #[test]
    fn it_only_shows_things() {
        let (_folder, port) = start();
        assert_eq!(ask(port, "POST", "/api/now", &format!("{HERE}Content-Length: 0\r\n")).0, 405);
        assert_eq!(ask(port, "GET", "/../config.toml", HERE).0, 404);
    }

    #[test]
    fn every_file_the_page_names_is_served() {
        let (_folder, port) = start();
        for (path, ..) in FILES {
            assert_eq!(ask(port, "GET", path, HERE).0, 200, "{path}");
        }
        let page = include_str!("../web/index.html");
        let named = page.split('"').filter(|part| part.starts_with('/') && part.len() > 1);
        let manifest = include_str!("../web/manifest.webmanifest");
        let icons = manifest.split('"').filter(|part| part.starts_with("/icon"));
        for path in named.chain(icons) {
            assert!(FILES.iter().any(|(address, ..)| *address == path), "{path}");
        }
    }
}
