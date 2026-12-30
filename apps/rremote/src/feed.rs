//! What the page asks for, as JSON: the sessions and limits from rAgents'
//! state file, and rServers' rows. The rules are those two apps' own, through
//! `crates/agents` and `crates/servers`; only the shape is decided here.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agents::usage::{self, Level};
use serde::Serialize;
use servers::board::{self, Kind, Row, State};
use servers::{Detail, Finished, Places};
use settings::Watched;

/// How long one round of asking the servers serves everyone who asks: a few
/// seconds, so two phones, or a phone and a browser, cost one round.
const KEEP: Duration = Duration::from_secs(4);

#[derive(Debug, Serialize)]
pub struct Now {
    /// Unix milliseconds on this PC, which `at` in each session is measured by.
    now: u64,
    sessions: Vec<Session>,
    limits: Vec<Limit>,
    problem: Option<String>,
}

#[derive(Debug, Serialize)]
struct Session {
    name: String,
    project: String,
    state: &'static str,
    at: u64,
    prompt: Option<String>,
}

#[derive(Debug, Serialize)]
struct Limit {
    name: &'static str,
    percent: u32,
    level: &'static str,
    resets: String,
}

/// Claude Code's sessions, most urgent first as rAgents sorts them.
pub fn now(state_file: &Path) -> Now {
    let (agents, unread) = match agents::read(state_file) {
        Ok(agents) => (agents, None),
        Err(problem) => (agents::Agents::default(), Some(problem)),
    };
    let sessions = agents.rows.into_iter().map(|session| Session {
        project: Path::new(&session.folder).file_name().unwrap_or_default().to_string_lossy().into_owned(),
        name: session.name,
        state: session.state.name(),
        at: session.at,
        prompt: session.prompt.filter(|prompt| !prompt.trim().is_empty()),
    });
    let limits = usage::meters(&agents.usage, &chrono::Local::now()).into_iter().map(|meter| Limit {
        name: meter.name,
        percent: meter.percent,
        level: match meter.level {
            Level::Calm => "calm",
            Level::High => "high",
            Level::Full => "full",
        },
        resets: meter.resets,
    });
    Now {
        now: unix_milliseconds(),
        sessions: sessions.collect(),
        limits: limits.collect(),
        problem: unread.or(agents.problem),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Board {
    servers: Vec<Server>,
    problem: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct Server {
    #[serde(flatten)]
    line: Line,
    /// Its downloads or its queue.
    items: Vec<Line>,
}

#[derive(Debug, Clone, Serialize)]
struct Line {
    title: String,
    state: &'static str,
    status: String,
    facts: Vec<String>,
    progress: Option<f64>,
}

impl From<Row> for Line {
    fn from(row: Row) -> Self {
        Self {
            title: row.title,
            state: match row.state {
                State::Asking => "asking",
                State::On => "on",
                State::Busy => "busy",
                State::Off => "off",
                State::Wrong => "wrong",
                State::Unwanted => "unwanted",
            },
            // There is no s to press here.
            status: if row.status == board::STACK_STOPPED { "Stack stopped".to_owned() } else { row.status },
            // An address on this PC leads nowhere from a phone.
            facts: row.facts.into_iter().filter(|fact| !fact.contains("localhost:")).collect(),
            progress: row.progress,
        }
    }
}

/// The servers, asked by whichever request finds the last answer too old. The
/// lock is held while asking, so requests at the same moment share one round.
pub struct Servers {
    asking: Mutex<Asking>,
}

struct Asking {
    places: Places,
    problem: Option<String>,
    config: Watched,
    last: Option<(Instant, Board)>,
}

impl Servers {
    /// Where each server is comes from rServers' config, read again when it changes.
    pub fn new(config: PathBuf) -> Self {
        let (places, problem) = places(&config);
        Self { asking: Mutex::new(Asking { places, problem, config: Watched::new(config), last: None }) }
    }

    pub fn board(&self) -> Board {
        let mut asking = self.asking.lock().unwrap_or_else(PoisonError::into_inner);
        asking.read_config_again();
        if let Some((_, board)) = asking.last.as_ref().filter(|(at, _)| at.elapsed() < KEEP) {
            return board.clone();
        }
        let rows = board::rows(Some(&servers::ask(&asking.places, Detail::Full)));
        let board = Board { servers: group(rows), problem: asking.problem.clone() };
        asking.last = Some((Instant::now(), board.clone()));
        board
    }

    /// The downloads that completed last, for the notifications; `None` while
    /// qBittorrent does not answer. Asked without the lock, so the page never
    /// waits for it.
    pub fn finished(&self) -> Option<Vec<Finished>> {
        let places = {
            let mut asking = self.asking.lock().unwrap_or_else(PoisonError::into_inner);
            asking.read_config_again();
            asking.places.clone()
        };
        servers::finished(&places)
    }
}

impl Asking {
    fn read_config_again(&mut self) {
        if let Some((places, problem)) = self.config.read_again(places) {
            (self.places, self.problem, self.last) = (places, problem, None);
        }
    }
}

fn places(config: &Path) -> (Places, Option<String>) {
    let (config, problem) = servers::config::load(config);
    (Places::of(&config, &settings::home_folder()), problem.map(|problem| format!("rServers' {problem}")))
}

/// Each server with its items under it, in the popup's order.
fn group(rows: Vec<Row>) -> Vec<Server> {
    let mut servers: Vec<Server> = Vec::new();
    for row in rows {
        match (row.kind, servers.last_mut()) {
            (Kind::Item, Some(server)) => server.items.push(row.into()),
            _ => servers.push(Server { line: row.into(), items: Vec::new() }),
        }
    }
    servers
}

pub fn unix_milliseconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};
    use servers::board::Server as Name;

    use super::*;

    fn seen(value: &impl Serialize) -> Value {
        serde_json::to_value(value).unwrap()
    }

    #[test]
    fn a_session_is_named_with_its_project_and_what_it_was_asked() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("state.json");
        let resets = unix_milliseconds() / 1000 + 3600;
        let state = json!({
            "rows": [
                {"key": "a", "name": "fix-bar", "folder": "/p/dotfiles", "state": "waiting", "at": 5, "prompt": "Fix the bar"},
                {"key": "b", "name": "b", "folder": "/p/app", "state": "done", "at": 4, "prompt": " "},
            ],
            "usage": {"five_hour": {"used_percentage": 72.0, "resets_at": resets}},
        });
        fs::write(&file, state.to_string()).unwrap();
        let now = seen(&now(&file));
        assert_eq!(
            now["sessions"],
            json!([
                {"name": "fix-bar", "project": "dotfiles", "state": "waiting", "at": 5, "prompt": "Fix the bar"},
                {"name": "b", "project": "app", "state": "done", "at": 4, "prompt": null},
            ])
        );
        assert_eq!((&now["limits"][0]["percent"], &now["limits"][0]["level"]), (&json!(72), &json!("high")));
        assert_eq!(now["problem"], Value::Null);
    }

    #[test]
    fn a_state_file_that_cannot_be_read_says_so_instead_of_nothing_running() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("state.json");
        fs::write(&file, "{").unwrap();
        assert!(seen(&now(&file))["problem"].as_str().unwrap().contains("state file"));
        assert_eq!(seen(&now(&folder.path().join("none")))["problem"], Value::Null);
    }

    fn row(server: Name, kind: Kind, state: State, title: &str, status: &str) -> Row {
        Row { server, kind, state, title: title.into(), status: status.into(), facts: Vec::new(), progress: None }
    }

    #[test]
    fn downloads_sit_under_their_server() {
        let servers = seen(&group(vec![
            row(Name::Gluetun, Kind::Server, State::On, "Gluetun", "Tunnel up"),
            row(Name::Qbittorrent, Kind::Server, State::Busy, "qBittorrent", "Downloading 1"),
            row(Name::Qbittorrent, Kind::Item, State::Off, "Linux.iso", "42%"),
            row(Name::Sonarr, Kind::Server, State::On, "Sonarr", "Queue empty"),
        ]));
        assert_eq!(servers.as_array().unwrap().len(), 3);
        assert_eq!(servers[1]["title"], "qBittorrent");
        assert_eq!(
            (&servers[1]["items"][0]["title"], &servers[1]["items"][0]["state"]),
            (&json!("Linux.iso"), &json!("off"))
        );
        assert_eq!(servers[2]["items"], json!([]));
    }

    #[test]
    fn an_address_only_this_pc_can_open_is_left_out() {
        let mut jellyfin = row(Name::Jellyfin, Kind::Server, State::On, "Jellyfin", "Serving");
        jellyfin.facts = vec!["localhost:8096".into(), "version 12.4.0".into()];
        assert_eq!(Line::from(jellyfin).facts, ["version 12.4.0"]);
    }

    #[test]
    fn a_stopped_stack_names_no_key_to_press() {
        let stopped = row(Name::Gluetun, Kind::Server, State::Wrong, "Gluetun", board::STACK_STOPPED);
        assert_eq!(Line::from(stopped).status, "Stack stopped");
    }
}
