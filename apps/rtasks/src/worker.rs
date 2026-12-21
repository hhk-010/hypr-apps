//! The thread that talks to Bitwarden and Todoist, so the window never waits
//! on the network. The window sends `Request`s and drains `Reply`s each frame;
//! the thread wakes it after each reply. It holds the API token in memory,
//! reading it from Bitwarden the first time it is needed, and again once if
//! Todoist turns it down (it was changed).
//!
//! A load sends what it has as soon as it has it: the lists first, then every
//! task, then each filter's tasks, and keeps the whole in the cache file for
//! the next start.

use std::fmt;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use crate::bitwarden::{self, Bitwarden};
use crate::board::FilterTasks;
use crate::cache::{self, Snapshot};
use crate::todoist::{self, Resources, Task, Todoist};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    Bitwarden(bitwarden::Problem),
    Todoist(todoist::Problem),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trouble::Bitwarden(problem) => problem.fmt(f),
            Trouble::Todoist(problem) => problem.fmt(f),
        }
    }
}

impl Trouble {
    pub fn is_locked(&self) -> bool {
        *self == Trouble::Bitwarden(bitwarden::Problem::Locked)
    }
}

#[derive(Debug)]
pub enum Request {
    /// The lists, every task and each filter's tasks.
    Load,
    Close {
        id: String,
    },
    SetLabels {
        id: String,
        labels: Vec<String>,
    },
    Add {
        text: String,
    },
    Unlock {
        password: String,
    },
}

#[derive(Debug)]
pub enum Reply {
    Resources(Resources),
    Tasks(Vec<Task>),
    Filter {
        id: String,
        found: FilterTasks,
    },
    /// The load is over, whether or not each filter answered.
    Loaded,
    /// The load stopped here.
    LoadFailed(Trouble),
    Closed {
        id: String,
        result: Result<(), Trouble>,
    },
    Labelled {
        id: String,
        result: Result<(), Trouble>,
    },
    Added(Result<Task, Trouble>),
    Unlocked(Result<(), Trouble>),
}

/// Where the thread finds things: the real services, or fakes in tests.
pub struct Setup {
    pub api: String,
    pub bitwarden_port: u16,
    pub bitwarden_item: String,
    pub cache: PathBuf,
}

/// Starts the thread. `wake` is called after each reply, to have the window
/// look at it. The thread ends when the window drops its sender.
pub fn spawn(setup: Setup, wake: impl Fn() + Send + 'static) -> (Sender<Request>, Receiver<Reply>) {
    let (requests, inbox) = channel::<Request>();
    let (outbox, replies) = channel();
    thread::spawn(move || {
        let mut worker = Worker { bitwarden: Bitwarden::new(setup.bitwarden_port), token: None, setup };
        while let Ok(request) = inbox.recv() {
            // A load already waiting makes another one pointless.
            let mut waiting: Vec<Request> = std::iter::once(request).chain(inbox.try_iter()).collect();
            let mut loading = false;
            waiting.retain(|request| !matches!(request, Request::Load) || !std::mem::replace(&mut loading, true));
            for request in waiting {
                let send = |reply| {
                    let sent = outbox.send(reply).is_ok();
                    wake();
                    sent
                };
                if !worker.handle(request, &send) {
                    return;
                }
            }
        }
    });
    (requests, replies)
}

struct Worker {
    setup: Setup,
    bitwarden: Bitwarden,
    token: Option<String>,
}

impl Worker {
    /// Does `request`, sending its replies; false once the window is gone.
    fn handle(&mut self, request: Request, send: &dyn Fn(Reply) -> bool) -> bool {
        match request {
            Request::Load => self.load(send),
            Request::Close { id } => {
                let result = self.call(|todoist| todoist.close(&id));
                send(Reply::Closed { id, result })
            }
            Request::SetLabels { id, labels } => {
                let result = self.call(|todoist| todoist.set_labels(&id, &labels));
                send(Reply::Labelled { id, result })
            }
            Request::Add { text } => send(Reply::Added(self.call(|todoist| todoist.quick_add(&text)))),
            Request::Unlock { password } => {
                send(Reply::Unlocked(self.bitwarden.unlock(&password).map_err(Trouble::Bitwarden)))
            }
        }
    }

    fn load(&mut self, send: &dyn Fn(Reply) -> bool) -> bool {
        let resources = match self.call(|todoist| todoist.resources()) {
            Ok(resources) => resources,
            Err(trouble) => return send(Reply::LoadFailed(trouble)),
        };
        if !send(Reply::Resources(resources.clone())) {
            return false;
        }
        let tasks = match self.call(|todoist| todoist.tasks()) {
            Ok(tasks) => tasks,
            Err(trouble) => return send(Reply::LoadFailed(trouble)),
        };
        if !send(Reply::Tasks(tasks.clone())) {
            return false;
        }
        let mut snapshot = Snapshot { resources, tasks, filters: Default::default() };
        let filters: Vec<_> =
            snapshot.resources.filters.iter().chain(&snapshot.resources.workspace_filters).cloned().collect();
        for filter in filters.into_iter().filter(|filter| !filter.is_deleted) {
            let found = match self.call(|todoist| todoist.filter(&filter.query)) {
                Ok(tasks) => {
                    snapshot.filters.insert(filter.id.clone(), tasks.clone());
                    FilterTasks::Found(tasks)
                }
                Err(trouble) => FilterTasks::Failed(trouble.to_string()),
            };
            if !send(Reply::Filter { id: filter.id, found }) {
                return false;
            }
        }
        // A cache that cannot be written only costs the next start its head start.
        let _ = cache::save(&self.setup.cache, &snapshot);
        send(Reply::Loaded)
    }

