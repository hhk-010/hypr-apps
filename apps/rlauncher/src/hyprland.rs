//! Talks to Hyprland through its two sockets: one takes a request and answers
//! it, the other sends a line for each thing that happens. Hyprland 0.57
//! reads its config as Lua, and so does its socket: binds, window rules and
//! dispatchers are Lua expressions, sent with `eval` or `dispatch`.

use std::env;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// A request is answered at once; this only guards against a Hyprland that
/// has stopped answering.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);
/// Hyprland joins the answers of a batch with this.
const BATCH_SEPARATOR: &str = "\n\n\n";

/// The folder of the running Hyprland's sockets, or `None` outside Hyprland.
pub fn socket_folder() -> Option<PathBuf> {
    let signature = env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|signature| !signature.is_empty())?;
    let runtime = env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    Some(runtime.unwrap_or_else(|| PathBuf::from("/tmp")).join("hypr").join(signature))
}

pub fn is_running() -> bool {
    socket_folder().is_some_and(|folder| folder.join(".socket.sock").exists())
}

/// One connection to the request socket.
#[derive(Debug, Clone)]
pub struct Hyprland {
    folder: PathBuf,
}

impl Hyprland {
    /// The running Hyprland, or an error that says rLauncher needs one.
    pub fn connect() -> Result<Self> {
        let folder = socket_folder().context("Hyprland is not running: rLauncher needs it on Linux")?;
        Ok(Self { folder })
    }

    #[cfg(test)]
    pub fn at(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Sends one request and returns the whole answer.
    pub fn request(&self, request: &str) -> Result<String> {
        let mut socket =
            UnixStream::connect(self.folder.join(".socket.sock")).context("Hyprland's socket is closed")?;
        socket.set_read_timeout(Some(ANSWER_TIMEOUT))?;
        socket.write_all(request.as_bytes())?;
        let mut answer = String::new();
        socket.read_to_string(&mut answer).context("Hyprland did not answer")?;
        Ok(answer)
    }

    /// Asks for one of Hyprland's lists, such as `clients` or `monitors`.
    pub fn json(&self, what: &str) -> Result<Value> {
        let answer = self.request(&format!("j/{what}"))?;
        serde_json::from_str(&answer).with_context(|| format!("Hyprland's {what} were not JSON: {answer}"))
    }

    /// Runs a dispatcher, written as a Lua expression such as
    /// `hl.dsp.focus({ window = 'address:0x1' })`.
    pub fn dispatch(&self, expression: &str) -> Result<()> {
        expect_ok(&self.request(&format!("dispatch {expression}"))?)
    }

    /// Runs a piece of Lua in Hyprland's config state, as a bind or a window
    /// rule in the config file would.
    pub fn eval(&self, code: &str) -> Result<()> {
        expect_ok(&self.request(&format!("eval {code}"))?)
    }

    /// Runs several dispatchers in one go, so a window is moved, sized and
    /// focused without a frame in between.
    pub fn dispatch_all(&self, expressions: &[String]) -> Result<()> {
        if expressions.is_empty() {
            return Ok(());
        }
        let requests: Vec<String> = expressions.iter().map(|expression| format!("dispatch {expression}")).collect();
        let answer = self.request(&batch(&requests))?;
        answer.split(BATCH_SEPARATOR).try_for_each(expect_ok)
    }
}

/// Opens the event socket. Each line is `event>>data`.
pub fn events() -> Result<impl BufRead> {
    let folder = socket_folder().context("Hyprland is not running")?;
    let socket = UnixStream::connect(folder.join(".socket2.sock")).context("Hyprland's event socket is closed")?;
    Ok(BufReader::new(socket))
}

/// Hyprland answers `ok` to anything that worked. Anything else is what went
/// wrong, often a Lua error.
fn expect_ok(answer: &str) -> Result<()> {
    match answer.trim() {
        "ok" | "" => Ok(()),
        problem => bail!("Hyprland: {problem}"),
    }
}

/// Hyprland splits a batch on `;`, so a semicolon inside one request is
/// written `\;`, and a backslash `\\`.
fn batch(requests: &[String]) -> String {
    let escaped: Vec<String> =
        requests.iter().map(|request| request.replace('\\', r"\\").replace(';', r"\;")).collect();
    format!("[[BATCH]]{}", escaped.join(";"))
}

/// A Lua string literal holding exactly `text`.
pub fn lua_string(text: &str) -> String {
    let mut literal = String::with_capacity(text.len() + 2);
    literal.push('\'');
    for character in text.chars() {
        match character {
            '\\' => literal.push_str(r"\\"),
            '\'' => literal.push_str(r"\'"),
            '\n' => literal.push_str(r"\n"),
            '\r' => literal.push_str(r"\r"),
            '\0' => literal.push_str(r"\0"),
            _ => literal.push(character),
        }
    }
    literal.push('\'');
    literal
}

/// A window as Hyprland names it in a dispatcher.
pub fn window_selector(address: &str) -> String {
    lua_string(&format!("address:{address}"))
}

#[cfg(test)]
pub mod tests {
    use std::os::unix::net::UnixListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use super::*;

