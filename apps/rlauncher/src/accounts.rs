//! The Bitwarden vault and Todoist, for the pw and todo keywords, reached on a
//! thread of their own as rTasks' worker does: the window sends a `Request`
//! and the answer comes back as `UiEvent::Accounts`. The thread holds the
//! Todoist token in memory and nowhere else, and reads it again once when
//! Todoist turns it down. A password, username or code goes from `bw serve`
//! straight onto the clipboard, so it never reaches the window.

use std::collections::HashMap;
use std::fmt;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use bitwarden::{Bitwarden, Field, Login};
use chrono::{DateTime, Local, NaiveDate, TimeZone};
use todoist::{Task, Todoist};

use crate::config::BitwardenConfig;
use crate::events::{UiEvent, UiSender};
use crate::item::Item;

pub enum Request {
    /// The config's `[bitwarden]` section changed.
    Configure(BitwardenConfig),
    Logins,
    /// Puts one field of a login on the clipboard.
    Copy {
        id: String,
        field: Field,
    },
    Unlock(String),
    Tasks,
    /// Ticks a task off.
    Close {
        id: String,
    },
    /// Adds a task the way Todoist's quick add reads it.
    Add(String),
}

#[derive(Debug)]
pub enum Reply {
    Logins(Result<Vec<Login>, Trouble>),
    /// What was copied, to say so.
    Copied(Result<Field, Trouble>),
    Unlocked(Result<(), Trouble>),
    Tasks(Result<TaskList, Trouble>),
    Closed {
        id: String,
        outcome: Result<(), Trouble>,
    },
    /// The text that was sent, and the task Todoist made of it.
    Added {
        text: String,
        outcome: Result<Task, Trouble>,
    },
}

/// Every active task, and the names of the projects they are in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskList {
    pub tasks: Vec<Task>,
    pub projects: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    Bitwarden(bitwarden::Problem),
    Todoist(todoist::Problem),
    Clipboard(String),
}

impl Trouble {
    pub fn is_locked(&self) -> bool {
        *self == Trouble::Bitwarden(bitwarden::Problem::Locked)
    }
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trouble::Bitwarden(problem) => problem.fmt(f),
            Trouble::Todoist(problem) => problem.fmt(f),
            Trouble::Clipboard(problem) => write!(f, "Not copied: {problem}"),
        }
    }
}

impl From<bitwarden::Problem> for Trouble {
    fn from(problem: bitwarden::Problem) -> Self {
        Trouble::Bitwarden(problem)
    }
}

impl From<todoist::Problem> for Trouble {
    fn from(problem: todoist::Problem) -> Self {
        Trouble::Todoist(problem)
    }
}

impl TaskList {
    /// A row for every task, and the rows for those due today or before,
    /// the earliest first.
    pub fn rows(&self, today: NaiveDate) -> (Vec<Item>, Vec<Item>) {
        let every = self.tasks.iter().map(|task| self.row(task, today)).collect();
        let mut due: Vec<&Task> =
            self.tasks.iter().filter(|task| due_date(task).is_some_and(|date| date <= today)).collect();
        due.sort_by_key(|task| (due_date(task), std::cmp::Reverse(task.priority)));
        (every, due.into_iter().map(|task| self.row(task, today)).collect())
    }

    pub fn row(&self, task: &Task, today: NaiveDate) -> Item {
        let project = self.projects.get(&task.project_id).map_or("", String::as_str);
        let when = task.due.as_ref().map(|due| match due_date(task) {
            Some(date) if date < today => format!("overdue, {}", due.string),
            _ => due.string.clone(),
        });
        let subtitle = [Some(project.to_owned()), when].into_iter().flatten().filter(|part| !part.is_empty());
        Item::task(&task.content, &subtitle.collect::<Vec<_>>().join(" · "), &task.id)
    }
}

/// The order to handle the requests waiting at once in. A copy goes before the
/// loads, since someone is waiting on it with the window open, and if it came
/// after a whole Todoist load the secret could land on the clipboard after
/// they had copied something else. A load asked for more than once, as each
/// start of pw or todo does, is done once. Settings and unlocking come first,
/// since everything after them may need them.
fn in_turn(mut waiting: Vec<Request>) -> Vec<Request> {
    let turn = |request: &Request| match request {
        Request::Configure(_) | Request::Unlock(_) => 0,
        Request::Copy { .. } => 1,
        Request::Close { .. } | Request::Add(_) => 2,
        Request::Logins | Request::Tasks => 3,
    };
    waiting.sort_by_key(turn);
    let (mut logins, mut tasks) = (false, false);
    waiting.retain(|request| match request {
        Request::Logins => !std::mem::replace(&mut logins, true),
        Request::Tasks => !std::mem::replace(&mut tasks, true),
        _ => true,
    });
    waiting
}

