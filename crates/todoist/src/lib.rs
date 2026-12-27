//! Todoist's API (v1), only as far as rTasks and rLauncher use it: the
//! projects, sections, labels, filters and people in one sync call, every
//! active task a page at a time, a filter's tasks, adding a task (in Quick
//! Add's words, or with each part given), ticking one off and changing one.
//! The token comes from Bitwarden Secrets Manager; see the bitwarden crate.
//!
//! HTTPS goes through rustls with no provider of its own: the program installs
//! ring's as the process default before the first call.

use std::fmt;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local, NaiveDate, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const API: &str = "https://api.todoist.com/api/v1";
/// Todoist's largest page.
const PAGE: &str = "200";
/// More tasks than anyone keeps active; a stop in case paging never ends.
const MOST_TASKS: usize = 5000;
/// What the sync call asks for. Tasks come from `/tasks`, which pages.
const RESOURCES: &str =
    r#"["labels","filters","workspace_filters","projects","sections","collaborators","collaborator_states"]"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Offline,
    /// The token was turned down: changed in Todoist, or the wrong item.
    Refused,
    Status(u16),
    Unreadable(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Offline => write!(f, "Can't reach Todoist (offline?)"),
            Problem::Refused => write!(f, "Todoist refused the API token"),
            Problem::Status(code) => write!(f, "Todoist answered {code}"),
            Problem::Unreadable(why) => write!(f, "Unreadable reply from Todoist: {why}"),
        }
    }
}

impl From<ureq::Error> for Problem {
    fn from(error: ureq::Error) -> Self {
        use ureq::Error as E;
        match error {
            E::StatusCode(401 | 403) => Problem::Refused,
            E::StatusCode(code) => Problem::Status(code),
            E::Json(why) => Problem::Unreadable(why.to_string()),
            unreadable @ (E::Protocol(_) | E::Decompress(..) | E::BodyExceedsLimit(_)) => {
                Problem::Unreadable(unreadable.to_string())
            }
            // No connection, a proxy that turned it away, a failed handshake.
            _ => Problem::Offline,
        }
    }
}

/// Where an item sits among its kind. Todoist sends a fractional `order_key`
/// for some kinds and a number for others; `item_order` is gone from filters
/// since API v1.11.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Order {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_order: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_order: Option<i64>,
}

