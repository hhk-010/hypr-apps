//! A tiny HTTP server for tests, standing in for Todoist and for `bw serve`:
//! it answers each request with the next canned reply, in order, and keeps
//! what it was sent so a test can check the method, address, headers and body.
//! `script` is the same for a program: a shell script in its place.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

/// A shell script `name` in `folder`, a test's own, that runs `body`.
///
/// Another program writes it. A file open for writing here would be passed on
/// to whatever another test's thread starts at that moment, and Linux refuses
/// to run a file someone still has open for writing ("Text file busy").
pub fn script(folder: &Path, name: &str, body: &str) -> PathBuf {
    let path = folder.join(name);
    let write = r#"printf '#!/bin/sh\n%s\n' "$2" > "$1" && chmod 755 "$1""#;
    let status = Command::new("sh").args(["-c", write, "sh"]).arg(&path).arg(body).status().unwrap();
    assert!(status.success(), "could not write {}", path.display());
    path
}

pub struct Reply {
    status: u16,
    body: String,
}

impl Reply {
    pub fn json(status: u16, body: serde_json::Value) -> Self {
        Self { status, body: body.to_string() }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: String,
    /// The path with its query.
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Request {
    /// A header's value; names are matched without regard to case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

pub struct FakeServer {
    port: u16,
    seen: Arc<Mutex<Vec<Request>>>,
}

impl FakeServer {
    /// Serves `replies`, one per request, then stops answering.
    pub fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        thread::spawn(move || {
            for reply in replies {
                let Ok((stream, _)) = listener.accept() else { return };
                answer(stream, &reply, &log);
            }
        });
        Self { port, seen }
    }

    pub fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn requests(&self) -> Vec<Request> {
        self.seen.lock().unwrap().clone()
    }

    /// An address nothing listens on.
    pub fn closed_address() -> String {
        format!("http://127.0.0.1:{}", Self::closed_port())
    }

    /// Port 1, which only an administrator could listen on. A port the system
    /// hands out and takes back at once may be handed to the next server a
    /// test in parallel starts, whose canned replies the other test's
    /// requests would then use up.
    pub fn closed_port() -> u16 {
        1
    }
}

/// Reads one request into `log`, then answers it with `reply`. The request is
/// logged first, so a test that has its answer can always find it there.
fn answer(stream: TcpStream, reply: &Reply, log: &Mutex<Vec<Request>>) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut parts = line.split_whitespace();
    let mut request = Request {
        method: parts.next().unwrap_or_default().to_owned(),
        target: parts.next().unwrap_or_default().to_owned(),
        ..Request::default()
    };
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap() == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.trim_end().split_once(':') {
            request.headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }
    let length = request.header("content-length").and_then(|length| length.parse().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    request.body = String::from_utf8_lossy(&body).into_owned();
    log.lock().unwrap().push(request);
    let mut stream = reader.into_inner();
    let head = format!(
        "HTTP/1.1 {} Fake\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        reply.status,
        reply.body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(reply.body.as_bytes()).unwrap();
}
