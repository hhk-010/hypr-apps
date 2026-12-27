//! The apps' API tokens, from Bitwarden Secrets Manager through `bws`, its
//! command line tool. Unlike the vault it never asks for the master password:
//! `bws` signs in with an access token of a machine account that can read
//! only these secrets, kept in the desktop's keyring, which opens when you
//! log in.
//!
//! Nothing is written to disk: a secret lives in a [`Token`], in memory,
//! which also decides when it is read again.

use std::fmt;
use std::io::ErrorKind;
use std::process::{Command, Output, Stdio};

use serde::Deserialize;

/// Where the keyring keeps the access token, as `secret-tool` names it.
const KEYRING_ENTRY: [&str; 4] = ["service", "bws", "account", "desktop"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The keyring holds no access token.
    NoAccessToken,
    NotInstalled(&'static str),
    /// No secret by this name that the machine account can read.
    NoSecret(String),
    /// What `bws` said, such as that it could not reach Bitwarden.
    Said(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::NoAccessToken => {
                write!(
                    f,
                    "The keyring has no Secrets Manager access token: run secret-tool store --label=\"bws desktop\" {}",
                    KEYRING_ENTRY.join(" ")
                )
            }
            Problem::NotInstalled(program) => write!(f, "{program} isn't installed"),
            Problem::NoSecret(name) => write!(f, "No secret named \"{name}\" in Bitwarden Secrets Manager"),
            Problem::Said(message) => write!(f, "Bitwarden Secrets Manager: {message}"),
        }
    }
}

/// How a secret is read by its name: `bws`, or a test's stand-in.
type Read = Box<dyn Fn(&str) -> Result<String, Problem> + Send>;

pub struct Secrets(Read);

impl Default for Secrets {
    fn default() -> Self {
        Self::read_by(read)
    }
}

impl Secrets {
    /// Secrets read some other way, for tests.
    pub fn read_by(read: impl Fn(&str) -> Result<String, Problem> + Send + 'static) -> Self {
        Self(Box::new(read))
    }

    pub fn get(&self, name: &str) -> Result<String, Problem> {
        (self.0)(name)
    }
}

/// A secret as `bws secret list` prints it.
#[derive(Deserialize)]
struct Listed {
    key: String,
    value: String,
}

fn read(name: &str) -> Result<String, Problem> {
    let found = output(Command::new("secret-tool").arg("lookup").args(KEYRING_ENTRY), "secret-tool")?;
    let access_token = String::from_utf8_lossy(&found.stdout).trim().to_owned();
    if access_token.is_empty() {
        return Err(Problem::NoAccessToken);
    }
    // In the environment, which only your own programs can read; a command
    // line shows in every user's process list.
    let mut bws = Command::new("bws");
    bws.args(["secret", "list", "--output", "json", "--color", "no"]).env("BWS_ACCESS_TOKEN", access_token);
    let listed = output(&mut bws, "bws")?;
    if !listed.status.success() {
        return Err(Problem::Said(cause(&String::from_utf8_lossy(&listed.stderr))));
    }
    secret_in(&listed.stdout, name)
}

fn output(command: &mut Command, program: &'static str) -> Result<Output, Problem> {
    command.stdin(Stdio::null()).output().map_err(|error| match error.kind() {
        ErrorKind::NotFound => Problem::NotInstalled(program),
        _ => Problem::Said(format!("{program} would not start: {error}")),
    })
}

fn secret_in(json: &[u8], name: &str) -> Result<String, Problem> {
    let listed: Vec<Listed> =
        serde_json::from_slice(json).map_err(|_| Problem::Said("an unreadable reply from bws".to_owned()))?;
    let value = listed.into_iter().find(|secret| secret.key == name).map(|secret| secret.value.trim().to_owned());
    value.filter(|value| !value.is_empty()).ok_or_else(|| Problem::NoSecret(name.to_owned()))
}

/// The reason in what `bws` prints when it fails: a numbered list from what
/// it was doing down to what went wrong, then where in its code that was.
fn cause(stderr: &str) -> String {
    let mut numbered = stderr.lines().filter_map(|line| {
        let (number, reason) = line.trim().split_once(": ")?;
        number.parse::<u32>().is_ok().then_some(reason)
    });
    let last = numbered.next_back().or_else(|| stderr.lines().map(str::trim).find(|line| !line.is_empty()));
    last.unwrap_or("bws failed without saying why").to_owned()
}

/// An API token read from Secrets Manager when first needed and then kept in
/// memory only, by rLauncher, rTasks and rLibrary alike.
#[derive(Debug, Default)]
pub struct Token(Option<String>);

