//! The HTTP side: each request through the door (`access`), then the page's
//! files, which are part of the program, or a feed. What a page can change is
//! whether its phone gets notifications (`/api/push`), the switches listed in
//! `switches`, and the expenses, savings and habits in `keeper`, each a POST that only rRemote's own page may send. A guest gets
//! only what `is_for_guests` lists.

use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use tiny_http::{Header, Method, Request, Response, StatusCode};

use crate::access::{self, Door, Sender, Who};
use crate::devices::Devices;
use crate::feed;
use crate::keeper::{Asked, Keeper};
use crate::news::Notice;
use crate::notify::{self, Post};
use crate::pc::{Pc, Watcher};
use crate::push::Subscription;
use crate::switches::{self, Switches};
use crate::vault::{Vault, Ways};

/// Requests answered at once. Asking the servers can take a few seconds, as
/// can a screen of covers not fetched before, and the sessions must not wait
/// behind them.
const THREADS: usize = 12;

/// Bytes of a POST: a subscription is under one kilobyte.
const LONGEST: u64 = 4096;

/// The page takes everything from here and nothing from elsewhere, and no
/// other page may show it in a frame.
/// A drawing in a note is shown as a picture (`blob:`), where no script runs.
const POLICY: &str =
    "default-src 'self'; img-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

type Reply = Response<Cursor<Vec<u8>>>;

/// The page's files: address, type, contents.
const FILES: [(&str, &str, &[u8]); 11] = [
    ("/", "text/html; charset=utf-8", include_bytes!("../web/index.html")),
    ("/app.js", "text/javascript; charset=utf-8", include_bytes!("../web/app.js")),
    ("/vault.js", "text/javascript; charset=utf-8", include_bytes!("../web/vault.js")),
    ("/day.js", "text/javascript; charset=utf-8", include_bytes!("../web/day.js")),
    ("/pc.js", "text/javascript; charset=utf-8", include_bytes!("../web/pc.js")),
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
    pub projects: feed::Projects,
    pub vault: Vault,
    pub keeper: Keeper,
    pub pc: Watcher,
    pub switches: Switches,
    pub devices: Devices,
    pub post: Box<dyn Post>,
}

/// What the page subscribes to notifications with.
#[derive(serde::Serialize)]
struct Push {
    key: String,
}

/// The PC page.
#[derive(serde::Serialize)]
struct Here {
    #[serde(flatten)]
    pc: Pc,
    switches: switches::State,
}

/// The Today page. Without one of the two scripts the rest still shows.
#[derive(serde::Serialize)]
struct Day {
    habits: Option<serde_json::Value>,
    money: Option<serde_json::Value>,
    problem: Option<String>,
    #[serde(flatten)]
    ways: Ways,
}

/// A phone whose bell was turned off.
#[derive(serde::Deserialize)]
struct Off {
    endpoint: String,
}

/// Answers requests on `http` from now on; the threads end only when it does.
pub fn serve(http: Arc<tiny_http::Server>, remote: Arc<Remote>) -> Vec<JoinHandle<()>> {
    (0..THREADS)
        .map(|_| {
            let (http, remote) = (http.clone(), remote.clone());
            thread::spawn(move || {
                while let Ok(mut request) = http.recv() {
                    let reply = remote.answer(&mut request);
                    // The phone went away before the answer: nothing to do.
                    let _ = request.respond(reply);
                }
            })
        })
        .collect()
}

impl Remote {
    fn answer(&self, request: &mut Request) -> Reply {
        let sender = sender(request);
        let Some(who) = self.door.who(&sender) else {
            return text(403, "Only this PC's own Tailscale account can open rRemote.");
        };
        let url = request.url().to_owned();
        let (path, query) = url.split_once('?').unwrap_or((&url, ""));
        if who == Who::Guest {
            if !is_for_guests(request.method(), path) {
                return text(403, "This is only for the owner of the PC.");
            }
            if path == "/" {
                return reply(200, "text/html; charset=utf-8", "no-cache", guest_page().into_bytes());
            }
        }
        match (request.method(), path) {
            (Method::Get | Method::Head, path) => self.show(path, &Query::read(query)),
            (Method::Post, _) if !access::is_own_page(&sender) => {
                text(403, "Only rRemote's own page can change something.")
            }
            (Method::Post, "/api/push") => done(read(request).and_then(|phone| self.subscribe(phone))),
            (Method::Post, "/api/push/off") => done(
                read(request)
                    .and_then(|Off { endpoint }| self.devices.forget(&endpoint).map_err(|problem| (500, problem))),
            ),
            (Method::Post, "/api/pc/switch") => {
                done(read(request).and_then(|change| self.switches.set(change).map_err(|problem| (500, problem))))
            }
            (Method::Post, "/api/vault/change") => {
                let result = read::<Asked>(request).and_then(|asked| self.keeper.make(asked));
                self.vault.forget();
                done(result)
            }
            _ => text(405, "rRemote only shows this."),
        }
    }