impl Order {
    pub fn compare(&self, other: &Order) -> std::cmp::Ordering {
        if let (Some(mine), Some(theirs)) = (&self.order_key, &other.order_key) {
            return mine.cmp(theirs);
        }
        let number = |order: &Order| order.item_order.or(order.child_order).unwrap_or(0);
        number(self).cmp(&number(other))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub inbox_project: bool,
    /// Shared with other people, whom its tasks can then be assigned to.
    #[serde(default)]
    pub is_shared: bool,
    #[serde(default)]
    pub is_deleted: bool,
    #[serde(default)]
    pub is_archived: bool,
    #[serde(flatten)]
    pub order: Order,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Section {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub section_order: i64,
    #[serde(default)]
    pub is_deleted: bool,
    #[serde(default)]
    pub is_archived: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Label {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub is_deleted: bool,
    #[serde(flatten)]
    pub order: Order,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Filter {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub is_deleted: bool,
    #[serde(flatten)]
    pub order: Order,
}

/// Someone a project is shared with, this account's own user included.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Person {
    pub id: String,
    #[serde(default)]
    pub full_name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub is_deleted: bool,
}

/// That a person is in a project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Membership {
    pub project_id: String,
    pub user_id: String,
    /// `active`, or `invited` until they accept.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub is_deleted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Due {
    /// `2026-12-21`, or with a time, `2026-12-21T17:00:00`; a time fixed to a
    /// time zone comes in UTC, `2026-12-21T14:00:00Z`. [`Due::here`] reads it.
    pub date: String,
    /// Todoist's own words for it: "every monday", "18 Dec".
    #[serde(default)]
    pub string: String,
    #[serde(default)]
    pub is_recurring: bool,
}

impl Due {
    /// The day it is due on this machine's clock, and the time if it has one.
    pub fn here(&self) -> Option<(NaiveDate, Option<NaiveTime>)> {
        self.in_zone(&Local)
    }

    /// The day and time it is due on the clock of `zone`. A time fixed to a
    /// time zone comes in UTC and may fall on another day there; a floating
    /// date or time is the same on every clock.
    pub fn in_zone(&self, zone: &impl TimeZone) -> Option<(NaiveDate, Option<NaiveTime>)> {
        if self.date.ends_with('Z') {
            let at = DateTime::parse_from_rfc3339(&self.date).ok()?.with_timezone(zone).naive_local();
            return Some((at.date(), Some(at.time())));
        }
        let day = NaiveDate::parse_from_str(self.date.get(..10)?, "%Y-%m-%d").ok()?;
        let time = self.date.get(11..16).and_then(|time| NaiveTime::parse_from_str(time, "%H:%M").ok());
        Some((day, time))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Task {
    pub id: String,
    pub content: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub section_id: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub due: Option<Due>,
    /// 4 is the most urgent (p1 in the apps), 1 the least (no priority).
    #[serde(default = "lowest_priority")]
    pub priority: u8,
    /// Who it is assigned to, in a shared project.
    #[serde(default)]
    pub responsible_uid: Option<String>,
    /// Only counts among the task's siblings.
    #[serde(default)]
    pub child_order: i64,
}

fn lowest_priority() -> u8 {
    1
}

/// What the sync call brings back.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Resources {
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub labels: Vec<Label>,
    #[serde(default)]
    pub filters: Vec<Filter>,
    /// Filters shared in a workspace; they come after the personal ones.
    #[serde(default)]
    pub workspace_filters: Vec<Filter>,
    #[serde(default)]
    pub collaborators: Vec<Person>,
    #[serde(default)]
    pub collaborator_states: Vec<Membership>,
}

/// A task to add with each part given, rather than in Quick Add's words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewTask {
    pub content: String,
    pub description: String,
    /// The Inbox when `None`.
    pub project_id: Option<String>,
    pub section_id: Option<String>,
    pub labels: Vec<String>,
    /// As `Task::priority`; nought for none given.
    pub priority: u8,
    pub assignee_id: Option<String>,
    /// The date in English words, which Todoist reads.
    pub due: Option<String>,
}

/// One change to a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Content(String),
    Description(String),
    /// Every label it is to have.
    Labels(Vec<String>),
    /// As `Task::priority`.
    Priority(u8),
    /// A date in English words, which Todoist reads; `None` takes it away.
    Due(Option<String>),
    Assignee(Option<String>),
    Place {
        project: String,
        section: Option<String>,
    },
}

impl Change {
    /// The change as it shows until Todoist has answered. A new date is only
    /// its words: which day they mean is Todoist's to say.
    pub fn apply(&self, task: &mut Task) {
        match self.clone() {
            Change::Content(content) => task.content = content,
            Change::Description(description) => task.description = description,
            Change::Labels(labels) => task.labels = labels,
            Change::Priority(priority) => task.priority = priority,
            Change::Due(words) => task.due = words.map(|string| Due { string, ..Due::default() }),
            Change::Assignee(person) => task.responsible_uid = person,
            Change::Place { project, section } => {
                (task.project_id, task.section_id) = (project, section);
                // Todoist takes a moved subtask out from under its parent.
                task.parent_id = None;
            }
        }
    }
}

/// A person's id as the API takes it: a number, though it sends it as text.
fn person_number(id: &str) -> serde_json::Value {
    id.parse::<u64>().map_or_else(|_| id.into(), Into::into)
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    results: Vec<Task>,
    #[serde(default)]
    next_cursor: Option<String>,
}

pub struct Todoist {
    agent: ureq::Agent,
    api: String,
    token: String,
}

impl Todoist {
    /// The API at `api`: `API`, or a fake one in tests.
    pub fn at(api: &str, token: String) -> Self {
        Self { agent: shared_agent(), api: api.trim_end_matches('/').to_owned(), token }
    }

    fn authorization(&self) -> String {
        format!("Bearer {}", self.token)
    }

    pub fn resources(&self) -> Result<Resources, Problem> {
        let form = [("sync_token", "*"), ("resource_types", RESOURCES)];
        let mut reply = self
            .agent
            .post(format!("{}/sync", self.api))
            .header("Authorization", self.authorization())
            .send_form(form)?;
        Ok(reply.body_mut().read_json()?)
    }

    /// Every active task.
    pub fn tasks(&self) -> Result<Vec<Task>, Problem> {
        self.pages("tasks", &[])
    }

    /// The tasks a filter's query finds, in the order Todoist gives them.
    pub fn filter(&self, query: &str) -> Result<Vec<Task>, Problem> {
        self.pages("tasks/filter", &[("query", query)])
    }