impl Token {
    /// Calls `call` with the token, reading it from the secret `name` first
    /// if it is not known. A token the service turns down (`refused`) is
    /// forgotten at once, so the next call reads the secret again rather than
    /// sending it once more. One that was known before this call may have
    /// been changed since, so it is read again at once and the call tried a
    /// second time; one just read would only come back the same.
    ///
    /// The outer error is Secrets Manager's, the inner one the call's.
    pub fn with<T, E>(
        &mut self,
        secrets: &Secrets,
        name: &str,
        refused: impl Fn(&E) -> bool,
        mut call: impl FnMut(&str) -> Result<T, E>,
    ) -> Result<Result<T, E>, Problem> {
        let was_known = self.0.is_some();
        let outcome = call(self.read(secrets, name)?);
        if !outcome.as_ref().is_err_and(&refused) {
            return Ok(outcome);
        }
        self.0 = None;
        if !was_known {
            return Ok(outcome);
        }
        let outcome = call(self.read(secrets, name)?);
        if outcome.as_ref().is_err_and(&refused) {
            self.0 = None;
        }
        Ok(outcome)
    }

    /// Forgets the token, as when the config names another secret.
    pub fn forget(&mut self) {
        self.0 = None;
    }

    pub fn is_known(&self) -> bool {
        self.0.is_some()
    }

    fn read(&mut self, secrets: &Secrets, name: &str) -> Result<&str, Problem> {
        if self.0.is_none() {
            self.0 = Some(secrets.get(name)?);
        }
        Ok(self.0.as_deref().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Secrets that hand out `values` in turn, and how many were read.
    fn secrets(values: &[&str]) -> (Secrets, Arc<Mutex<usize>>) {
        let values: Vec<String> = values.iter().map(|value| (*value).to_owned()).collect();
        let read = Arc::new(Mutex::new(0));
        let count = Arc::clone(&read);
        let secrets = Secrets::read_by(move |name| {
            assert_eq!(name, "Token");
            let mut count = count.lock().unwrap();
            *count += 1;
            Ok(values[*count - 1].clone())
        });
        (secrets, read)
    }

    #[test]
    fn a_token_is_read_once_and_kept() {
        let ((secrets, read), mut token) = (secrets(&["t"]), Token::default());
        for _ in 0..2 {
            let used = token.with(&secrets, "Token", |_: &()| true, |token| Ok(token.to_owned()));
            assert_eq!(used, Ok(Ok("t".to_owned())));
        }
        assert_eq!(*read.lock().unwrap(), 1);
    }

    #[test]
    fn a_known_token_turned_down_is_read_again_once() {
        let ((secrets, _), mut token) = (secrets(&["old", "new"]), Token::default());
        let mut sent = Vec::new();
        let mut call = |token: &str| {
            sent.push(token.to_owned());
            if sent.len() == 2 { Err("refused") } else { Ok(()) }
        };
        assert_eq!(token.with(&secrets, "Token", |_| true, &mut call), Ok(Ok(())));
        assert_eq!(token.with(&secrets, "Token", |_| true, &mut call), Ok(Ok(())));
        assert_eq!(sent, ["old", "old", "new"]);
    }

    #[test]
    fn a_token_turned_down_as_soon_as_it_is_read_is_forgotten() {
        let ((secrets, read), mut token) = (secrets(&["bad", "good"]), Token::default());
        let refused = |problem: &&str| *problem == "refused";
        let call = |token: &str| if token == "bad" { Err("refused") } else { Ok(()) };
        assert_eq!(token.with(&secrets, "Token", refused, call), Ok(Err("refused")));
        assert!(!token.is_known());
        assert_eq!(token.with(&secrets, "Token", refused, call), Ok(Ok(())));
        assert_eq!(*read.lock().unwrap(), 2);
    }

    #[test]
    fn a_failure_that_is_not_a_refusal_keeps_the_token() {
        let ((secrets, _), mut token) = (secrets(&["t"]), Token::default());
        assert_eq!(token.with(&secrets, "Token", |_| false, |_| Err::<(), _>("offline")), Ok(Err("offline")));
        assert!(token.is_known());
    }

    #[test]
    fn a_secret_is_found_by_its_whole_name_and_trimmed() {
        let listed = br#"[
            { "id": "1", "key": "Todoist API token (old)", "value": "wrong", "note": "" },
            { "id": "2", "key": "Todoist API token", "value": " abc \n", "note": "" },
            { "id": "3", "key": "Empty", "value": " ", "note": "" }
        ]"#;
        assert_eq!(secret_in(listed, "Todoist API token").as_deref(), Ok("abc"));
        assert_eq!(secret_in(listed, "Empty"), Err(Problem::NoSecret("Empty".into())));
        assert_eq!(secret_in(b"[]", "Token"), Err(Problem::NoSecret("Token".into())));
        assert!(matches!(secret_in(b"<html>", "Token"), Err(Problem::Said(_))));
    }

    #[test]
    fn a_failure_is_told_by_its_last_cause() {
        let stderr = "Error: \n   0: builder error for url (http://x)\n   1: URL scheme is not allowed\n\n\
                      Location:\n   crates/bws/src/main.rs:107\n\nBacktrace omitted. Run with RUST_BACKTRACE=1\n";
        assert_eq!(cause(stderr), "URL scheme is not allowed");
        assert_eq!(cause("error: unexpected argument\n"), "error: unexpected argument");
        assert_eq!(cause(""), "bws failed without saying why");
    }
}
