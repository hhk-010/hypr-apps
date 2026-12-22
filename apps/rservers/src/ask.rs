//! The two ways rServers asks a server: a program's output (systemctl,
//! tailscale, ss), cut off after a while as servers.py's `run` is, and a plain
//! HTTP GET to a port on this machine, which is `None` for anything but a 2xx
//! answer, as servers.py's `fetch` is.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// servers.py gives a program five seconds and a server two.
pub const PROGRAM_TIMEOUT: Duration = Duration::from_secs(5);
pub const SERVER_TIMEOUT: Duration = Duration::from_secs(2);

/// What `program` printed on stdout, or nothing if it could not start or
/// took longer than `timeout`; a failing exit still gives its output, since
/// `systemctl show` answers for units that are not there.
pub fn output(program: &Path, arguments: &[&str], timeout: Duration) -> String {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let Ok(mut child) = spawn(&mut command) else { return String::new() };
    let Some(mut stdout) = child.stdout.take() else { return String::new() };
    let reader = thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return String::new();
            }
        }
    }
    // The release profile aborts on a panic, so the reader cannot have left one.
    reader.join().expect("the output reader panicked")
}

/// Starts `command`, trying again for a moment while its file is busy: a
/// script just written can still be open in a process another thread is
/// starting at that moment, which Linux refuses to run.
pub fn spawn(command: &mut Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match command.spawn() {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                tries += 1;
                thread::sleep(Duration::from_millis(25));
            }
            result => return result,
        }
    }
}

/// Plain HTTP to this machine's servers. No proxy: every address is local,
/// and a proxy from the environment would only get in the way.
#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
}

impl Default for Http {
    fn default() -> Self {
        Self::new(SERVER_TIMEOUT)
    }
}

impl Http {
    pub fn new(timeout: Duration) -> Self {
        let config = ureq::Agent::config_builder().timeout_global(Some(timeout)).proxy(None).build();
        Self { agent: config.into() }
    }

    /// The body of a 2xx answer, or `None` for anything else.
    pub fn text(&self, address: &str, api_key: Option<&str>) -> Option<String> {
        let mut request = self.agent.get(address);
        if let Some(key) = api_key {
            request = request.header("X-Api-Key", key);
        }
        request.call().ok()?.body_mut().read_to_string().ok()
    }

    /// The JSON of a 2xx answer, or `None`, as servers.py's `fetch_json`.
    pub fn json(&self, address: &str) -> Option<serde_json::Value> {
        self.json_with_key(address, None)
    }

    pub fn json_with_key(&self, address: &str, api_key: Option<&str>) -> Option<serde_json::Value> {
        serde_json::from_str(&self.text(address, api_key)?).ok().filter(|value: &serde_json::Value| !value.is_null())
    }
}

#[cfg(test)]
mod tests {
    use fake_server::{FakeServer, Reply};
    use serde_json::json;

    use super::*;
    use crate::testing::script;

    #[test]
    fn a_programs_output_is_kept_even_when_it_fails() {
        let folder = tempfile::tempdir().unwrap();
        let program = script(folder.path(), "say", "echo \"$@\"; exit 3");
        assert_eq!(output(&program, &["one", "two"], PROGRAM_TIMEOUT), "one two\n");
    }

    #[test]
    fn a_program_that_hangs_or_is_missing_gives_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let program = script(folder.path(), "hang", "echo early; exec sleep 10");
        let started = Instant::now();
        assert_eq!(output(&program, &[], Duration::from_millis(200)), "");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(output(&folder.path().join("missing"), &[], PROGRAM_TIMEOUT), "");
    }

    #[test]
    fn only_a_2xx_answer_counts() {
        let server = FakeServer::start(vec![Reply::json(200, json!({"a": 1})), Reply::json(404, json!({"a": 2}))]);
        let http = Http::default();
        assert_eq!(http.json(&format!("{}/x", server.address())), Some(json!({"a": 1})));
        assert_eq!(http.json(&format!("{}/x", server.address())), None);
        assert_eq!(http.json(&FakeServer::closed_address()), None);
    }

    #[test]
    fn an_api_key_goes_in_its_header() {
        let server = FakeServer::start(vec![Reply::json(200, json!([]))]);
        Http::default().json_with_key(&format!("{}/api/v3/queue", server.address()), Some("abc"));
        assert_eq!(server.requests()[0].header("x-api-key"), Some("abc"));
    }
}
