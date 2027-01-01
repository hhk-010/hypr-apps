//! Tells the phones: a thread that looks at the sessions and the finished
//! downloads while any phone's bell is on, and sends what `news` finds worth
//! a buzz through each phone's push service.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::config;
use crate::feed::unix_milliseconds;
use crate::news::{self, Notice, Waits};
use crate::push::{self, Subscription};
use crate::server::Remote;

/// Between two looks at rAgents' state file.
const LOOK: Duration = Duration::from_secs(2);
/// Between two questions to qBittorrent.
const ASK: Duration = Duration::from_secs(30);
/// Seconds: a download older than this is no news, however long rRemote was off.
const NEWS: u64 = 24 * 60 * 60;
/// Seconds the push service keeps a message for a phone that is off.
const KEPT: &str = "14400";
const TIMEOUT: Duration = Duration::from_secs(10);

/// The way to a push service, which the tests replace.
pub trait Post: Send + Sync {
    /// The status it answered with.
    fn post(&self, address: &str, authorization: &str, body: &[u8]) -> Result<u16, String>;
}

pub struct Https {
    agent: ureq::Agent,
}

impl Default for Https {
    fn default() -> Self {
        // A push service has no reason to send this PC to another address.
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .max_redirects(0)
            .https_only(true)
            .user_agent("rRemote")
            .build();
        Self { agent: config.into() }
    }
}

impl Post for Https {
    fn post(&self, address: &str, authorization: &str, body: &[u8]) -> Result<u16, String> {
        let request = self
            .agent
            .post(address)
            .header("Authorization", authorization)
            .header("Content-Type", "application/octet-stream")
            .header("Content-Encoding", "aes128gcm")
            .header("TTL", KEPT)
            // Wakes a phone that is asleep in a pocket.
            .header("Urgency", "high");
        request.send(body).map(|answer| answer.status().as_u16()).map_err(|error| error.to_string())
    }
}

/// Sends `notice` to one phone. One that is gone, as its app was removed or
/// its notifications were turned off, is forgotten.
pub fn send(remote: &Remote, phone: &Subscription, notice: &Notice) -> Result<(), String> {
    let message = serde_json::to_vec(notice).map_err(|error| error.to_string())?;
    let body = push::encrypt(&phone.keys, &message)?;
    let authorization = remote.devices.signer.authorization(&phone.endpoint, unix_milliseconds() / 1000)?;
    match remote.post.post(&phone.endpoint, &authorization, &body)? {
        200..=299 => Ok(()),
        404 | 410 => {
            remote.devices.forget(&phone.endpoint)?;
            Err("The phone no longer takes notifications.".into())
        }
        status => Err(format!("The browser's push service refused the message ({status}).")),
    }
}

/// Watches from now on.
pub fn start(remote: Arc<Remote>, config: config::Notify) {
    thread::spawn(move || {
        let mut watch = Watch::new(config);
        loop {
            watch.look(&remote, unix_milliseconds());
            thread::sleep(LOOK);
        }
    });
}

struct Watch {
    config: config::Notify,
    waits: Waits,
    asked: Option<Instant>,
}

impl Watch {
    fn new(config: config::Notify) -> Self {
        Self { config, waits: Waits::default(), asked: None }
    }

    /// One look, at `now` in Unix milliseconds.
    fn look(&mut self, remote: &Remote, now: u64) {
        let phones = remote.devices.phones();
        if phones.is_empty() {
            self.waits = Waits::default();
            return;
        }
        let mut news = Vec::new();
        if self.config.waiting
            // A state file that cannot be read is said on the page.
            && let Ok(agents) = agents::read(&remote.state_file)
        {
            news.extend(self.waits.news(&agents.rows, now, self.config.waiting_after_seconds.saturating_mul(1000)));
        }
        if self.config.downloads && self.asked.is_none_or(|asked| asked.elapsed() >= ASK) {
            self.asked = Some(Instant::now());
            news.extend(finished(remote, now / 1000));
        }
        for notice in &news {
            for phone in &phones {
                if let Err(problem) = send(remote, phone, notice) {
                    eprintln!("rRemote: a notification was not sent: {problem}");
                }
            }
        }
    }
}

fn finished(remote: &Remote, now: u64) -> Vec<Notice> {
    let Some(finished) = remote.servers.finished() else { return Vec::new() };
    let kept = remote.devices.downloads_since();
    let (news, since) = news::downloads(&finished, kept.max(now.saturating_sub(NEWS)), now);
    // Written down first: a message lost to a crash is better than one on every start.
    if !news.is_empty()
        && let Err(problem) = remote.devices.downloads_told(since)
    {
        eprintln!("rRemote: {problem}");
        return Vec::new();
    }
    news
}

#[cfg(test)]
pub mod tests {
    use std::fs;
    use std::sync::Mutex;

    use fake_server::{FakeServer, Reply};
    use serde_json::json;

    use super::*;
    use crate::access::Door;
    use crate::devices::Devices;
    use crate::feed::{Projects, Servers};
    use crate::push::tests::phone;
    use crate::vault::Vault;

    /// A push service that answers every message with one status and keeps the addresses.
    pub struct Recorder {
        pub status: u16,
        pub sent: Mutex<Vec<String>>,
    }

    impl Recorder {
        pub fn answering(status: u16) -> Arc<Self> {
            Arc::new(Self { status, sent: Mutex::default() })
        }

