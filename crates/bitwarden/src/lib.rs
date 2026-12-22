//! The Bitwarden vault through `bw serve`, the local API of Bitwarden's
//! command line tool: rTasks' and rLauncher's Todoist token, rShelf's AniList
//! token, and rLauncher's passwords.
//! Nothing is written to disk: what is read lives in the caller's memory, a
//! token in a [`Token`], which also decides when it is read again.
//!
//! A token's item is a Login with the token as its password, or a Secure Note
//! holding just the token. On Linux Noctalia's Bitwarden plugin normally runs
//! `bw serve` already; where nothing does, the first call starts it, on the
//! same port, so the vault stays unlocked for all of them. A locked vault is
//! unlocked with the master password typed into the program, sent only to
//! `bw serve` on this machine.

use std::fmt;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::Value;

/// How long a freshly started `bw serve` gets to answer.
const START_WAIT: Duration = Duration::from_secs(15);
/// A sync talks to Bitwarden's servers, so it gets longer than a local call.
const SYNC_TIMEOUT: Duration = Duration::from_secs(60);
const LOCAL_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Locked,
    /// Only `bw login` in a terminal fixes this.
    LoggedOut,
    NotRunning,
    NotInstalled,
    /// No item by this name holds a token.
    NoItem(String),
    /// What `bw serve` said, such as a wrong master password.
    Said(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Locked => write!(f, "Bitwarden is locked"),
            Problem::LoggedOut => write!(f, "Bitwarden is logged out: run bw login in a terminal"),
            Problem::NotRunning => write!(f, "Bitwarden's bw serve isn't running and would not start"),
            Problem::NotInstalled => write!(f, "Bitwarden's command line tool (bw) isn't installed"),
            Problem::NoItem(name) => {
                write!(f, "No \"{name}\" item in Bitwarden: a Login with the token as its password, or a Secure Note")
            }
            Problem::Said(message) => write!(f, "Bitwarden: {message}"),
        }
    }
}

/// `bw serve`'s envelope around every answer. `data` is read straight into
/// the type the caller wants, so what it leaves out is never held in memory.
#[derive(Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    message: Option<String>,
    #[serde(default = "Option::default")]
    data: Option<T>,
}

/// The list `/list/object/items` answers with, as far as a `Login` needs.
#[derive(Default, Deserialize)]
struct ListedItems {
    #[serde(default)]
    data: Vec<ListedItem>,
}

/// A login in the vault, without its secrets: those are read one at a time
/// with `Bitwarden::field` when they are wanted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub id: String,
    pub name: String,
    pub username: String,
    /// The addresses it is for, as saved.
    pub uris: Vec<String>,
    /// Whether it has an authenticator key, so a code can be made.
    pub has_totp: bool,
}

/// What can be read from a login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Password,
    Username,
    /// The current authenticator code.
    Totp,
}

impl Field {
    fn path(self) -> &'static str {
        match self {
            Field::Password => "password",
            Field::Username => "username",
            Field::Totp => "totp",
        }
    }
}

/// An item as `/list/object/items` sends it, read only as far as a `Login`
/// needs, so the passwords in the same answer are skipped.
#[derive(Deserialize)]
struct ListedItem {
    id: String,
    name: String,
    #[serde(default)]
    login: Option<ListedLogin>,
}

#[derive(Deserialize)]
struct ListedLogin {
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    uris: Option<Vec<ListedUri>>,
    #[serde(default)]
    totp: Option<IgnoredAny>,
}

#[derive(Deserialize)]
struct ListedUri {
    #[serde(default)]
    uri: Option<String>,
}

pub struct Bitwarden {
    agent: ureq::Agent,
    port: u16,
}

impl Bitwarden {
    pub fn new(port: u16) -> Self {
        Self::answering_within(port, LOCAL_TIMEOUT)
    }

    fn answering_within(port: u16, timeout: Duration) -> Self {
        // `bw serve` answers a failure with a 400 and the reason in the body.
        // It is always on this machine, and the master password goes to it as
        // plain HTTP, so a proxy in the environment must never see the calls.
        let config =
            ureq::Agent::config_builder().http_status_as_error(false).proxy(None).timeout_global(Some(timeout)).build();
        Self { agent: config.into(), port }
    }