    /// A new phone is sent a first message, and kept only if its push service
    /// takes that. The page sends its phone again at each opening, which
    /// changes nothing for one that is known.
    fn subscribe(&self, phone: Subscription) -> Result<(), (u16, String)> {
        phone.check().map_err(|problem| (400, problem))?;
        let now = feed::unix_milliseconds() / 1000;
        if self.devices.add(phone.clone(), now).map_err(|problem| (500, problem))? {
            notify::send(self, &phone, &Notice::hello()).map_err(|problem| {
                let _ = self.devices.forget(&phone.endpoint);
                (502, problem)
            })?;
        }
        Ok(())
    }

    fn day(&self) -> Day {
        let (habits, money) = (self.keeper.habits(), self.keeper.money(""));
        let problem = [&habits, &money].into_iter().filter_map(|read| read.as_ref().err().cloned()).collect::<Vec<_>>();
        let problem = (!problem.is_empty()).then(|| problem.join(" "));
        Day { habits: habits.ok(), money: money.ok(), problem, ways: self.vault.ways() }
    }

    fn show(&self, path: &str, query: &Query) -> Reply {
        match path {
            "/api/push" => json(&Push { key: self.devices.signer.public_key() }),
            "/api/now" => json(&feed::now(&self.state_file)),
            "/api/servers" => json(&self.servers.board()),
            "/api/projects" => json(&self.projects.list()),
            "/api/pc" => json(&Here { pc: self.pc.look(), switches: self.switches.state() }),
            "/api/vault/home" => json(&self.vault.home()),
            "/api/vault/find" => json(&self.vault.search(query.get("q"))),
            "/api/vault/folder" => found(self.vault.folder(query.get("path"))),
            "/api/vault/note" => found(self.vault.note(query.get("path"))),
            "/api/vault/base" => found(self.vault.base(query.get("path"), query.get("view"))),
            "/api/vault/today" => json(&self.day()),
            "/api/vault/money" => scripted(self.keeper.money(query.get("month"))),
            "/api/vault/habits" => scripted(self.keeper.habits()),
            "/api/vault/library" => {
                json(&self.vault.library(query.get("kind"), query.get("status"), query.get("sort"), query.get("q")))
            }
            "/api/vault/cover" => match self.vault.cover(query.get("path")) {
                // Nothing private, and scrolling back must not ask again.
                Some(Ok(jpeg)) => reply(200, "image/jpeg", "private, max-age=604800", jpeg),
                Some(Err(problem)) => text(502, &problem),
                None => text(404, "That record has no cover."),
            },
            _ => match FILES.iter().find(|(address, ..)| *address == path) {
                // Asked about each time, so an update shows at the next opening.
                Some((_, kind, contents)) => reply(200, kind, "no-cache", contents.to_vec()),
                None => text(404, "Not found."),
            },
        }
    }
}

/// All that a guest may ask for. What is not here is refused, so a feed added
/// later stays the owner's until it is put here.
fn is_for_guests(method: &Method, path: &str) -> bool {
    matches!(method, Method::Get | Method::Head)
        && (FILES.iter().any(|(address, ..)| *address == path)
            || matches!(path, "/api/servers" | "/api/vault/library" | "/api/vault/cover"))
}

/// The page with word that a guest has it open, so that it shows only what a
/// guest gets. The refusing is done here, not there.
fn guest_page() -> String {
    include_str!("../web/index.html").replacen("<html ", "<html data-guest ", 1)
}

/// What stands after the `?`, as a browser's `URLSearchParams` writes it.
struct Query(Vec<(String, String)>);

impl Query {
    fn read(query: &str) -> Self {
        let plain = |text: &str| {
            let text = text.replace('+', " ");
            percent_encoding::percent_decode_str(&text).decode_utf8_lossy().into_owned()
        };
        Self(
            query
                .split('&')
                .filter_map(|part| part.split_once('='))
                .map(|(key, value)| (plain(key), plain(value)))
                .collect(),
        )
    }

