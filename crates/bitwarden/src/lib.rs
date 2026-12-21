//! The Bitwarden vault through `bw serve`, the local API of Bitwarden's
//! command line tool: rTasks' Todoist token, and rLauncher's passwords.
//! Nothing is written to disk: what is read lives in the caller's memory.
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

/// `bw serve`'s envelope around every answer.
#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    data: Value,
}

pub struct Bitwarden {
    agent: ureq::Agent,
    port: u16,
}

impl Bitwarden {
    pub fn new(port: u16) -> Self {
        // `bw serve` answers a failure with a 400 and the reason in the body.
        let config =
            ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(LOCAL_TIMEOUT)).build();
        Self { agent: config.into(), port }
    }

    fn address(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// The token kept in the item called `item`, starting `bw serve` first if
    /// nothing answers.
    pub fn token(&self, item: &str) -> Result<String, Problem> {
        match self.find_token(item, false) {
            Err(Problem::NotRunning) => {
                self.start_serve()?;
                self.find_token(item, false)
            }
            found => found,
        }
    }

    /// bw only sees an item added since its last sync, so a miss syncs once
    /// and looks again.
    fn find_token(&self, item: &str, synced: bool) -> Result<String, Problem> {
        let request = self.agent.get(self.address("/list/object/items")).query("search", item);
        let list = self.answer(request.call())?;
        if let Some(token) = token_in(&list, item) {
            return Ok(token);
        }
        if synced {
            return Err(Problem::NoItem(item.to_owned()));
        }
        let sync = self.agent.post(self.address("/sync")).config().timeout_global(Some(SYNC_TIMEOUT)).build();
        self.answer(sync.send_empty())?;
        self.find_token(item, true)
    }

    pub fn unlock(&self, password: &str) -> Result<(), Problem> {
        let request = self.agent.post(self.address("/unlock"));
        self.answer(request.send_json(serde_json::json!({ "password": password }))).map(|_| ())
    }

    /// Reads `bw serve`'s answer, or says why there is none.
    fn answer(&self, reply: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, Problem> {
        let Ok(mut reply) = reply else { return Err(why_not_running()) };
        let envelope: Envelope =
            reply.body_mut().read_json().map_err(|_| Problem::Said("an unreadable reply from bw serve".into()))?;
        envelope_data(envelope)
    }

    /// Starts `bw serve` in the background, where it outlives rTasks, and waits
    /// until it answers.
    fn start_serve(&self) -> Result<(), Problem> {
        let mut command = Command::new("bw");
        command
            .args(["serve", "--hostname", "127.0.0.1", "--port", &self.port.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_console(&mut command);
        command.spawn().map_err(|_| Problem::NotInstalled)?;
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

fn envelope_data(envelope: Envelope) -> Result<Value, Problem> {
    if envelope.success {
        return Ok(envelope.data);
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

/// A program started from a window would otherwise flash a console on Windows.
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
        let failed = |message: &str| Envelope { success: false, message: Some(message.into()), data: Value::Null };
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
    fn unlocking_sends_the_password_to_bw_serve() {
        let server = FakeServer::start(vec![Reply::json(200, serde_json::json!({ "success": true, "data": {} }))]);
        Bitwarden::new(server.port()).unlock("hunter2").unwrap();
        let request = &server.requests()[0];
        assert_eq!((request.method.as_str(), request.target.as_str()), ("POST", "/unlock"));
        assert_eq!(serde_json::from_str::<Value>(&request.body).unwrap(), serde_json::json!({ "password": "hunter2" }));
    }
}
