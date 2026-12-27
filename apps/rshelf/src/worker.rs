//! The thread that talks to AniList, so the window never waits on the
//! network. It reads AniList's token from Bitwarden Secrets Manager the first
//! time an anime is changed, keeps it in memory only, and reads it again once
//! if AniList turns it down.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bitwarden::secrets::{Secrets, Token};

use crate::anilist::{self, Client, Problem};
use crate::edit::Entry;

pub struct Setup {
    pub api: String,
    pub user: String,
    pub secrets: Secrets,
    /// The secret that holds AniList's token.
    pub token_name: String,
    /// The vault's anime folder, which a sync writes into.
    pub anime_folder: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// One anime's change from `before` to `entry`, for AniList and then
    /// its note at `path`.
    Save {
        path: PathBuf,
        anilist_id: u64,
        before: Entry,
        entry: Entry,
    },
    Sync,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Saved {
        path: PathBuf,
        outcome: Result<(), String>,
    },
    /// What the sync did, or why it did not.
    Synced(Result<String, String>),
}

/// The thread, and its ends of the two channels. Once the window has
/// dropped its ends, the thread still does every change already asked for,
/// and then ends; `finish` waits for that.
pub fn spawn(setup: Setup, wake: impl Fn() + Send + 'static) -> (Sender<Request>, Receiver<Reply>, JoinHandle<()>) {
    let (requests, inbox) = channel();
    let (outbox, replies) = channel();
    let thread = thread::spawn(move || {
        let mut worker = Worker { client: Client::new(&setup.api), setup, token: Token::default() };
        for request in inbox {
            // A closed window takes no replies, but the changes still go to AniList.
            if outbox.send(worker.handle(request)).is_ok() {
                wake();
            }
        }
    });
    (requests, replies, thread)
}

/// Waits up to `most` for the thread to end, so quitting just after a change
/// does not cut it off on its way to AniList.
pub fn finish(thread: JoinHandle<()>, most: Duration) {
    let until = Instant::now() + most;
    while !thread.is_finished() && Instant::now() < until {
        thread::sleep(Duration::from_millis(20));
    }
}

struct Worker {
    client: Client,
    setup: Setup,
    token: Token,
}

impl Worker {
    fn handle(&mut self, request: Request) -> Reply {
        match request {
            Request::Save { path, anilist_id, before, entry } => {
                let saved = self.save(anilist_id, &before, &entry);
                let outcome = saved.and_then(|saved| anilist::write_entry(&path, &saved).map(|_| ()));
                Reply::Saved { path, outcome }
            }
            Request::Sync => {
                let outcome = self
                    .client
                    .list(&self.setup.user)
                    .map_err(|problem| problem.to_string())
                    .and_then(|entries| anilist::sync(&self.setup.anime_folder, &entries))
                    .map(|report| report.summary());
                Reply::Synced(outcome)
            }
        }
    }

