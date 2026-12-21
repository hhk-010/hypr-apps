//! The thread that talks to AniList and Bitwarden, so the window never waits
//! on the network. It reads AniList's token from Bitwarden the first time an
//! anime is changed, keeps it in memory only, and reads it again once if
//! AniList turns it down. A change asked for while the vault is locked waits
//! for the master password and then goes ahead.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use bitwarden::{Bitwarden, Problem as VaultProblem};

use crate::anilist::{self, Client, Problem};
use crate::edit::Entry;

pub struct Setup {
    pub api: String,
    pub user: String,
    pub bitwarden_port: u16,
    pub token_item: String,
    /// The vault's anime folder, which a sync writes into.
    pub anime_folder: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// One anime's change, for AniList and then its note at `path`.
    Save {
        path: PathBuf,
        anilist_id: u64,
        entry: Entry,
    },
    Sync,
    Unlock(String),
    /// The master password was not given: the waiting change is dropped.
    Forget,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Saved {
        path: PathBuf,
        outcome: Result<(), String>,
    },
    /// What the sync did, or why it did not.
    Synced(Result<String, String>),
    /// The vault is locked; a waiting change goes ahead once it is opened.
    Locked,
    Unlocked(Result<(), String>),
}

pub fn spawn(setup: Setup, wake: impl Fn() + Send + 'static) -> (Sender<Request>, Receiver<Reply>) {
    let (requests, inbox) = channel();
    let (outbox, replies) = channel();
    thread::spawn(move || {
        let mut worker = Worker {
            client: Client::new(&setup.api),
            vault: Bitwarden::new(setup.bitwarden_port),
            setup,
            token: None,
            waiting: None,
        };
        for request in inbox {
            for reply in worker.handle(request) {
                if outbox.send(reply).is_err() {
                    return;
                }
                wake();
            }
        }
    });
    (requests, replies)
}

struct Worker {
    client: Client,
    vault: Bitwarden,
    setup: Setup,
    token: Option<String>,
    /// The change that waits for the vault to be unlocked.
    waiting: Option<Request>,
}

impl Worker {
    fn handle(&mut self, request: Request) -> Vec<Reply> {
        match request {
            Request::Save { path, anilist_id, entry } => match self.save(anilist_id, &entry) {
                Ok(saved) => {
                    let outcome = anilist::write_entry(&path, &saved).map(|_| ());
                    vec![Reply::Saved { path, outcome }]
                }
                Err(Stop::Locked) => {
                    self.waiting = Some(Request::Save { path, anilist_id, entry });
                    vec![Reply::Locked]
                }
                Err(Stop::Problem(problem)) => vec![Reply::Saved { path, outcome: Err(problem) }],
            },
            Request::Sync => {
                let outcome = self
                    .client
                    .list(&self.setup.user)
                    .map_err(|problem| problem.to_string())
                    .and_then(|entries| anilist::sync(&self.setup.anime_folder, &entries))
                    .map(|report| report.summary());
                vec![Reply::Synced(outcome)]
            }
            Request::Forget => match self.waiting.take() {
                Some(Request::Save { path, .. }) => {
                    vec![Reply::Saved { path, outcome: Err("Bitwarden stayed locked".to_owned()) }]
                }
                _ => Vec::new(),
            },
            Request::Unlock(password) => match self.vault.unlock(&password) {
                Ok(()) => {
                    let mut replies = vec![Reply::Unlocked(Ok(()))];
                    if let Some(waiting) = self.waiting.take() {
                        replies.extend(self.handle(waiting));
                    }
                    replies
                }
                Err(problem) => vec![Reply::Unlocked(Err(problem.to_string()))],
            },
        }
    }

    fn save(&mut self, anilist_id: u64, entry: &Entry) -> Result<anilist::ListEntry, Stop> {
        let fresh = self.token.is_none();
        let token = self.token()?;
        match self.client.save(&token, anilist_id, entry) {
            Err(Problem::Refused) if !fresh => {
                // The token may have been replaced in the vault since it was read.
                self.token = None;
                let token = self.token()?;
                self.client.save(&token, anilist_id, entry).map_err(|problem| Stop::Problem(problem.to_string()))
            }
            outcome => outcome.map_err(|problem| Stop::Problem(problem.to_string())),
        }
    }

    fn token(&mut self) -> Result<String, Stop> {
        if let Some(token) = &self.token {
            return Ok(token.clone());
        }
        match self.vault.token(&self.setup.token_item) {
            Ok(token) => {
                self.token = Some(token.clone());
                Ok(token)
            }
            Err(VaultProblem::Locked) => Err(Stop::Locked),
            Err(problem) => Err(Stop::Problem(problem.to_string())),
        }
    }
}

enum Stop {
    Locked,
    Problem(String),
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use fake_server::{FakeServer, Reply as Canned};
    use serde_json::json;

    use super::*;
    use crate::anilist::tests::entry_json;
    use crate::record::Status;

    fn setup(api: &FakeServer, vault: &FakeServer, folder: &std::path::Path) -> Setup {
        Setup {
            api: api.address(),
            user: "hhk01".to_owned(),
            bitwarden_port: vault.port(),
            token_item: "AniList API token".to_owned(),
            anime_folder: folder.to_owned(),
        }
    }