    /// Nothing for one that is not there.
    fn get(&self, key: &str) -> &str {
        self.0.iter().find(|(name, _)| name == key).map_or("", |(_, value)| value)
    }
}

/// A note or folder, or word that it is gone: one deleted since the page listed it.
fn found(value: Option<impl serde::Serialize>) -> Reply {
    match value {
        Some(value) => json(&value),
        None => text(404, "The vault has no such note any more."),
    }
}

/// What a script of the vault says, or why it says nothing.
fn scripted(value: Result<serde_json::Value, String>) -> Reply {
    value.map_or_else(|problem| text(422, &problem), |value| json(&value))
}

fn sender(request: &Request) -> Sender {
    let mut sender = Sender::default();
    for header in request.headers() {
        let name = header.field.as_str().as_str().to_ascii_lowercase();
        let value = header.value.as_str().to_owned();
        match name.as_str() {
            "host" => sender.host = Some(value),
            "origin" => sender.origin = Some(value),
            "tailscale-user-login" => sender.logins.push(value),
            _ => {}
        }
        sender.forwarded |= name == "forwarded" || name.starts_with("x-forwarded-") || name.starts_with("tailscale-");
    }
    sender
}

/// The JSON a page sent.
fn read<T: serde::de::DeserializeOwned>(request: &mut Request) -> Result<T, (u16, String)> {
    let mut body = Vec::new();
    let read = request.as_reader().take(LONGEST + 1).read_to_end(&mut body);
    if read.is_err() || body.len() as u64 > LONGEST {
        return Err((413, "That is too long.".into()));
    }
    serde_json::from_slice(&body).map_err(|error| (400, format!("That cannot be read: {error}")))
}

