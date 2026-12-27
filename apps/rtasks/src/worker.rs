//! The thread that talks to Todoist, so the window never waits
//! on the network. The window sends `Request`s and drains `Reply`s each frame;
//! the thread wakes it after each reply. It holds the API token in memory,
//! reading it from Bitwarden Secrets Manager the first time it is needed, and again once if
//! Todoist turns it down (it was changed).
//!
//! A load sends what it has as soon as it has it: the lists first, then every
//! task, then each filter's tasks, and keeps the whole in the cache file for
//! the next start.

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SendError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use crate::board::FilterTasks;
use crate::cache::{self, Snapshot};
use crate::entry::Sending;
use bitwarden::secrets::{self, Secrets, Token};
use todoist::{self, Change, Resources, Task, Todoist};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    Token(secrets::Problem),
    Todoist(todoist::Problem),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trouble::Token(problem) => problem.fmt(f),
            Trouble::Todoist(problem) => problem.fmt(f),
        }
    }
}

#[derive(Debug)]
pub enum Request {
    /// The lists, every task and each filter's tasks.
    Load,
    /// Only the lists, for the names a new task can be given.
    Lists,
    Close {
        id: String,
    },
    Change {
        id: String,
        change: Change,
    },
    Add(Box<Sending>),
    /// The token's secret, from a config read again.
    Configure {
        token_name: String,
    },
}

impl Request {
    /// A change to Todoist, which quitting waits for rather than lose.
    fn changes_todoist(&self) -> bool {
        matches!(self, Request::Close { .. } | Request::Change { .. } | Request::Add(_))
    }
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
    Changed {
        id: String,
        change: Change,
        result: Result<(), Trouble>,
    },
    Added(Result<Task, Trouble>),
}

/// Where the thread finds things: the real services, or fakes in tests.
pub struct Setup {
    pub api: String,
    pub secrets: Secrets,
    /// The secret that holds the API token.
    pub token_name: String,
    pub cache: PathBuf,
}

/// The changes sent and not yet done, and whether the window has closed,
/// shared by the window's sender, the thread and `Finish`.
#[derive(Default)]
struct Shared {
    unfinished: Mutex<usize>,
    finished: Condvar,
    closing: AtomicBool,
}

impl Shared {
    fn count(&self, change: isize) {
        let mut unfinished = self.unfinished.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *unfinished = unfinished.saturating_add_signed(change);
        self.finished.notify_all();
    }