    fn address(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// The token kept in the item called `item`, starting `bw serve` first if
    /// nothing answers.
    pub fn token(&self, item: &str) -> Result<String, Problem> {
        self.served(|bitwarden| bitwarden.find_token(item, false))
    }

    /// Every login in the vault, by name.
    pub fn logins(&self) -> Result<Vec<Login>, Problem> {
        self.served(|bitwarden| {
            let list: ListedItems =
                bitwarden.answer(bitwarden.agent.get(bitwarden.address("/list/object/items")).call())?;
            Ok(logins_in(list.data))
        })
    }

    /// One field of the login `id`, read when it is wanted rather than kept.
    pub fn field(&self, id: &str, field: Field) -> Result<String, Problem> {
        self.served(|bitwarden| {
            let path = format!("/object/{}/{}", field.path(), id);
            let answer: Value = bitwarden.answer(bitwarden.agent.get(bitwarden.address(&path)).call())?;
            match answer["data"].as_str().filter(|value| !value.is_empty()) {
                Some(value) => Ok(value.to_owned()),
                None => Err(Problem::Said(format!("the login has no {}", field.path()))),
            }
        })
    }

    /// Fetches what the vault has new, as after an item is added elsewhere.
    pub fn sync(&self) -> Result<(), Problem> {
        self.served(|bitwarden| {
            let sync =
                bitwarden.agent.post(bitwarden.address("/sync")).config().timeout_global(Some(SYNC_TIMEOUT)).build();
            bitwarden.answer::<IgnoredAny>(sync.send_empty()).map(|_| ())
        })
    }

    /// Runs `call`, starting `bw serve` and trying once more if nothing
    /// answered.
    fn served<T>(&self, call: impl Fn(&Self) -> Result<T, Problem>) -> Result<T, Problem> {
        match call(self) {
            Err(Problem::NotRunning) => {
                self.start_serve()?;
                call(self)
            }
            done => done,
        }
    }

    /// bw only sees an item added since its last sync, so a miss syncs once
    /// and looks again.
    fn find_token(&self, item: &str, synced: bool) -> Result<String, Problem> {
        let request = self.agent.get(self.address("/list/object/items")).query("search", item);
        let list: Value = self.answer(request.call())?;
        if let Some(token) = token_in(&list, item) {
            return Ok(token);
        }
        if synced {
            return Err(Problem::NoItem(item.to_owned()));
        }
        let sync = self.agent.post(self.address("/sync")).config().timeout_global(Some(SYNC_TIMEOUT)).build();
        self.answer::<IgnoredAny>(sync.send_empty())?;
        self.find_token(item, true)
    }

    pub fn unlock(&self, password: &str) -> Result<(), Problem> {
        let request = self.agent.post(self.address("/unlock"));
        self.answer::<IgnoredAny>(request.send_json(serde_json::json!({ "password": password }))).map(|_| ())
    }

    /// Reads `bw serve`'s answer, or says why there is none. A serve that is
    /// only slow, busy syncing a large vault, is running: starting another
    /// would fail on the taken port and wait for nothing.
    fn answer<T: DeserializeOwned + Default>(
        &self,
        reply: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<T, Problem> {
        let mut reply = match reply {
            Ok(reply) => reply,
            Err(ureq::Error::Timeout(_)) => return Err(Problem::Said("bw serve did not answer in time".into())),
            Err(_) => return Err(why_not_running()),
        };
        let envelope: Envelope<T> =
            reply.body_mut().read_json().map_err(|_| Problem::Said("an unreadable reply from bw serve".into()))?;
        envelope_data(envelope)
    }

    /// Starts `bw serve` in the background, where it outlives the program, and waits
    /// until it answers.
    fn start_serve(&self) -> Result<(), Problem> {
        let mut command = Command::new("bw");
        command
            .args(["serve", "--hostname", "127.0.0.1", "--port", &self.port.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_console(&mut command);
        let mut serve = command.spawn().map_err(|_| Problem::NotInstalled)?;
        // Waited for on a thread, so one that ends while this program runs
        // (one that found the port taken) is not left behind as a zombie.
        thread::spawn(move || serve.wait());
        let started = Instant::now();
        while started.elapsed() < START_WAIT {
            if self.agent.get(self.address("/status")).call().is_ok() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(250));
        }
        Err(why_not_running())
    }
}

fn envelope_data<T: Default>(envelope: Envelope<T>) -> Result<T, Problem> {
    if envelope.success {
        return Ok(envelope.data.unwrap_or_default());
    }
    let message = envelope.message.unwrap_or_default();
    let lower = message.to_lowercase();
    Err(if lower.contains("locked") {
        Problem::Locked
    } else if lower.contains("not logged in") {
        Problem::LoggedOut
    } else {
        Problem::Said(message)
    })
}

/// `bw serve` is down: an expired login logs bw out and ends serve, which only
/// `bw login` fixes, so tell that apart from a serve that is merely not running.
fn why_not_running() -> Problem {
    let mut command = Command::new("bw");
    command.arg("status").stdin(Stdio::null());
    hide_console(&mut command);
    match command.output() {
        Err(_) => Problem::NotInstalled,
        Ok(output) => {
            let status: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
            if status["status"] == "unauthenticated" { Problem::LoggedOut } else { Problem::NotRunning }
        }
    }
}

/// The token in a `/list/object/items` answer: the item named exactly `item`,
/// a Login's password or a Secure Note's text, trimmed.
fn token_in(list: &Value, item: &str) -> Option<String> {
    let items = list["data"].as_array()?;
    items.iter().filter(|found| found["name"] == item).find_map(|found| {
        let value = found["login"]["password"].as_str().or(found["notes"].as_str())?;
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

/// The logins among the listed items, sorted by name; cards, notes and
/// identities are left out.
fn logins_in(items: Vec<ListedItem>) -> Vec<Login> {
    let mut logins: Vec<Login> = items
        .into_iter()
        .filter_map(|item| {
            let login = item.login?;
            let uris = login.uris.unwrap_or_default().into_iter().filter_map(|uri| uri.uri).collect();
            Some(Login {
                id: item.id,
                name: item.name,
                username: login.username.unwrap_or_default(),
                uris,
                has_totp: login.totp.is_some(),
            })
        })
        .collect();
    logins.sort_by_key(|login| login.name.to_lowercase());
    logins
}

/// A program started from a window would otherwise flash a console on Windows.
/// An API token read from the vault when first needed and then kept in
/// memory only, by rLauncher, rTasks and rShelf alike.
#[derive(Debug, Default)]
pub struct Token(Option<String>);

impl Token {
    /// Calls `call` with the token, reading it from the item `item` first if
    /// it is not known. A token the service turns down (`refused`) is
    /// forgotten at once, so the next call reads the vault again rather than
    /// sending it once more. One that was known before this call may have
    /// been changed in the vault since, so it is read again at once and the
    /// call tried a second time; one just read would only come back the same.
    ///
    /// The outer error is the vault's, the inner one the call's.
    pub fn with<T, E>(
        &mut self,
        vault: &Bitwarden,
        item: &str,
        refused: impl Fn(&E) -> bool,
        mut call: impl FnMut(&str) -> Result<T, E>,
    ) -> Result<Result<T, E>, Problem> {
        let was_known = self.0.is_some();
        let outcome = call(self.read(vault, item)?);
        if !outcome.as_ref().is_err_and(&refused) {
            return Ok(outcome);
        }
        self.0 = None;
        if !was_known {
            return Ok(outcome);
        }
        let outcome = call(self.read(vault, item)?);
        if outcome.as_ref().is_err_and(&refused) {
            self.0 = None;
        }
        Ok(outcome)
    }

    /// Forgets the token, as when the config names another item.
    pub fn forget(&mut self) {
        self.0 = None;
    }

    pub fn is_known(&self) -> bool {
        self.0.is_some()
    }

    fn read(&mut self, vault: &Bitwarden, item: &str) -> Result<&str, Problem> {
        if self.0.is_none() {
            self.0 = Some(vault.token(item)?);
        }
        Ok(self.0.as_deref().unwrap_or_default())
    }
}

#[cfg(windows)]
fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_command: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;

    use fake_server::{FakeServer, Reply};

    fn listed(items: Value) -> Value {
        serde_json::json!({ "success": true, "data": { "object": "list", "data": items } })
    }

    fn token_list(token: &str) -> Reply {
        Reply::json(200, listed(serde_json::json!([{ "name": "Token", "notes": token }])))
    }

    #[test]
    fn a_token_is_read_once_and_kept() {
        let server = FakeServer::start(vec![token_list("t")]);
        let (vault, mut token) = (Bitwarden::new(server.port()), Token::default());
        for _ in 0..2 {
            let used = token.with(&vault, "Token", |_: &()| true, |token| Ok(token.to_owned()));
            assert_eq!(used, Ok(Ok("t".to_owned())));
        }
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn a_known_token_turned_down_is_read_again_once() {
        let server = FakeServer::start(vec![token_list("old"), token_list("new")]);
        let (vault, mut token) = (Bitwarden::new(server.port()), Token::default());
        let mut sent = Vec::new();
        let mut call = |token: &str| {
            sent.push(token.to_owned());
            if sent.len() == 2 { Err("refused") } else { Ok(()) }
        };
        assert_eq!(token.with(&vault, "Token", |_| true, &mut call), Ok(Ok(())));
        assert_eq!(token.with(&vault, "Token", |_| true, &mut call), Ok(Ok(())));
        assert_eq!(sent, ["old", "old", "new"]);
    }

    #[test]
    fn a_token_turned_down_as_soon_as_it_is_read_is_forgotten() {
        let server = FakeServer::start(vec![token_list("bad"), token_list("good")]);
        let (vault, mut token) = (Bitwarden::new(server.port()), Token::default());
        let refused = |problem: &&str| *problem == "refused";
        let first = token.with(&vault, "Token", refused, |token| if token == "bad" { Err("refused") } else { Ok(()) });
        assert_eq!(first, Ok(Err("refused")));
        assert!(!token.is_known());
        let second = token.with(&vault, "Token", refused, |token| if token == "bad" { Err("refused") } else { Ok(()) });
        assert_eq!(second, Ok(Ok(())));
        assert_eq!(server.requests().len(), 2);
    }

    #[test]
    fn a_failure_that_is_not_a_refusal_keeps_the_token() {
        let server = FakeServer::start(vec![token_list("t")]);
        let (vault, mut token) = (Bitwarden::new(server.port()), Token::default());
        assert_eq!(token.with(&vault, "Token", |_| false, |_| Err::<(), _>("offline")), Ok(Err("offline")));
        assert!(token.is_known());
    }

    #[test]
    fn the_token_is_a_logins_password_or_a_notes_text() {
        let login = listed(serde_json::json!([
            { "name": "Todoist API token (old)", "login": { "password": "wrong" } },
            { "name": "Todoist API token", "login": { "password": " abc \n" } },
        ]));
        assert_eq!(token_in(&login["data"], "Todoist API token").as_deref(), Some("abc"));
        let note = listed(serde_json::json!([{ "name": "Todoist API token", "notes": "xyz", "login": null }]));
        assert_eq!(token_in(&note["data"], "Todoist API token").as_deref(), Some("xyz"));
        let empty = listed(serde_json::json!([{ "name": "Todoist API token", "notes": "  " }]));
        assert_eq!(token_in(&empty["data"], "Todoist API token"), None);
    }

    #[test]
    fn a_failed_answer_says_whether_the_vault_is_locked_or_logged_out() {
        let failed = |message: &str| Envelope::<Value> { success: false, message: Some(message.into()), data: None };
        assert_eq!(envelope_data(failed("Vault is locked.")), Err(Problem::Locked));
        assert_eq!(envelope_data(failed("You are not logged in.")), Err(Problem::LoggedOut));
        assert_eq!(
            envelope_data(failed("Invalid master password.")),
            Err(Problem::Said("Invalid master password.".into()))
        );
    }

    #[test]
    fn a_missing_item_is_looked_for_again_after_one_sync() {
        let server = FakeServer::start(vec![
            Reply::json(200, listed(serde_json::json!([]))),
            Reply::json(200, serde_json::json!({ "success": true, "data": {} })),
            Reply::json(200, listed(serde_json::json!([{ "name": "Todoist API token", "notes": "t0k" }]))),
        ]);
        let token = Bitwarden::new(server.port()).token("Todoist API token").unwrap();
        assert_eq!(token, "t0k");
        let targets: Vec<_> = server.requests().into_iter().map(|request| request.target).collect();
        let list = "/list/object/items?search=Todoist%20API%20token";
        assert_eq!(targets, [list, "/sync", list]);
    }

    #[test]
    fn an_item_still_missing_after_the_sync_is_reported() {
        let server = FakeServer::start(vec![
            Reply::json(200, listed(serde_json::json!([]))),
            Reply::json(200, serde_json::json!({ "success": true })),
            Reply::json(200, listed(serde_json::json!([]))),
        ]);
        assert_eq!(Bitwarden::new(server.port()).token("Token"), Err(Problem::NoItem("Token".into())));
    }

    #[test]
    fn a_locked_vault_answers_with_a_400_and_is_reported_as_locked() {
        let server = FakeServer::start(vec![Reply::json(
            400,
            serde_json::json!({ "success": false, "message": "Vault is locked." }),
        )]);
        assert_eq!(Bitwarden::new(server.port()).token("Token"), Err(Problem::Locked));
    }

    #[test]
    fn logins_are_listed_by_name_without_their_passwords_or_other_kinds_of_item() {
        let server = FakeServer::start(vec![Reply::json(
            200,
            listed(serde_json::json!([
                { "id": "2", "name": "github", "type": 1, "login": {
                    "username": "me", "password": "secret", "totp": "otpauth://x",
                    "uris": [{ "match": null, "uri": "https://github.com" }, { "uri": null }] } },
                { "id": "1", "name": "Bank", "type": 1, "login": { "username": null, "password": "p", "totp": null } },
                { "id": "3", "name": "Passport", "type": 2, "notes": "x", "login": null },
            ])),
        )]);
        let logins = Bitwarden::new(server.port()).logins().unwrap();
        let bank =
            Login { id: "1".into(), name: "Bank".into(), username: String::new(), uris: vec![], has_totp: false };
        let github = Login {
            id: "2".into(),
            name: "github".into(),
            username: "me".into(),
            uris: vec!["https://github.com".into()],
            has_totp: true,
        };
        assert_eq!(logins, [bank, github]);
        assert!(!format!("{logins:?}").contains("secret"));
    }

    #[test]
    fn a_field_is_read_on_its_own_when_it_is_wanted() {
        let string =
            |value: &str| serde_json::json!({ "success": true, "data": { "object": "string", "data": value } });
        let server = FakeServer::start(vec![Reply::json(200, string("hunter2")), Reply::json(200, string("123456"))]);
        let bitwarden = Bitwarden::new(server.port());
        assert_eq!(bitwarden.field("abc", Field::Password).as_deref(), Ok("hunter2"));
        assert_eq!(bitwarden.field("abc", Field::Totp).as_deref(), Ok("123456"));
        let targets: Vec<_> = server.requests().into_iter().map(|request| request.target).collect();
        assert_eq!(targets, ["/object/password/abc", "/object/totp/abc"]);
    }

    #[test]
    fn an_empty_field_is_reported() {
        let server = FakeServer::start(vec![Reply::json(
            200,
            serde_json::json!({ "success": true, "data": { "object": "string", "data": "" } }),
        )]);
        let problem = Bitwarden::new(server.port()).field("abc", Field::Username).unwrap_err();
        assert_eq!(problem, Problem::Said("the login has no username".into()));
    }

    #[test]
    fn a_serve_too_slow_to_answer_is_not_taken_for_one_that_is_not_running() {
        // Connections wait in the backlog and are never answered.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let bitwarden = Bitwarden::answering_within(port, Duration::from_millis(200));
        assert_eq!(bitwarden.unlock("hunter2"), Err(Problem::Said("bw serve did not answer in time".into())));
    }

    #[test]
    fn unlocking_sends_the_password_to_bw_serve() {
        let server = FakeServer::start(vec![Reply::json(200, serde_json::json!({ "success": true, "data": {} }))]);
        Bitwarden::new(server.port()).unlock("hunter2").unwrap();
        let request = &server.requests()[0];
        assert_eq!((request.method.as_str(), request.target.as_str()), ("POST", "/unlock"));
        assert_eq!(serde_json::from_str::<Value>(&request.body).unwrap(), serde_json::json!({ "password": "hunter2" }));
    }
}