fn done(result: Result<(), (u16, String)>) -> Reply {
    match result {
        Ok(()) => reply(204, "text/plain; charset=utf-8", "no-store", Vec::new()),
        Err((status, problem)) => text(status, &problem),
    }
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
    use crate::keeper::tests::asked;
    use crate::notify::tests::{Recorder, remote};
    use crate::push::tests::phone;
    use crate::switches::tests::log;

    fn start() -> (tempfile::TempDir, u16) {
        let (folder, port, _) = start_with(&Recorder::answering(201));
        (folder, port)
    }

    /// A server of the test's own on a free port, in front of a state file with
    /// one session, and the folder that holds it. Notifications go to `recorder`.
    fn start_with(recorder: &Arc<Recorder>) -> (tempfile::TempDir, u16, Arc<Remote>) {
        let folder = tempfile::tempdir().unwrap();
        let tailscale = r#"echo '{"Self": {"UserID": 7, "DNSName": "pc.tail1.ts.net."}, "User": {"7": {"LoginName": "me@example.com"}}}'"#;
        fs::write(
            folder.path().join("state.json"),
            r#"{"rows": [{"key": "a", "name": "fix-bar", "folder": "/p/bar", "state": "working"}]}"#,
        )
        .unwrap();
        let remote = Arc::new(remote(&folder, script(folder.path(), "tailscale", tailscale), recorder));
        let http = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let port = http.server_addr().to_ip().unwrap().port();
        serve(http, remote.clone());
        (folder, port, remote)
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
        for path in [
            "/",
            "/api/now",
            "/api/servers",
            "/api/push",
            "/api/projects",
            "/api/pc",
            "/api/vault/home",
            "/api/vault/find?q=a",
            "/api/vault/today",
            "/api/vault/money",
            "/api/vault/habits",
            "/api/vault/base?path=a",
            "/nothing",
        ] {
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

    /// The status and the answer to a POST of `body` with these header lines.
    fn post(port: u16, path: &str, headers: &str, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let length = body.len();
        write!(stream, "POST {path} HTTP/1.1\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}")
            .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        (answer.split(' ').nth(1).unwrap().parse().unwrap(), answer)
    }

    fn subscription() -> String {
        serde_json::to_string(&phone("a")).unwrap()
    }

    #[test]
    fn my_phone_turns_its_notifications_on_and_off() {
        let recorder = Recorder::answering(201);
        let (_folder, port, remote) = start_with(&recorder);
        let page = format!("{PHONE}Origin: https://pc.tail1.ts.net\r\n");
        assert!(ask(port, "GET", "/api/push", PHONE).1.contains(&remote.devices.signer.public_key()));
        assert_eq!(post(port, "/api/push", &page, &subscription()).0, 204);
        assert_eq!((remote.devices.phones(), recorder.sent()), (vec![phone("a")], 1));
        // The page's next opening says the same again, which sends nothing.
        assert_eq!(post(port, "/api/push", &page, &subscription()).0, 204);
        assert_eq!((remote.devices.phones().len(), recorder.sent()), (1, 1));
        assert_eq!(post(port, "/api/push/off", &page, &subscription()).0, 204);
        assert_eq!(remote.devices.phones(), []);
    }

    #[test]
    fn another_page_cannot_subscribe_a_phone() {
        let recorder = Recorder::answering(201);
        let (_folder, port, remote) = start_with(&recorder);
        let friend = PHONE.replace("me@", "friend@");
        for headers in [
            PHONE.to_owned(),
            format!("{PHONE}Origin: https://evil.example\r\n"),
            format!("{friend}Origin: https://pc.tail1.ts.net\r\n"),
            format!("{HERE}Origin: http://localhost:3000\r\n"),
        ] {
            assert_eq!(post(port, "/api/push", &headers, &subscription()).0, 403, "{headers}");
        }
        remote.devices.add(phone("a"), 1).unwrap();
        let elsewhere = format!("{PHONE}Origin: https://evil.example\r\n");
        assert_eq!(post(port, "/api/push/off", &elsewhere, &subscription()).0, 403);
        assert_eq!((remote.devices.phones().len(), recorder.sent()), (1, 0));
    }

    #[test]
    fn a_phone_that_cannot_be_reached_is_told_so_and_not_kept() {
        let (_folder, port, remote) = start_with(&Recorder::answering(403));
        let page = format!("{HERE}Origin: http://localhost\r\n");
        let (status, answer) = post(port, "/api/push", &page, &subscription());
        assert!(status == 502 && answer.contains("refused the message (403)"), "{answer}");
        let elsewhere = subscription().replace("fcm.googleapis.com", "evil.example");
        assert_eq!(post(port, "/api/push", &page, &elsewhere).0, 400);
        assert_eq!(post(port, "/api/push", &page, "{").0, 400);
        assert_eq!(post(port, "/api/push", &page, &" ".repeat(LONGEST as usize + 1)).0, 413);
        assert_eq!(remote.devices.phones(), []);
    }

    #[test]
    fn everything_else_only_shows_things() {
        let (_folder, port) = start();
        assert_eq!(post(port, "/api/now", &format!("{HERE}Origin: http://localhost\r\n"), "").0, 405);
        assert_eq!(ask(port, "DELETE", "/api/push", HERE).0, 405);
        assert_eq!(ask(port, "GET", "/../config.toml", HERE).0, 404);
    }

    #[test]
    fn another_page_cannot_turn_a_switch() {
        let (folder, port) = start();
        let on = r#"{"switch": "caffeine", "to": "on"}"#;
        let friend = PHONE.replace("me@", "friend@");
        for headers in [
            PHONE.to_owned(),
            format!("{PHONE}Origin: https://evil.example\r\n"),
            format!("{friend}Origin: https://pc.tail1.ts.net\r\n"),
            format!("{HERE}Origin: http://localhost:3000\r\n"),
        ] {
            assert_eq!(post(port, "/api/pc/switch", &headers, on).0, 403, "{headers}");
        }
        assert_eq!(ask(port, "GET", "/api/pc/switch", PHONE).0, 404);
        assert_eq!(log(folder.path()), Vec::<String>::new());
    }

    #[test]
    fn my_phone_turns_a_switch() {
        let (folder, port) = start();
        let page = format!("{PHONE}Origin: https://pc.tail1.ts.net\r\n");
        assert_eq!(post(port, "/api/pc/switch", &page, r#"{"switch": "wifi", "to": "off"}"#).0, 400);
        assert_eq!(post(port, "/api/pc/switch", &page, r#"{"switch": "caffeine", "to": "on"}"#).0, 204);
        assert_eq!(log(folder.path()), ["noctalia msg caffeine-enable"]);
        let (status, answer) = ask(port, "GET", "/api/pc", PHONE);
        assert!(status == 200 && answer.contains(r#""do_not_disturb":true"#), "{answer}");
    }

    const LUNCH: &str = r#"{"id": "a", "change": "expense", "day": "2027-01-01", "amount": "12000", "currency": "IQD", "category": "food", "note": "lunch"}"#;

    #[test]
    fn only_my_own_page_writes_in_the_vault() {
        let (folder, port) = start();
        for headers in [PHONE.to_owned(), format!("{PHONE}Origin: https://evil.example\r\n")] {
            assert_eq!(post(port, "/api/vault/change", &headers, LUNCH).0, 403, "{headers}");
        }
        assert_eq!(asked(folder.path()), Vec::<String>::new());
        let page = format!("{PHONE}Origin: https://pc.tail1.ts.net\r\n");
        assert_eq!(post(port, "/api/vault/change", &page, LUNCH).0, 204);
        assert_eq!(asked(folder.path()), ["expenses.py|add|2027-01-01|12000 food lunch"]);
        let (status, day) = ask(port, "GET", "/api/vault/today", PHONE);
        assert!(status == 200 && day.contains(r#""habits":{"from":"habits.py"}"#), "{day}");
        assert_eq!(ask(port, "GET", "/api/vault/money?month=2027-01", PHONE).0, 200);
        assert_eq!(ask(port, "GET", "/api/vault/money?month=--help", PHONE).0, 422);
    }

    #[test]
    fn a_guest_sees_the_servers_and_the_library_and_nothing_else() {
        let recorder = Recorder::answering(201);
        let (folder, port, remote) = start_with(&recorder);
        let library = folder.path().join("vault/03 Library/Books");
        fs::create_dir_all(&library).unwrap();
        fs::write(library.join("Dune.md"), "---\ntype: book\ntitle: Dune\n---\nsecret\n").unwrap();
        fs::write(folder.path().join("vault/Diary.md"), "secret\n").unwrap();
        let guest = PHONE.replace("me@", "wife@");
        for path in ["/", "/app.js", "/style.css", "/api/servers", "/api/vault/library"] {
            let (status, answer) = ask(port, "GET", path, &guest);
            assert!(status == 200 && !answer.contains("secret"), "{path}");
        }
        assert!(ask(port, "GET", "/", &guest).1.contains("<html data-guest "));
        assert!(!ask(port, "GET", "/", PHONE).1.contains("data-guest "));
        for path in [
            "/api/now",
            "/api/projects",
            "/api/pc",
            "/api/push",
            "/api/vault/home",
            "/api/vault/find?q=secret",
            "/api/vault/folder?path=",
            "/api/vault/note?path=Diary.md",
            "/api/vault/note?path=03+Library%2FBooks%2FDune.md",
            "/api/vault/library/../note?path=Diary.md",
            "/api/vault/today",
            "/api/vault/money",
            "/api/vault/habits",
            "/api/vault/base?path=04+Personal%2FPersonal.base",
            "/api/added/later",
        ] {
            let (status, answer) = ask(port, "GET", path, &guest);
            assert!(status == 403 && !answer.contains("secret") && !answer.contains("fix-bar"), "{path}");
        }
        // A cover is the library's; a note that is no record has none.
        assert_eq!(ask(port, "GET", "/api/vault/cover?path=Diary.md", &guest).0, 404);
        let page = format!("{guest}Origin: https://pc.tail1.ts.net\r\n");
        assert_eq!(post(port, "/api/pc/switch", &page, r#"{"switch": "caffeine", "to": "on"}"#).0, 403);
        assert_eq!(post(port, "/api/push", &page, &subscription()).0, 403);
        assert_eq!(post(port, "/api/vault/change", &page, LUNCH).0, 403);
        assert_eq!(asked(folder.path()), Vec::<String>::new());
        assert_eq!((log(folder.path()), remote.devices.phones().len(), recorder.sent()), (Vec::new(), 0, 0));
    }

    #[test]
    fn my_phone_reads_a_note_by_its_path() {
        let (folder, port) = start();
        let note = folder.path().join("vault/02 Notes/C++ & Rust/سلام.md");
        fs::create_dir_all(note.parent().unwrap()).unwrap();
        fs::write(&note, "Hello\n").unwrap();
        fs::write(folder.path().join("outside.md"), "secret").unwrap();
        let path = "02+Notes%2FC%2B%2B+%26+Rust%2F%D8%B3%D9%84%D8%A7%D9%85.md";
        let (status, answer) = ask(port, "GET", &format!("/api/vault/note?path={path}"), PHONE);
        assert!(status == 200 && answer.contains(r#""children":["Hello"]"#), "{answer}");
        for path in ["..%2Foutside.md", "../outside.md", ""] {
            let (status, answer) = ask(port, "GET", &format!("/api/vault/note?path={path}"), PHONE);
            assert!(status == 404 && !answer.contains("secret"), "{path}");
        }
        assert_eq!(ask(port, "GET", "/api/vault/cover?path=x", PHONE).0, 404);
        assert_eq!(ask(port, "GET", "/api/vault/note", PHONE).0, 404);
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