        pub fn sent(&self) -> usize {
            self.sent.lock().unwrap().len()
        }
    }

    impl Post for Arc<Recorder> {
        fn post(&self, address: &str, authorization: &str, body: &[u8]) -> Result<u16, String> {
            assert!(authorization.starts_with("vapid t=") && body.len() > 100);
            self.sent.lock().unwrap().push(address.to_owned());
            Ok(self.status)
        }
    }

    /// rRemote with its files in `folder`, sending through `recorder`.
    pub fn remote(folder: &tempfile::TempDir, tailscale: std::path::PathBuf, recorder: &Arc<Recorder>) -> Remote {
        Remote {
            door: Door::new(tailscale, vec!["wife@example.com".to_owned()]),
            state_file: folder.path().join("state.json"),
            servers: Servers::new(folder.path().join("rServers.toml")),
            projects: Projects::new(folder.path().join("rProjects.toml")),
            vault: Vault::new(folder.path().join("vault"), folder.path().join("covers")),
            keeper: crate::keeper::tests::keeper(folder.path()),
            pc: crate::pc::Watcher::new(folder.path().to_owned(), "false".into()),
            switches: crate::switches::tests::switches(folder.path()),
            devices: Devices::open(folder.path().join("push.json")).0,
            post: Box::new(recorder.clone()),
        }
    }

    fn sessions(folder: &tempfile::TempDir, state: &str) {
        let rows = json!({"rows": [{"key": "a", "name": "fix-bar", "folder": "/p/bar", "state": state, "at": 1}]});
        fs::write(folder.path().join("state.json"), rows.to_string()).unwrap();
    }

    fn only_waiting() -> config::Notify {
        config::Notify { downloads: false, ..config::Notify::default() }
    }

    #[test]
    fn every_phone_hears_of_a_session_that_waits() {
        let folder = tempfile::tempdir().unwrap();
        let recorder = Recorder::answering(201);
        let remote = remote(&folder, "false".into(), &recorder);
        remote.devices.add(phone("a"), 1).unwrap();
        remote.devices.add(phone("b"), 1).unwrap();
        let mut watch = Watch::new(only_waiting());
        sessions(&folder, "working");
        watch.look(&remote, 100_000);
        sessions(&folder, "waiting");
        watch.look(&remote, 102_000);
        assert_eq!(recorder.sent(), 0);
        watch.look(&remote, 132_000);
        watch.look(&remote, 134_000);
        assert_eq!(*recorder.sent.lock().unwrap(), [phone("a").endpoint, phone("b").endpoint]);
    }

    #[test]
    fn a_phone_that_unsubscribed_is_forgotten() {
        let folder = tempfile::tempdir().unwrap();
        for (status, left) in [(410, 0), (404, 0), (500, 1)] {
            let remote = remote(&folder, "false".into(), &Recorder::answering(status));
            remote.devices.add(phone("a"), 1).unwrap();
            assert!(send(&remote, &phone("a"), &Notice::hello()).is_err());
            assert_eq!(remote.devices.phones().len(), left, "{status}");
        }
    }

    #[test]
    fn nothing_is_asked_while_no_phone_listens() {
        let folder = tempfile::tempdir().unwrap();
        let recorder = Recorder::answering(201);
        let remote = remote(&folder, "false".into(), &recorder);
        let mut watch = Watch::new(config::Notify::default());
        sessions(&folder, "waiting");
        watch.look(&remote, 100_000);
        watch.look(&remote, 200_000);
        assert_eq!((recorder.sent(), watch.asked), (0, None));
    }

    #[test]
    fn a_restart_does_not_repeat_a_download() {
        let folder = tempfile::tempdir().unwrap();
        let done = || Reply::json(200, json!([{"name": "Linux.iso", "completion_on": 1050}]));
        let qbittorrent = FakeServer::start(vec![done(), done()]);
        let config = format!("[stack]\nqbittorrent_port = {}\n", qbittorrent.port());
        fs::write(folder.path().join("rServers.toml"), config).unwrap();
        let recorder = Recorder::answering(201);
        {
            let remote = remote(&folder, "false".into(), &recorder);
            remote.devices.add(phone("a"), 1000).unwrap();
            Watch::new(config::Notify::default()).look(&remote, 1_100_000);
            assert_eq!(recorder.sent(), 1);
        }
        Watch::new(config::Notify::default()).look(&remote(&folder, "false".into(), &recorder), 1_200_000);
        assert_eq!((recorder.sent(), qbittorrent.requests().len()), (1, 2));
    }

    #[test]
    fn what_finished_long_ago_is_no_news() {
        let folder = tempfile::tempdir().unwrap();
        let qbittorrent =
            FakeServer::start(vec![Reply::json(200, json!([{"name": "Linux.iso", "completion_on": 1050}]))]);
        let config = format!("[stack]\nqbittorrent_port = {}\n", qbittorrent.port());
        fs::write(folder.path().join("rServers.toml"), config).unwrap();
        let recorder = Recorder::answering(201);
        let remote = remote(&folder, "false".into(), &recorder);
        remote.devices.add(phone("a"), 1000).unwrap();
        assert_eq!(finished(&remote, 1051 + NEWS), []);
        assert_eq!(qbittorrent.requests().len(), 1);
    }
}