    fn token_reply(token: &str) -> Canned {
        Canned::json(
            200,
            json!({ "success": true, "data": { "data": [
            { "name": "AniList API token", "type": 1, "login": { "password": token } }
        ] } }),
        )
    }

    fn entry() -> Entry {
        Entry {
            status: Some(Status::Current),
            score: None,
            progress: Some(6),
            started: None,
            finished: None,
            repeat: None,
        }
    }

    #[test]
    fn a_change_reads_the_token_saves_to_anilist_and_writes_the_note() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Lion.md");
        fs::write(&path, "---\ntype: anime\nanilist_id: 21366\nmine: kept\n---\nBody\n").unwrap();
        let vault = FakeServer::start(vec![token_reply("secret")]);
        let saved = json!({ "data": { "SaveMediaListEntry": entry_json(21366, "3-gatsu no Lion", "CURRENT", 6) } });
        let api = FakeServer::start(vec![Canned::json(200, saved)]);
        let (requests, replies) = spawn(setup(&api, &vault, folder.path()), || {});
        requests.send(Request::Save { path: path.clone(), anilist_id: 21366, entry: entry() }).unwrap();
        let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(reply, Reply::Saved { path: path.clone(), outcome: Ok(()) });
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("progress: 6\n") && text.ends_with("mine: kept\n---\nBody\n"));
        assert_eq!(api.requests()[0].header("Authorization"), Some("Bearer secret"));
    }

    #[test]
    fn a_change_while_locked_waits_for_the_master_password() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Lion.md");
        fs::write(&path, "---\ntype: anime\nanilist_id: 21366\n---\n").unwrap();
        let locked = Canned::json(400, json!({ "success": false, "message": "Vault is locked." }));
        let unlocked =
            Canned::json(200, json!({ "success": true, "data": { "title": "Your vault is now unlocked!" } }));
        let vault = FakeServer::start(vec![locked, unlocked, token_reply("secret")]);
        let saved = json!({ "data": { "SaveMediaListEntry": entry_json(21366, "3-gatsu no Lion", "CURRENT", 6) } });
        let api = FakeServer::start(vec![Canned::json(200, saved)]);
        let (requests, replies) = spawn(setup(&api, &vault, folder.path()), || {});
        requests.send(Request::Save { path: path.clone(), anilist_id: 21366, entry: entry() }).unwrap();
        assert_eq!(replies.recv_timeout(Duration::from_secs(10)).unwrap(), Reply::Locked);
        requests.send(Request::Unlock("hunter2".to_owned())).unwrap();
        assert_eq!(replies.recv_timeout(Duration::from_secs(10)).unwrap(), Reply::Unlocked(Ok(())));
        assert_eq!(replies.recv_timeout(Duration::from_secs(10)).unwrap(), Reply::Saved { path, outcome: Ok(()) });
    }

    #[test]
    fn a_turned_down_token_is_read_again_once() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Lion.md");
        fs::write(&path, "---\ntype: anime\nanilist_id: 21366\n---\n").unwrap();
        let vault = FakeServer::start(vec![token_reply("old"), token_reply("new")]);
        let saved = json!({ "data": { "SaveMediaListEntry": entry_json(21366, "3-gatsu no Lion", "CURRENT", 6) } });
        let refused = Canned::json(400, json!({ "errors": [{ "message": "Invalid token" }] }));
        let api = FakeServer::start(vec![Canned::json(200, saved.clone()), refused, Canned::json(200, saved)]);
        let (requests, replies) = spawn(setup(&api, &vault, folder.path()), || {});
        for _ in 0..2 {
            requests.send(Request::Save { path: path.clone(), anilist_id: 21366, entry: entry() }).unwrap();
            let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(reply, Reply::Saved { path: path.clone(), outcome: Ok(()) });
        }
        let sent: Vec<Option<String>> =
            api.requests().iter().map(|request| request.header("Authorization").map(str::to_owned)).collect();
        assert_eq!(sent, [Some("Bearer old".into()), Some("Bearer old".into()), Some("Bearer new".into())]);
    }

    #[test]
    fn a_sync_writes_the_list_into_the_folder_and_says_what_it_did() {
        let folder = tempfile::tempdir().unwrap();
        let list = json!({ "data": { "MediaListCollection": { "hasNextChunk": false, "lists": [
            { "isCustomList": false, "entries": [entry_json(1, "Mushishi", "COMPLETED", 26)] }
        ] } } });
        let api = FakeServer::start(vec![Canned::json(200, list)]);
        let vault = FakeServer::start(vec![]);
        let (requests, replies) = spawn(setup(&api, &vault, folder.path()), || {});
        requests.send(Request::Sync).unwrap();
        let Reply::Synced(Ok(summary)) = replies.recv_timeout(Duration::from_secs(10)).unwrap() else { panic!() };
        assert!(summary.starts_with("AniList: 1 new"), "{summary}");
        assert!(folder.path().join("Mushishi.md").exists());
    }
}