    fn pages(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<Task>, Problem> {
        let mut tasks = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut request = self
                .agent
                .get(format!("{}/{path}", self.api))
                .header("Authorization", self.authorization())
                .query("limit", PAGE)
                .query_pairs(query.iter().copied());
            if let Some(cursor) = &cursor {
                request = request.query("cursor", cursor);
            }
            let page: Page = request.call()?.body_mut().read_json()?;
            tasks.extend(page.results);
            match page.next_cursor {
                Some(next) if !next.is_empty() && tasks.len() < MOST_TASKS => cursor = Some(next),
                _ => return Ok(tasks),
            }
        }
    }

    /// Ticks the task off; a repeating one moves on to its next date.
    pub fn close(&self, id: &str) -> Result<(), Problem> {
        self.agent
            .post(format!("{}/tasks/{id}/close", self.api))
            .header("Authorization", self.authorization())
            .send_empty()?;
        Ok(())
    }

    /// Makes `change` to the task.
    pub fn change(&self, id: &str, change: &Change) -> Result<(), Problem> {
        let update = format!("tasks/{id}");
        match change {
            Change::Content(content) => self.post(&update, json!({ "content": content })),
            Change::Description(description) => self.post(&update, json!({ "description": description })),
            Change::Labels(labels) => self.post(&update, json!({ "labels": labels })),
            Change::Priority(priority) => self.post(&update, json!({ "priority": priority })),
            Change::Due(Some(words)) => self.post(&update, json!({ "due_string": words, "due_lang": "en" })),
            Change::Due(None) => self.clear_due(id),
            Change::Assignee(person) => {
                self.post(&update, json!({ "assignee_id": person.as_deref().map(person_number) }))
            }
            // A section says which project it is in.
            Change::Place { section: Some(section), .. } => {
                self.post(&format!("{update}/move"), json!({ "section_id": section }))
            }
            Change::Place { project, section: None } => {
                self.post(&format!("{update}/move"), json!({ "project_id": project }))
            }
        }
    }

    fn post(&self, path: &str, body: serde_json::Value) -> Result<(), Problem> {
        self.agent
            .post(format!("{}/{path}", self.api))
            .header("Authorization", self.authorization())
            .send_json(body)?;
        Ok(())
    }

    /// Takes the date away. Updating a task leaves out how, a null date being
    /// one left unchanged there, so this is the sync call's command, whose
    /// date is null for none.
    fn clear_due(&self, id: &str) -> Result<(), Problem> {
        // Todoist runs a command once for each uuid, which only has to be new.
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let uuid = format!("{:08x}-{:04x}-4000-8000-{:012x}", now >> 64, (now >> 48) & 0xffff, now & 0xffff_ffff_ffff);
        let commands = json!([{ "type": "item_update", "uuid": uuid, "args": { "id": id, "due": null } }]);
        let mut reply = self
            .agent
            .post(format!("{}/sync", self.api))
            .header("Authorization", self.authorization())
            .send_form([("commands", commands.to_string())])?;
        // A refused command still answers 200, with the reason in its place.
        let answer: serde_json::Value = reply.body_mut().read_json()?;
        match &answer["sync_status"][&uuid] {
            serde_json::Value::String(ok) if ok == "ok" => Ok(()),
            refused => Err(Problem::Status(refused["http_code"].as_u64().map_or(400, |code| code as u16))),
        }
    }

    /// Adds a task whose parts are given, and gives it back as Todoist made it.
    pub fn create(&self, new: &NewTask) -> Result<Task, Problem> {
        let mut body = json!({ "content": new.content });
        let mut put = |key: &str, value: Option<serde_json::Value>| {
            if let Some(value) = value {
                body[key] = value;
            }
        };
        put("description", (!new.description.is_empty()).then(|| new.description.as_str().into()));
        put("project_id", new.project_id.as_deref().map(Into::into));
        put("section_id", new.section_id.as_deref().map(Into::into));
        put("labels", (!new.labels.is_empty()).then(|| new.labels.clone().into()));
        put("priority", (new.priority > 0).then(|| new.priority.into()));
        put("assignee_id", new.assignee_id.as_deref().map(person_number));
        put("due_string", new.due.as_deref().map(Into::into));
        put("due_lang", new.due.is_some().then(|| "en".into()));
        let mut reply = self
            .agent
            .post(format!("{}/tasks", self.api))
            .header("Authorization", self.authorization())
            .send_json(body)?;
        Ok(reply.body_mut().read_json()?)
    }

    /// Adds a task the way Todoist's Quick Add reads it: `Pay rent tomorrow
    /// 5pm #Home @Bills p1`. Gives back the task as Todoist made it.
    pub fn quick_add(&self, text: &str) -> Result<Task, Problem> {
        let mut reply = self
            .agent
            .post(format!("{}/tasks/quick", self.api))
            .header("Authorization", self.authorization())
            .send_json(json!({ "text": text }))?;
        Ok(reply.body_mut().read_json()?)
    }
}

/// One agent for every `Todoist`, so its connections are kept and reused: the
/// callers make a `Todoist` per call, and a load is a dozen calls, each of which
/// would otherwise open its own TLS connection. Clones share the pool.
fn shared_agent() -> ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT
        .get_or_init(|| ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into())
        .clone()
}