    /// Saves to AniList with the token from Secrets Manager (see
    /// [`Token::with`] for when it is read again).
    fn save(&mut self, anilist_id: u64, before: &Entry, entry: &Entry) -> Result<anilist::ListEntry, String> {
        let refused = |problem: &Problem| matches!(problem, Problem::Refused);
        let client = &self.client;
        self.token
            .with(&self.setup.secrets, &self.setup.token_name, refused, |token| {
                client.save(token, anilist_id, before, entry)
            })
            .map_err(|problem| problem.to_string())?
            .map_err(|problem| problem.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Mutex;
    use std::time::Duration;

    use bitwarden::secrets::Problem as SecretProblem;
    use fake_server::{FakeServer, Reply as Canned};
    use serde_json::json;

    use super::*;
    use crate::anilist::tests::entry_json;
    use crate::record::Status;

    fn setup(api: &FakeServer, secrets: Secrets, folder: &std::path::Path) -> Setup {
        Setup {
            api: api.address(),
            user: "hhk01".to_owned(),
            secrets,
            token_name: "AniList API token".to_owned(),
            anime_folder: folder.to_owned(),
        }
    }

    /// Secrets Manager with a token that is changed after each read.
    fn secrets(tokens: &[&'static str]) -> Secrets {
        let left = Mutex::new(tokens.to_vec());
        Secrets::read_by(move |name| {
            let mut left = left.lock().unwrap();
            if left.is_empty() { Err(SecretProblem::NoSecret(name.to_owned())) } else { Ok(left.remove(0).to_owned()) }
        })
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

    fn before() -> Entry {
        Entry { progress: Some(5), ..entry() }
    }

    fn save(path: &std::path::Path) -> Request {
        Request::Save { path: path.to_owned(), anilist_id: 21366, before: before(), entry: entry() }
    }

    #[test]
    fn a_change_reads_the_token_saves_to_anilist_and_writes_the_note() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Lion.md");
        fs::write(&path, "---\ntype: anime\nanilist_id: 21366\nmine: kept\n---\nBody\n").unwrap();
        let saved = json!({ "data": { "SaveMediaListEntry": entry_json(21366, "3-gatsu no Lion", "CURRENT", 6) } });
        let api = FakeServer::start(vec![Canned::json(200, saved)]);
        let (requests, replies, _) = spawn(setup(&api, secrets(&["secret"]), folder.path()), || {});
        requests
            .send(Request::Save { path: path.clone(), anilist_id: 21366, before: before(), entry: entry() })
            .unwrap();
        let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(reply, Reply::Saved { path: path.clone(), outcome: Ok(()) });
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("progress: 6\n") && text.ends_with("mine: kept\n---\nBody\n"));
        assert_eq!(api.requests()[0].header("Authorization"), Some("Bearer secret"));
    }

    #[test]
    fn a_change_whose_token_cannot_be_read_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Lion.md");
        let api = FakeServer::start(vec![]);
        let (requests, replies, _) = spawn(setup(&api, secrets(&[]), folder.path()), || {});
        requests.send(save(&path)).unwrap();
        let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
        let Reply::Saved { outcome: Err(problem), .. } = reply else { panic!("saved without a token: {reply:?}") };
        assert!(problem.contains("AniList API token"), "{problem}");
    }

    #[test]
    fn a_turned_down_token_is_read_again_once() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Lion.md");
        fs::write(&path, "---\ntype: anime\nanilist_id: 21366\n---\n").unwrap();
        let saved = json!({ "data": { "SaveMediaListEntry": entry_json(21366, "3-gatsu no Lion", "CURRENT", 6) } });
        let refused = Canned::json(400, json!({ "errors": [{ "message": "Invalid token" }] }));
        let api = FakeServer::start(vec![Canned::json(200, saved.clone()), refused, Canned::json(200, saved)]);
        let (requests, replies, _) = spawn(setup(&api, secrets(&["old", "new"]), folder.path()), || {});
        for _ in 0..2 {
            requests
                .send(Request::Save { path: path.clone(), anilist_id: 21366, before: before(), entry: entry() })
                .unwrap();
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
        let (requests, replies, _) = spawn(setup(&api, secrets(&[]), folder.path()), || {});
        requests.send(Request::Sync).unwrap();
        let Reply::Synced(Ok(summary)) = replies.recv_timeout(Duration::from_secs(10)).unwrap() else { panic!() };
        assert!(summary.starts_with("AniList: 1 new"), "{summary}");
        assert!(folder.path().join("Mushishi.md").exists());
    }

    #[test]
    fn changes_asked_for_before_the_window_closed_are_still_saved() {
        let folder = tempfile::tempdir().unwrap();
        let (lion, mushi) = (folder.path().join("Lion.md"), folder.path().join("Mushishi.md"));
        for path in [&lion, &mushi] {
            fs::write(path, "---\ntype: anime\nanilist_id: 21366\n---\n").unwrap();
        }
        let saved = json!({ "data": { "SaveMediaListEntry": entry_json(21366, "3-gatsu no Lion", "CURRENT", 6) } });
        let api = FakeServer::start(vec![Canned::json(200, saved.clone()), Canned::json(200, saved)]);
        let (requests, replies, thread) = spawn(setup(&api, secrets(&["secret"]), folder.path()), || {});
        requests.send(save(&lion)).unwrap();
        requests.send(save(&mushi)).unwrap();
        drop((requests, replies));
        finish(thread, Duration::from_secs(10));
        for path in [lion, mushi] {
            assert!(fs::read_to_string(&path).unwrap().contains("progress: 6\n"), "{}", path.display());
        }
    }
}