/// The day a task is due here, whatever its time.
fn due_date(task: &Task) -> Option<NaiveDate> {
    day_of(&task.due.as_ref()?.date, &Local)
}

/// A due time fixed to a time zone comes in UTC, ending in `Z`, and falls on
/// the day it is in `zone`, which may not be UTC's; a floating date or time
/// is the same day everywhere.
fn day_of(date: &str, zone: &impl TimeZone) -> Option<NaiveDate> {
    if date.ends_with('Z') {
        return DateTime::parse_from_rfc3339(date).ok().map(|time| time.with_timezone(zone).date_naive());
    }
    NaiveDate::parse_from_str(date.get(..10)?, "%Y-%m-%d").ok()
}

/// A login's row: its name, then its username and the site it is for, by
/// which it is found as well.
pub fn login_row(login: &Login) -> Item {
    let site = login.uris.first().map(|uri| host_of(uri));
    let subtitle = [Some(login.username.as_str()), site].into_iter().flatten().filter(|part| !part.is_empty());
    Item::login(&login.name, &subtitle.collect::<Vec<_>>().join(" · "), &login.id)
}

/// `github.com` for `https://github.com/login`, and a saved address that is
/// not a web one as it is.
fn host_of(uri: &str) -> &str {
    let rest = uri.split_once("://").map_or(uri, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

/// How a secret reaches the clipboard: the real one, or a test's record.
type CopySecret = Box<dyn Fn(&str, Duration) -> anyhow::Result<()> + Send>;

/// The window's end of the thread.
pub struct Accounts {
    requests: Sender<Request>,
}

impl Accounts {
    pub fn spawn(config: BitwardenConfig, ui: UiSender) -> Self {
        let copy: CopySecret = Box::new(crate::clipboard::system::write_secret);
        let (requests, waiting) = channel();
        let worker = Worker::new(config, todoist::API, copy);
        thread::spawn(move || worker.serve(waiting, |reply| ui.send(UiEvent::Accounts(reply))));
        Self { requests }
    }

    pub fn send(&self, request: Request) {
        // The thread lives as long as the window does.
        let _ = self.requests.send(request);
    }
}

struct Worker {
    config: BitwardenConfig,
    bitwarden: Bitwarden,
    api: String,
    token: Option<String>,
    copy: CopySecret,
}

impl Worker {
    fn new(config: BitwardenConfig, api: &str, copy: CopySecret) -> Self {
        Self { bitwarden: Bitwarden::new(config.port), config, api: api.to_owned(), token: None, copy }
    }

    fn serve(mut self, requests: Receiver<Request>, reply: impl Fn(Reply)) {
        while let Ok(first) = requests.recv() {
            let waiting = std::iter::once(first).chain(requests.try_iter()).collect();
            for request in in_turn(waiting) {
                if let Some(answer) = self.handle(request) {
                    reply(answer);
                }
            }
        }
    }

    fn handle(&mut self, request: Request) -> Option<Reply> {
        Some(match request {
            Request::Configure(config) => {
                if config.port != self.config.port {
                    self.bitwarden = Bitwarden::new(config.port);
                }
                if config.todoist_item != self.config.todoist_item {
                    self.token = None;
                }
                self.config = config;
                return None;
            }
            Request::Logins => Reply::Logins(self.bitwarden.logins().map_err(Trouble::from)),
            Request::Copy { id, field } => Reply::Copied(self.copy_field(&id, field).map(|()| field)),
            Request::Unlock(password) => Reply::Unlocked(self.bitwarden.unlock(&password).map_err(Trouble::from)),
            Request::Tasks => Reply::Tasks(self.tasks()),
            Request::Close { id } => {
                let outcome = self.todoist(|todoist| todoist.close(&id));
                Reply::Closed { id, outcome }
            }
            Request::Add(text) => {
                let outcome = self.todoist(|todoist| todoist.quick_add(&text));
                Reply::Added { text, outcome }
            }
        })
    }

    fn copy_field(&self, id: &str, field: Field) -> Result<(), Trouble> {
        let value = self.bitwarden.field(id, field)?;
        let keep_for = Duration::from_secs(self.config.clear_after_seconds);
        (self.copy)(&value, keep_for).map_err(|problem| Trouble::Clipboard(format!("{problem:#}")))
    }

    fn tasks(&mut self) -> Result<TaskList, Trouble> {
        let resources = self.todoist(Todoist::resources)?;
        let tasks = self.todoist(Todoist::tasks)?;
        let projects = resources.projects.into_iter().map(|project| (project.id, project.name)).collect();
        Ok(TaskList { tasks, projects })
    }

    /// Calls Todoist with the token, reading it from the vault first if it
    /// is not known yet, and again once if Todoist turns a known one down,
    /// since it may have been changed there.
    fn todoist<T>(&mut self, call: impl Fn(&Todoist) -> Result<T, todoist::Problem>) -> Result<T, Trouble> {
        let was_known = self.token.is_some();
        let token = self.token()?;
        match call(&Todoist::at(&self.api, token)) {
            Err(todoist::Problem::Refused) if was_known => {
                self.token = None;
                let token = self.token()?;
                Ok(call(&Todoist::at(&self.api, token))?)
            }
            done => Ok(done?),
        }
    }

    fn token(&mut self) -> Result<String, Trouble> {
        if let Some(token) = &self.token {
            return Ok(token.clone());
        }
        let token = self.bitwarden.token(&self.config.todoist_item)?;
        self.token = Some(token.clone());
        Ok(token)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use fake_server::{FakeServer, Reply as Canned};
    use serde_json::json;

    use super::*;

    fn config(port: u16) -> BitwardenConfig {
        BitwardenConfig { port, ..BitwardenConfig::default() }
    }

    fn no_copy() -> CopySecret {
        Box::new(|_, _| panic!("nothing should be copied"))
    }

    fn token_list() -> serde_json::Value {
        json!({ "success": true, "data": { "data": [{ "name": "Todoist API token", "notes": "t0k" }] } })
    }

    #[test]
    fn a_copied_field_goes_from_the_vault_to_the_clipboard_and_is_kept_for_a_while() {
        let vault = FakeServer::start(vec![Canned::json(
            200,
            json!({ "success": true, "data": { "object": "string", "data": "hunter2" } }),
        )]);
        let copied = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&copied);
        let copy: CopySecret = Box::new(move |text, keep_for| {
            record.lock().unwrap().push((text.to_owned(), keep_for));
            Ok(())
        });
        let mut worker = Worker::new(config(vault.port()), "http://unused", copy);
        let reply = worker.handle(Request::Copy { id: "a1".into(), field: Field::Password });
        assert!(matches!(reply, Some(Reply::Copied(Ok(Field::Password)))), "{reply:?}");
        assert_eq!(*copied.lock().unwrap(), [("hunter2".to_owned(), Duration::from_secs(30))]);
        assert_eq!(vault.requests()[0].target, "/object/password/a1");
    }

    #[test]
    fn a_locked_vault_is_said_to_be_locked() {
        let vault =
            FakeServer::start(vec![Canned::json(400, json!({ "success": false, "message": "Vault is locked." }))]);
        let mut worker = Worker::new(config(vault.port()), "http://unused", no_copy());
        let Some(Reply::Logins(Err(trouble))) = worker.handle(Request::Logins) else { panic!("no logins reply") };
        assert!(trouble.is_locked());
    }

    #[test]
    fn tasks_come_with_their_projects_names_and_the_token_is_read_once() {
        let vault = FakeServer::start(vec![Canned::json(200, token_list())]);
        let todoist = FakeServer::start(vec![
            Canned::json(200, json!({ "projects": [{ "id": "p1", "name": "Home" }] })),
            Canned::json(200, json!({ "results": [{ "id": "1", "content": "Pay rent", "project_id": "p1" }] })),
            Canned::json(200, json!({})),
        ]);
        let api = format!("http://127.0.0.1:{}", todoist.port());
        let mut worker = Worker::new(config(vault.port()), &api, no_copy());
        let Some(Reply::Tasks(Ok(list))) = worker.handle(Request::Tasks) else { panic!("no tasks") };
        assert_eq!(list.tasks[0].content, "Pay rent");
        assert_eq!(list.projects["p1"], "Home");
        let Some(Reply::Closed { id, outcome }) = worker.handle(Request::Close { id: "1".into() }) else {
            panic!("no closed reply")
        };
        assert_eq!((id.as_str(), outcome), ("1", Ok(())));
        assert_eq!(vault.requests().len(), 1);
        let calls: Vec<_> = todoist.requests().into_iter().map(|request| (request.method, request.target)).collect();
        assert_eq!(calls[2], ("POST".to_owned(), "/tasks/1/close".to_owned()));
        assert!(todoist.requests().iter().all(|request| request.header("authorization") == Some("Bearer t0k")));
    }

    #[test]
    fn a_turned_down_token_is_read_again_once() {
        let vault = FakeServer::start(vec![Canned::json(200, token_list()), Canned::json(200, token_list())]);
        let todoist = FakeServer::start(vec![
            Canned::json(200, json!({ "id": "9", "content": "first" })),
            Canned::json(401, json!({})),
            Canned::json(200, json!({ "id": "10", "content": "second" })),
        ]);
        let api = format!("http://127.0.0.1:{}", todoist.port());
        let mut worker = Worker::new(config(vault.port()), &api, no_copy());
        assert!(matches!(worker.handle(Request::Add("first".into())), Some(Reply::Added { outcome: Ok(_), .. })));
        let Some(Reply::Added { text, outcome: Ok(task) }) = worker.handle(Request::Add("second tomorrow".into()))
        else {
            panic!("not added after the token was read again")
        };
        assert_eq!((text.as_str(), task.content.as_str()), ("second tomorrow", "second"));
        assert_eq!(vault.requests().len(), 2);
        let sent: serde_json::Value = serde_json::from_str(&todoist.requests()[2].body).unwrap();
        assert_eq!(sent, json!({ "text": "second tomorrow" }));
    }

    fn task(id: &str, content: &str, due: Option<&str>, priority: u8) -> Task {
        let due = due.map(|date| todoist::Due { date: date.into(), string: format!("on {date}"), is_recurring: false });
        Task { id: id.into(), content: content.into(), project_id: "p1".into(), due, priority, ..Task::default() }
    }

    #[test]
    fn with_nothing_typed_the_tasks_due_today_and_before_are_listed_earliest_first() {
        let list = TaskList {
            tasks: vec![
                task("1", "Later", Some("2026-12-25"), 1),
                task("2", "Today, low", Some("2026-12-21"), 1),
                task("3", "Undated", None, 4),
                task("4", "Today at five, urgent", Some("2026-12-21T17:00:00"), 4),
                task("5", "Last week", Some("2026-12-14"), 1),
            ],
            projects: HashMap::from([("p1".to_owned(), "Home".to_owned())]),
        };
        let today = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let (every, due) = list.rows(today);
        assert_eq!(every.len(), 5);
        let titles: Vec<&str> = due.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["Last week", "Today at five, urgent", "Today, low"]);
        assert_eq!(due[0].subtitle, "Home · overdue, on 2026-12-14");
        assert_eq!((due[0].kind, due[0].target.as_str()), (crate::item::ItemKind::Task, "5"));
        assert_eq!(every[2].subtitle, "Home");
    }

    #[test]
    fn a_due_time_fixed_in_utc_falls_on_the_day_it_is_here() {
        let baghdad = chrono::FixedOffset::east_opt(3 * 3600).unwrap();
        let day = |year, month, day| NaiveDate::from_ymd_opt(year, month, day);
        assert_eq!(day_of("2026-12-21T22:30:00Z", &baghdad), day(2026, 12, 22));
        assert_eq!(day_of("2026-12-21T22:30:00", &baghdad), day(2026, 12, 21), "a floating time");
        assert_eq!(day_of("2026-12-21", &baghdad), day(2026, 12, 21));
        assert_eq!(day_of("soon", &baghdad), None);
    }

    #[test]
    fn a_login_row_shows_its_username_and_site() {
        let login = |username: &str, uris: &[&str]| Login {
            id: "i".into(),
            name: "GitHub".into(),
            username: username.into(),
            uris: uris.iter().map(|uri| (*uri).to_owned()).collect(),
            has_totp: false,
        };
        assert_eq!(login_row(&login("me", &["https://www.github.com/login?x=1"])).subtitle, "me · github.com");
        assert_eq!(login_row(&login("", &["androidapp://com.x"])).subtitle, "com.x");
        assert_eq!(login_row(&login("me", &[])).subtitle, "me");
        assert_eq!(login_row(&login("", &[])).target, "i");
    }

    #[test]
    fn a_copy_waiting_behind_loads_goes_first_and_each_load_is_done_once() {
        let waiting = vec![
            Request::Tasks,
            Request::Logins,
            Request::Tasks,
            Request::Copy { id: "a1".into(), field: Field::Password },
            Request::Unlock("pw".into()),
            Request::Logins,
        ];
        let name = |request: &Request| match request {
            Request::Unlock(_) => "unlock",
            Request::Copy { .. } => "copy",
            Request::Tasks => "tasks",
            Request::Logins => "logins",
            _ => "other",
        };
        let order: Vec<&str> = in_turn(waiting).iter().map(name).collect();
        assert_eq!(order, ["unlock", "copy", "tasks", "logins"]);
    }

    #[test]
    fn a_new_config_needs_no_reply() {
        let mut worker = Worker::new(config(1), "http://unused", no_copy());
        worker.token = Some("old".into());
        let changed = BitwardenConfig { todoist_item: "Other".into(), ..config(1) };
        assert!(worker.handle(Request::Configure(changed)).is_none());
        assert_eq!(worker.token, None);
    }
}