/// The task's page in Todoist, which opens the app or the website.
pub fn task_address(id: &str) -> String {
    format!("https://app.todoist.com/app/task/{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    use fake_server::{FakeServer, Reply, Request};

    fn body(request: &Request) -> serde_json::Value {
        serde_json::from_str(&request.body).unwrap()
    }

    #[test]
    fn a_due_time_fixed_in_utc_falls_on_the_day_and_hour_it_is_here() {
        let due = |date: &str| Due { date: date.into(), ..Due::default() };
        let baghdad = chrono::FixedOffset::east_opt(3 * 3600).unwrap();
        let five_west = chrono::FixedOffset::west_opt(5 * 3600).unwrap();
        let at = |year, month, day, time: Option<(u32, u32)>| {
            let time = time.map(|(hour, minute)| NaiveTime::from_hms_opt(hour, minute, 0).unwrap());
            Some((NaiveDate::from_ymd_opt(year, month, day).unwrap(), time))
        };
        assert_eq!(due("2026-12-21T22:30:00Z").in_zone(&baghdad), at(2026, 12, 22, Some((1, 30))));
        assert_eq!(due("2026-12-22T01:00:00.000000Z").in_zone(&five_west), at(2026, 12, 21, Some((20, 0))));
        assert_eq!(due("2026-12-21T22:30:00").in_zone(&baghdad), at(2026, 12, 21, Some((22, 30))), "floating");
        assert_eq!(due("2026-12-21").in_zone(&baghdad), at(2026, 12, 21, None));
        assert_eq!(due("soon").in_zone(&baghdad), None);
    }

    fn task(id: &str) -> serde_json::Value {
        json!({ "id": id, "content": format!("Task {id}"), "project_id": "p" })
    }

    #[test]
    fn every_page_of_tasks_is_fetched_with_the_token() {
        let server = FakeServer::start(vec![
            Reply::json(200, json!({ "results": [task("1"), task("2")], "next_cursor": "abc" })),
            Reply::json(200, json!({ "results": [task("3")], "next_cursor": null })),
        ]);
        let tasks = Todoist::at(&server.address(), "secret".into()).tasks().unwrap();
        let ids: Vec<_> = tasks.iter().map(|task| task.id.as_str()).collect();
        assert_eq!(ids, ["1", "2", "3"]);
        let requests = server.requests();
        assert_eq!(requests[0].target, "/tasks?limit=200");
        assert_eq!(requests[1].target, "/tasks?limit=200&cursor=abc");
        assert!(requests.iter().all(|request| request.header("authorization") == Some("Bearer secret")));
    }

    #[test]
    fn a_filter_sends_its_query() {
        let server = FakeServer::start(vec![Reply::json(200, json!({ "results": [task("9")], "next_cursor": "" }))]);
        let tasks = Todoist::at(&server.address(), "t".into()).filter("today | overdue").unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(server.requests()[0].target, "/tasks/filter?limit=200&query=today%20%7C%20overdue");
    }

    #[test]
    fn the_sync_call_asks_for_everything_but_tasks() {
        let server = FakeServer::start(vec![Reply::json(
            200,
            json!({
                "projects": [{ "id": "p", "name": "Inbox", "inbox_project": true, "child_order": 0 }],
                "labels": [{ "id": "l", "name": "Review", "color": "red", "item_order": 2 }],
                "filters": [], "sync_token": "x", "full_sync": true
            }),
        )]);
        let resources = Todoist::at(&server.address(), "t".into()).resources().unwrap();
        assert!(resources.projects[0].inbox_project);
        assert_eq!(resources.labels[0].order.item_order, Some(2));
        let request = &server.requests()[0];
        assert_eq!((request.method.as_str(), request.target.as_str()), ("POST", "/sync"));
        assert!(request.body.starts_with("sync_token=*&resource_types="), "{}", request.body);
    }

    #[test]
    fn a_turned_down_token_and_a_closed_port_are_told_apart() {
        let server = FakeServer::start(vec![Reply::json(401, json!({}))]);
        assert_eq!(Todoist::at(&server.address(), "t".into()).tasks(), Err(Problem::Refused));
        let closed = FakeServer::closed_address();
        assert_eq!(Todoist::at(&closed, "t".into()).tasks(), Err(Problem::Offline));
    }

    #[test]
    fn each_change_is_sent_on_its_own_and_leaves_the_rest_alone() {
        let changes = [
            (Change::Content("New".into()), "/tasks/1", json!({ "content": "New" })),
            (Change::Description(String::new()), "/tasks/1", json!({ "description": "" })),
            (Change::Labels(vec![]), "/tasks/1", json!({ "labels": [] })),
            (Change::Priority(4), "/tasks/1", json!({ "priority": 4 })),
            (Change::Due(Some("friday".into())), "/tasks/1", json!({ "due_string": "friday", "due_lang": "en" })),
            (Change::Assignee(Some("267".into())), "/tasks/1", json!({ "assignee_id": 267 })),
            (Change::Assignee(None), "/tasks/1", json!({ "assignee_id": null })),
            (Change::Place { project: "p".into(), section: None }, "/tasks/1/move", json!({ "project_id": "p" })),
            (
                Change::Place { project: "p".into(), section: Some("s".into()) },
                "/tasks/1/move",
                json!({ "section_id": "s" }),
            ),
        ];
        let server = FakeServer::start(changes.iter().map(|_| Reply::json(200, task("1"))).collect());
        let todoist = Todoist::at(&server.address(), "t".into());
        for (change, target, sent) in &changes {
            todoist.change("1", change).unwrap();
            let request = server.requests().pop().unwrap();
            assert_eq!((request.target.as_str(), &body(&request)), (*target, sent), "{change:?}");
        }
    }

    #[test]
    fn a_date_is_taken_away_by_a_sync_command_whose_refusal_is_seen() {
        // The fake cannot know the uuid, so no command is ever said to be done.
        let server = FakeServer::start(vec![Reply::json(200, json!({ "sync_status": {} }))]);
        let refused = Todoist::at(&server.address(), "t".into()).change("1", &Change::Due(None));
        assert_eq!(refused, Err(Problem::Status(400)));
        let request = &server.requests()[0];
        assert_eq!(request.target, "/sync");
        assert!(request.body.starts_with("commands=") && request.body.contains("item_update"), "{}", request.body);
        assert!(request.body.contains("%22due%22%3Anull"), "{}", request.body);
    }

    #[test]
    fn a_new_task_sends_only_the_parts_it_was_given() {
        let server = FakeServer::start(vec![Reply::json(200, task("1")), Reply::json(200, task("2"))]);
        let todoist = Todoist::at(&server.address(), "t".into());
        todoist.create(&NewTask { content: "Milk".into(), ..NewTask::default() }).unwrap();
        let whole = NewTask {
            content: "Milk".into(),
            description: "Two".into(),
            project_id: Some("p".into()),
            section_id: Some("s".into()),
            labels: vec!["Shop".into()],
            priority: 4,
            assignee_id: Some("267".into()),
            due: Some("today".into()),
        };
        assert_eq!(todoist.create(&whole).unwrap().id, "2");
        let requests = server.requests();
        assert_eq!((requests[0].target.as_str(), body(&requests[0])), ("/tasks", json!({ "content": "Milk" })));
        assert_eq!(
            body(&requests[1]),
            json!({
                "content": "Milk", "description": "Two", "project_id": "p", "section_id": "s", "labels": ["Shop"],
                "priority": 4, "assignee_id": 267, "due_string": "today", "due_lang": "en",
            })
        );
    }

    #[test]
    fn quick_add_gives_back_the_new_task() {
        let server = FakeServer::start(vec![Reply::json(200, task("42"))]);
        let added = Todoist::at(&server.address(), "t".into()).quick_add("Pay rent tomorrow #Home").unwrap();
        assert_eq!(added.id, "42");
        assert_eq!(body(&server.requests()[0]), json!({ "text": "Pay rent tomorrow #Home" }));
    }

    #[test]
    fn a_task_without_optional_fields_still_reads() {
        let task: Task = serde_json::from_str(r#"{ "id": "1", "content": "x", "extra": 5 }"#).unwrap();
        assert_eq!((task.priority, task.labels.len(), task.due), (1, 0, None));
    }

    #[test]
    fn order_keys_win_over_numbers_when_both_sides_have_one() {
        let key =
            |key: &str, number| Order { order_key: Some(key.into()), item_order: Some(number), child_order: None };
        assert!(key("a", 9).compare(&key("b", 1)).is_lt());
        let number = |number| Order { item_order: Some(number), ..Order::default() };
        assert!(number(1).compare(&number(2)).is_lt());
        assert!(key("z", 1).compare(&number(2)).is_lt(), "without a key on both sides, the numbers decide");
    }
}