    /// A stand-in for Hyprland's request socket: it records each request and
    /// answers from `answer`.
    pub struct FakeHyprland {
        pub hyprland: Hyprland,
        pub requests: Arc<Mutex<Vec<String>>>,
        _folder: tempfile::TempDir,
    }

    impl FakeHyprland {
        pub fn start(answer: impl Fn(&str) -> String + Send + 'static) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let listener = UnixListener::bind(folder.path().join(".socket.sock")).unwrap();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let recorded = Arc::clone(&requests);
            thread::spawn(move || {
                for mut socket in listener.incoming().map_while(Result::ok) {
                    let mut buffer = [0u8; 64 * 1024];
                    let read = socket.read(&mut buffer).unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                    let _ = socket.write_all(answer(&request).as_bytes());
                    recorded.lock().unwrap().push(request);
                }
            });
            Self { hyprland: Hyprland::at(folder.path().to_owned()), requests, _folder: folder }
        }

        pub fn requests(&self) -> Vec<String> {
            self.requests.lock().unwrap().clone()
        }
    }

    #[test]
    fn lua_strings_survive_quotes_and_backslashes() {
        assert_eq!(lua_string("plain"), "'plain'");
        assert_eq!(lua_string(r"it's C:\x"), r"'it\'s C:\\x'");
        assert_eq!(lua_string("two\nlines"), r"'two\nlines'");
    }

    #[test]
    fn a_batch_escapes_what_hyprland_splits_on() {
        let requests = ["dispatch a(';')".to_owned(), r"eval b('\\')".to_owned()];
        assert_eq!(batch(&requests), r"[[BATCH]]dispatch a('\;');eval b('\\\\')");
    }

    #[test]
    fn an_answer_other_than_ok_is_an_error() {
        assert!(expect_ok("ok\n").is_ok());
        let problem = expect_ok("error: no such window").unwrap_err().to_string();
        assert!(problem.contains("no such window"), "{problem}");
    }

    #[test]
    fn requests_reach_the_socket_and_answers_come_back() {
        let fake = FakeHyprland::start(|request| match request {
            "j/monitors" => r#"[{"name":"DP-1"}]"#.to_owned(),
            "[[BATCH]]dispatch a;dispatch b" => "ok\n\n\nerror: b failed".to_owned(),
            _ => "ok".to_owned(),
        });
        assert_eq!(fake.hyprland.json("monitors").unwrap()[0]["name"], "DP-1");
        fake.hyprland.dispatch("hl.dsp.focus({})").unwrap();
        let failed = fake.hyprland.dispatch_all(&["a".to_owned(), "b".to_owned()]).unwrap_err();
        assert!(failed.to_string().contains("b failed"));
        assert_eq!(fake.requests(), ["j/monitors", "dispatch hl.dsp.focus({})", "[[BATCH]]dispatch a;dispatch b"]);
    }
}