    /// Calls Todoist with the token, reading it first if need be. A token
    /// turned down is read again once, in case it was changed in Bitwarden.
    fn call<T>(&mut self, call: impl Fn(&Todoist) -> Result<T, todoist::Problem>) -> Result<T, Trouble> {
        let was_known = self.token.is_some();
        let todoist = self.todoist()?;
        match call(&todoist) {
            Err(todoist::Problem::Refused) if was_known => {
                self.token = None;
                let todoist = self.todoist()?;
                call(&todoist).map_err(Trouble::Todoist)
            }
            result => result.map_err(Trouble::Todoist),
        }
    }

    fn todoist(&mut self) -> Result<Todoist, Trouble> {
        let token = match &self.token {
            Some(token) => token.clone(),
            None => self.bitwarden.token(&self.setup.bitwarden_item).map_err(Trouble::Bitwarden)?,
        };
        self.token = Some(token.clone());
        Ok(Todoist::at(&self.setup.api, token))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::Duration;

    use crate::fake_server::{FakeServer, Reply as Canned};

    fn token_list() -> serde_json::Value {
        serde_json::json!({ "success": true, "data": { "data": [{ "name": "Todoist API token", "notes": "t" }] } })
    }

    fn setup(api: &FakeServer, bitwarden: &FakeServer, cache: PathBuf) -> Setup {
        Setup {
            api: api.address(),
            bitwarden_port: bitwarden.port(),
            bitwarden_item: "Todoist API token".into(),
            cache,
        }
    }

    fn next(replies: &Receiver<Reply>) -> Reply {
        replies.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[test]
    fn a_load_sends_the_lists_then_the_tasks_then_each_filter_and_keeps_a_copy() {
        let bitwarden = FakeServer::start(vec![Canned::json(200, token_list())]);
        let api = FakeServer::start(vec![
            Canned::json(
                200,
                serde_json::json!({
                    "projects": [{ "id": "in", "name": "Inbox", "inbox_project": true }],
                    "filters": [{ "id": "f", "name": "Today", "query": "today" }],
                }),
            ),
            Canned::json(200, serde_json::json!({ "results": [{ "id": "1", "content": "A", "project_id": "in" }] })),
            Canned::json(200, serde_json::json!({ "results": [{ "id": "1", "content": "A", "project_id": "in" }] })),
        ]);
        let folder = tempfile::tempdir().unwrap();
        let cache_file = folder.path().join("cache.json");
        let (requests, replies) = spawn(setup(&api, &bitwarden, cache_file.clone()), || {});
        requests.send(Request::Load).unwrap();
        assert!(matches!(next(&replies), Reply::Resources(resources) if resources.projects.len() == 1));
        assert!(matches!(next(&replies), Reply::Tasks(tasks) if tasks[0].content == "A"));
        assert!(
            matches!(next(&replies), Reply::Filter { id, found: FilterTasks::Found(tasks) } if id == "f" && tasks.len() == 1)
        );
        assert!(matches!(next(&replies), Reply::Loaded));
        let saved = cache::load(&cache_file).unwrap();
        assert_eq!((saved.tasks.len(), saved.filters["f"].len()), (1, 1));
        assert_eq!(api.requests()[0].header("authorization"), Some("Bearer t"));
    }

    #[test]
    fn a_locked_vault_stops_the_load_and_says_so() {
        let locked = serde_json::json!({ "success": false, "message": "Vault is locked." });
        let bitwarden = FakeServer::start(vec![Canned::json(400, locked)]);
        let api = FakeServer::start(vec![]);
        let folder = tempfile::tempdir().unwrap();
        let (requests, replies) = spawn(setup(&api, &bitwarden, folder.path().join("cache.json")), || {});
        requests.send(Request::Load).unwrap();
        match next(&replies) {
            Reply::LoadFailed(trouble) => assert!(trouble.is_locked()),
            other => panic!("expected a failed load, got {other:?}"),
        }
    }

    #[test]
    fn a_turned_down_token_is_read_again_once() {
        let other_token = serde_json::json!({ "success": true, "data": { "data": [{ "name": "Todoist API token", "notes": "new" }] } });
        let bitwarden = FakeServer::start(vec![Canned::json(200, token_list()), Canned::json(200, other_token)]);
        let api = FakeServer::start(vec![
            Canned::json(200, serde_json::json!({})),
            Canned::json(401, serde_json::json!({})),
            Canned::json(200, serde_json::json!({})),
        ]);
        let folder = tempfile::tempdir().unwrap();
        let (requests, replies) = spawn(setup(&api, &bitwarden, folder.path().join("cache.json")), || {});
        requests.send(Request::Close { id: "1".into() }).unwrap();
        assert!(matches!(next(&replies), Reply::Closed { result: Ok(()), .. }));
        requests.send(Request::Close { id: "2".into() }).unwrap();
        assert!(matches!(next(&replies), Reply::Closed { result: Ok(()), .. }));
        let tokens: Vec<_> = api
            .requests()
            .iter()
            .map(|request| request.header("authorization").unwrap_or_default().to_owned())
            .collect();
        assert_eq!(tokens, ["Bearer t", "Bearer t", "Bearer new"]);
    }
}