    fn unfinished(&self) -> usize {
        *self.unfinished.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn closing(&self) -> bool {
        self.closing.load(Ordering::Relaxed)
    }
}

/// The window's end of the thread: what it sends, counted when it changes Todoist.
pub struct Requests {
    sender: Sender<Request>,
    shared: Arc<Shared>,
}

impl Requests {
    pub fn send(&self, request: Request) -> Result<(), SendError<Request>> {
        let change = request.changes_todoist();
        if change {
            self.shared.count(1);
        }
        let sent = self.sender.send(request);
        if change && sent.is_err() {
            self.shared.count(-1);
        }
        sent
    }
}

/// Held by `main` while the window runs. The thread is not joined when the
/// window closes, so without this a tick, a label or a task added just before
/// `q` would die with the process, often while the token was still being
/// read from Secrets Manager.
pub struct Finish(Arc<Shared>);

impl Finish {
    /// Waits up to `limit` for every change already sent; loads still waiting
    /// are dropped, and one under way stops at its next call. True if
    /// everything was done.
    pub fn wait(&self, limit: Duration) -> bool {
        self.0.closing.store(true, Ordering::Relaxed);
        let unfinished = self.0.unfinished.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (unfinished, _) = self
            .0
            .finished
            .wait_timeout_while(unfinished, limit, |unfinished| *unfinished > 0)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *unfinished == 0
    }
}

/// Starts the thread. `wake` is called after each reply, to have the window
/// look at it. The thread ends when the window drops its sender.
pub fn spawn(setup: Setup, wake: impl Fn() + Send + 'static) -> (Requests, Receiver<Reply>, Finish) {
    spawn_with_inbox(setup, channel(), wake)
}

/// `spawn`, on a channel that may already hold requests.
fn spawn_with_inbox(
    setup: Setup,
    (sender, inbox): (Sender<Request>, Receiver<Request>),
    wake: impl Fn() + Send + 'static,
) -> (Requests, Receiver<Reply>, Finish) {
    let (outbox, replies) = channel();
    let shared = Arc::new(Shared::default());
    let worker_shared = Arc::clone(&shared);
    thread::spawn(move || {
        let shared = worker_shared;
        let mut worker = Worker { token: Token::default(), setup, shared: Arc::clone(&shared) };
        while let Ok(request) = inbox.recv() {
            // A load already waiting makes another one pointless. The last is
            // kept, so a load asked for after a change still sees it.
            let mut waiting: Vec<Request> = std::iter::once(request).chain(inbox.try_iter()).collect();
            let loads = waiting.iter().filter(|request| matches!(request, Request::Load)).count();
            let mut seen = 0;
            waiting.retain(|request| {
                let load = matches!(request, Request::Load);
                seen += usize::from(load);
                !load || seen == loads
            });
            for request in waiting {
                let send = |reply| {
                    let sent = outbox.send(reply).is_ok();
                    wake();
                    sent
                };
                let change = request.changes_todoist();
                let open = worker.handle(request, &send);
                if change {
                    shared.count(-1);
                }
                // Removing the window drops its end of the replies, but a
                // change queued behind this one must still reach Todoist, and
                // quitting waits for it.
                if !open && shared.unfinished() == 0 {
                    return;
                }
            }
        }
    });
    (Requests { sender, shared: Arc::clone(&shared) }, replies, Finish(shared))
}

struct Worker {
    setup: Setup,
    token: Token,
    shared: Arc<Shared>,
}

impl Worker {
    /// Does `request`, sending its replies; false once the window is gone.
    fn handle(&mut self, request: Request, send: &dyn Fn(Reply) -> bool) -> bool {
        match request {
            // Nobody is left to see it.
            Request::Load | Request::Lists if self.shared.closing() => true,
            Request::Load => self.load(send),
            Request::Lists => match self.call(|todoist| todoist.resources()) {
                Ok(resources) => send(Reply::Resources(resources)),
                Err(trouble) => send(Reply::LoadFailed(trouble)),
            },
            Request::Close { id } => {
                let result = self.call(|todoist| todoist.close(&id));
                send(Reply::Closed { id, result })
            }
            Request::Change { id, change } => {
                let result = self.call(|todoist| todoist.change(&id, &change));
                send(Reply::Changed { id, change, result })
            }
            Request::Add(sending) => send(Reply::Added(self.call(|todoist| match &*sending {
                Sending::Parts(new) => todoist.create(new),
                Sending::Words(text) => todoist.quick_add(text),
            }))),
            Request::Configure { token_name } => {
                // The token came from the old secret, so it is read again.
                if token_name != self.setup.token_name {
                    self.token.forget();
                    self.setup.token_name = token_name;
                }
                true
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
        if self.shared.closing() {
            return true;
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
            // Quitting waits for this thread; a change behind this load
            // matters, the rest of the load does not.
            if self.shared.closing() {
                return true;
            }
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

    /// Calls Todoist with the token from Secrets Manager (see [`Token::with`] for
    /// when it is read again).
    fn call<T>(&mut self, call: impl Fn(&Todoist) -> Result<T, todoist::Problem>) -> Result<T, Trouble> {
        let refused = |problem: &todoist::Problem| matches!(problem, todoist::Problem::Refused);
        let api = &self.setup.api;
        self.token
            .with(&self.setup.secrets, &self.setup.token_name, refused, |token| {
                call(&Todoist::at(api, token.to_owned()))
            })
            .map_err(Trouble::Token)?
            .map_err(Trouble::Todoist)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::Duration;

    use fake_server::{FakeServer, Reply as Canned};

    /// Secrets Manager holding `tokens`, a secret's name and value each; one
    /// named more than once is changed after each time it is read.
    fn secrets(tokens: &[(&str, &str)]) -> Secrets {
        let left: Vec<_> = tokens.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
        let left = Mutex::new(left);
        Secrets::read_by(move |name| {
            let mut left = left.lock().unwrap();
            let found = left.iter().position(|(key, _)| key == name);
            found.map(|at| left.remove(at).1).ok_or_else(|| secrets::Problem::NoSecret(name.to_owned()))
        })
    }

    fn setup(api: &FakeServer, secrets: Secrets, cache: PathBuf) -> Setup {
        Setup { api: api.address(), secrets, token_name: "Todoist API token".into(), cache }
    }

    fn next(replies: &Receiver<Reply>) -> Reply {
        replies.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[test]
    fn a_load_sends_the_lists_then_the_tasks_then_each_filter_and_keeps_a_copy() {
        let secrets = secrets(&[("Todoist API token", "t")]);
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
        let (requests, replies, _finish) = spawn(setup(&api, secrets, cache_file.clone()), || {});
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
    fn a_new_task_goes_as_its_parts_or_as_its_words_and_a_change_says_what_it_was() {
        let secrets = secrets(&[("Todoist API token", "t")]);
        let task = serde_json::json!({ "id": "1", "content": "A", "project_id": "in" });
        let api = FakeServer::start((0..3).map(|_| Canned::json(200, task.clone())).collect());
        let folder = tempfile::tempdir().unwrap();
        let (requests, replies, _finish) = spawn(setup(&api, secrets, folder.path().join("cache.json")), || {});
        let new = todoist::NewTask { content: "A".into(), ..Default::default() };
        requests.send(Request::Add(Box::new(Sending::Parts(new)))).unwrap();
        assert!(matches!(next(&replies), Reply::Added(Ok(_))));
        requests.send(Request::Add(Box::new(Sending::Words("A #In".into())))).unwrap();
        assert!(matches!(next(&replies), Reply::Added(Ok(_))));
        requests.send(Request::Change { id: "1".into(), change: Change::Priority(4) }).unwrap();
        assert!(matches!(next(&replies), Reply::Changed { change: Change::Priority(4), result: Ok(()), .. }));
        let targets: Vec<_> = api.requests().iter().map(|request| request.target.clone()).collect();
        assert_eq!(targets, ["/tasks", "/tasks/quick", "/tasks/1"]);
    }

    #[test]
    fn a_token_that_cannot_be_read_stops_the_load_and_says_why() {
        let api = FakeServer::start(vec![]);
        let folder = tempfile::tempdir().unwrap();
        let (requests, replies, _finish) = spawn(setup(&api, secrets(&[]), folder.path().join("cache.json")), || {});
        requests.send(Request::Load).unwrap();
        match next(&replies) {
            Reply::LoadFailed(trouble) => assert!(trouble.to_string().contains("Todoist API token"), "{trouble}"),
            other => panic!("expected a failed load, got {other:?}"),
        }
    }

    #[test]
    fn quitting_waits_for_a_tick_still_being_sent_and_drops_later_loads() {
        let secrets = secrets(&[("Todoist API token", "t")]);
        let api = FakeServer::start(vec![Canned::json(200, serde_json::json!({}))]);
        let folder = tempfile::tempdir().unwrap();
        let (requests, replies, finish) = spawn(setup(&api, secrets, folder.path().join("cache.json")), || {});
        requests.send(Request::Close { id: "1".into() }).unwrap();
        assert!(finish.wait(Duration::from_secs(10)));
        assert_eq!(api.requests().len(), 1, "the close reached Todoist before the wait ended");
        assert!(matches!(next(&replies), Reply::Closed { result: Ok(()), .. }));
        requests.send(Request::Load).unwrap();
        assert!(replies.recv_timeout(Duration::from_millis(300)).is_err(), "a load after quitting is dropped");
        assert_eq!(api.requests().len(), 1);
    }

    #[test]
    fn changes_queued_when_the_window_is_removed_still_reach_todoist() {
        let secrets = secrets(&[("Todoist API token", "t")]);
        let api =
            FakeServer::start(vec![Canned::json(200, serde_json::json!({})), Canned::json(200, serde_json::json!({}))]);
        let folder = tempfile::tempdir().unwrap();
        let (requests, replies, finish) = spawn(setup(&api, secrets, folder.path().join("cache.json")), || {});
        // The window is gone before either answer can be taken.
        drop(replies);
        requests.send(Request::Close { id: "1".into() }).unwrap();
        requests.send(Request::Close { id: "2".into() }).unwrap();
        drop(requests);
        assert!(finish.wait(Duration::from_secs(10)), "both changes were done");
        assert_eq!(api.requests().len(), 2);
    }

    #[test]
    fn of_several_loads_waiting_the_last_is_the_one_kept() {
        let secrets = secrets(&[("Todoist API token", "t")]);
        let api = FakeServer::start(vec![
            Canned::json(200, serde_json::json!({})),
            Canned::json(200, serde_json::json!({})),
            Canned::json(200, serde_json::json!({ "results": [] })),
        ]);
        let folder = tempfile::tempdir().unwrap();
        let (sender, inbox) = channel();
        // Queued before the thread starts, so they arrive as one batch.
        for request in [Request::Load, Request::Close { id: "1".into() }, Request::Load] {
            sender.send(request).unwrap();
        }
        let (requests, replies, _finish) =
            spawn_with_inbox(setup(&api, secrets, folder.path().join("cache.json")), (sender, inbox), || {});
        drop(requests);
        assert!(matches!(next(&replies), Reply::Closed { .. }));
        assert!(matches!(next(&replies), Reply::Resources(_)));
    }

    #[test]
    fn a_turned_down_token_is_read_again_once() {
        let secrets = secrets(&[("Todoist API token", "t"), ("Todoist API token", "new")]);
        let api = FakeServer::start(vec![
            Canned::json(200, serde_json::json!({})),
            Canned::json(401, serde_json::json!({})),
            Canned::json(200, serde_json::json!({})),
        ]);
        let folder = tempfile::tempdir().unwrap();
        let (requests, replies, _finish) = spawn(setup(&api, secrets, folder.path().join("cache.json")), || {});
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

    #[test]
    fn a_config_read_again_reads_the_token_from_its_own_secret() {
        let secrets = secrets(&[("Todoist API token", "t"), ("Other", "o")]);
        let api =
            FakeServer::start(vec![Canned::json(200, serde_json::json!({})), Canned::json(200, serde_json::json!({}))]);
        let folder = tempfile::tempdir().unwrap();
        let (requests, replies, _finish) = spawn(setup(&api, secrets, folder.path().join("cache.json")), || {});
        requests.send(Request::Close { id: "1".into() }).unwrap();
        assert!(matches!(next(&replies), Reply::Closed { result: Ok(()), .. }));
        requests.send(Request::Configure { token_name: "Other".into() }).unwrap();
        requests.send(Request::Close { id: "2".into() }).unwrap();
        assert!(matches!(next(&replies), Reply::Closed { result: Ok(()), .. }));
        let tokens: Vec<_> = api
            .requests()
            .iter()
            .map(|request| request.header("authorization").unwrap_or_default().to_owned())
            .collect();
        assert_eq!(tokens, ["Bearer t", "Bearer o"]);
    }
}
