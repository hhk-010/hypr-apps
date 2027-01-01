//! What the page asks for, as JSON: the sessions and limits from rAgents'
//! state file, rServers' rows, and the projects rProjects lists. The rules are
//! those apps' own, through `crates/agents`, `crates/servers` and
//! `crates/projects`; only the shape is decided here.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agents::usage::{self, Level};
use projects::Project;
use projects::git::GitState;
use serde::Serialize;
use servers::board::{self, Kind, Row, State};
use servers::{Detail, Finished, Places};
use settings::Watched;

/// How long one round of asking the servers serves everyone who asks: a few
/// seconds, so two phones, or a phone and a browser, cost one round.
const KEEP: Duration = Duration::from_secs(4);

/// The same for the projects, longer as git reads every one of them: the page
/// asks more often than that, for the sessions.
const KEEP_PROJECTS: Duration = Duration::from_secs(10);

#[derive(Debug, Serialize)]
struct Session {
    name: String,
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

impl From<agents::Session> for Session {
    fn from(session: agents::Session) -> Self {
        Self {
            name: session.name,
            state: session.state.name(),
            at: session.at,
            prompt: session.prompt.filter(|prompt| !prompt.trim().is_empty()),
        }
    }
}

impl From<usage::Meter> for Limit {
    fn from(meter: usage::Meter) -> Self {
        Self {
            name: meter.name,
            percent: meter.percent,
            level: match meter.level {
                Level::Calm => "calm",
                Level::High => "high",
                Level::Full => "full",
            },
            resets: meter.resets,
        }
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

/// The plan's limits, and the projects with Claude Code's sessions in them.
#[derive(Debug, Serialize)]
pub struct Work {
    /// Unix milliseconds on this PC, which every `at` is measured by.
    now: u64,
    limits: Vec<Limit>,
    projects: Vec<Place>,
    /// The sessions in no project.
    elsewhere: Vec<Session>,
    problem: Option<String>,
}

#[derive(Debug, Serialize)]
struct Place {
    #[serde(flatten)]
    repository: Repository,
    /// Most urgent first, as rAgents sorts them.
    sessions: Vec<Session>,
}

#[derive(Debug, Clone, Default, Serialize)]
struct Repository {
    #[serde(skip)]
    folder: PathBuf,
    name: String,
    branch: String,
    /// Uncommitted changes, and commits no remote has.
    changed: usize,
    unpushed: usize,
    behind: usize,
    /// Unix milliseconds of the last commit, and its subject.
    at: Option<u64>,
    subject: Option<String>,
    /// Why git could not read it.
    problem: Option<String>,
}

impl From<(Project, Result<GitState, String>)> for Repository {
    fn from((project, state): (Project, Result<GitState, String>)) -> Self {
        let Project { name, folder, .. } = project;
        match state {
            Ok(state) => Self {
                folder,
                name,
                behind: state.behind(),
                changed: state.changed,
                unpushed: state.unpushed,
                branch: state.branch,
                at: state.last_commit.as_ref().map(|commit| commit.at * 1000),
                subject: state.last_commit.map(|commit| commit.subject),
                problem: None,
            },
            Err(problem) => Self { folder, name, problem: Some(problem), ..Self::default() },
        }
    }
}

/// The projects, read by whichever request finds the last answer too old, as
/// the servers are. Nothing is fetched: what is behind and unpushed is as the
/// PC last saw the remotes.
pub struct Projects {
    reading: Mutex<Reading>,
}

struct Reading {
    settings: projects::config::Config,
    problem: Option<String>,
    config: Watched,
    last: Option<(Instant, Vec<Repository>)>,
}

impl Projects {
    /// Where the projects are comes from rProjects' config, read again when it changes.
    pub fn new(config: PathBuf) -> Self {
        let (settings, problem) = projects_config(&config);
        Self { reading: Mutex::new(Reading { settings, problem, config: Watched::new(config), last: None }) }
    }

    /// The projects with the sessions `state_file` has, which is read each time.
    pub fn work(&self, state_file: &Path) -> Work {
        let (repositories, unread) = self.read();
        let (agents, missing) = match agents::read(state_file) {
            Ok(agents) => (agents, None),
            Err(problem) => (agents::Agents::default(), Some(problem)),
        };
        let limits = usage::meters(&agents.usage, &chrono::Local::now()).into_iter().map(Limit::from).collect();
        let (projects, elsewhere) = place(repositories, agents.rows);
        Work { now: unix_milliseconds(), limits, projects, elsewhere, problem: missing.or(agents.problem).or(unread) }
    }

    /// What git says of each project, and what is wrong with rProjects' config.
    fn read(&self) -> (Vec<Repository>, Option<String>) {
        let mut reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((settings, problem)) = reading.config.read_again(projects_config) {
            (reading.settings, reading.problem, reading.last) = (settings, problem, None);
        }
        if let Some((_, list)) = reading.last.as_ref().filter(|(at, _)| at.elapsed() < KEEP_PROJECTS) {
            return (list.clone(), reading.problem.clone());
        }
        let projects::config::Config { projects: places, git, .. } = &reading.settings;
        let found = projects::find(&places.root_folders(), places.depth);
        let timeout = Duration::from_secs(git.read_timeout_seconds.max(1));
        let read = projects::read_all(found, git.thread_count(), timeout);
        let list = by_work(read.into_iter().map(Repository::from).collect());
        reading.last = Some((Instant::now(), list.clone()));
        (list, reading.problem.clone())
    }
}

/// Each session under its project, as rProjects places them, and those in
/// none. The project with the most urgent session comes first; the ones with
/// no session keep their order after them.
fn place(repositories: Vec<Repository>, sessions: Vec<agents::Session>) -> (Vec<Place>, Vec<Session>) {
    let folders: Vec<PathBuf> = repositories.iter().map(|repository| repository.folder.clone()).collect();
    let folders: Vec<&Path> = folders.iter().map(PathBuf::as_path).collect();
    let mut first = vec![usize::MAX; folders.len()];
    let mut places: Vec<Place> =
        repositories.into_iter().map(|repository| Place { repository, sessions: Vec::new() }).collect();
    let mut elsewhere = Vec::new();
    for (at, session) in sessions.into_iter().enumerate() {
        match agents::owner(&folders, &session.folder) {
            Some(index) => {
                first[index] = first[index].min(at);
                places[index].sessions.push(session.into());
            }
            None => elsewhere.push(session.into()),
        }
    }
    let mut placed: Vec<(usize, Place)> = first.into_iter().zip(places).collect();
    placed.sort_by_key(|(first, _)| *first);
    (placed.into_iter().map(|(_, place)| place).collect(), elsewhere)
}

fn projects_config(config: &Path) -> (projects::config::Config, Option<String>) {
    let (config, problem) = projects::config::load(config);
    (config, problem.map(|problem| format!("rProjects' {problem}")))
}

/// What cannot be read first, then what has work not on a remote, then the
/// rest, each the most recently committed first.
fn by_work(mut projects: Vec<Repository>) -> Vec<Repository> {
    projects.sort_by_key(|project| {
        let rank = match project {
            Repository { problem: Some(_), .. } => 0,
            Repository { changed: 0, unpushed: 0, .. } => 2,
            _ => 1,
        };
        (rank, std::cmp::Reverse(project.at))
    });
    projects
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

    /// What the page gets with no projects and this in rAgents' state file.
    fn work_of(state: &str) -> Value {
        let folder = tempfile::tempdir().unwrap();
        let (config, file) = (folder.path().join("config.toml"), folder.path().join("state.json"));
        fs::write(&config, format!("[projects]\nroots = [{:?}]\n", folder.path().join("projects"))).unwrap();
        if !state.is_empty() {
            fs::write(&file, state).unwrap();
        }
        seen(&Projects::new(config).work(&file))
    }

    #[test]
    fn a_session_in_no_project_is_told_with_what_it_was_asked_and_the_limits() {
        let resets = unix_milliseconds() / 1000 + 3600;
        let work = work_of(
            &json!({
                "rows": [
                    {"key": "a", "name": "fix-bar", "folder": "/p/dotfiles", "state": "waiting", "at": 5, "prompt": "Fix the bar"},
                    {"key": "b", "name": "b", "folder": "/p/app", "state": "done", "at": 4, "prompt": " "},
                ],
                "usage": {"five_hour": {"used_percentage": 72.0, "resets_at": resets}},
            })
            .to_string(),
        );
        assert_eq!(
            work["elsewhere"],
            json!([
                {"name": "fix-bar", "state": "waiting", "at": 5, "prompt": "Fix the bar"},
                {"name": "b", "state": "done", "at": 4, "prompt": null},
            ])
        );
        assert_eq!((&work["limits"][0]["percent"], &work["limits"][0]["level"]), (&json!(72), &json!("high")));
        assert_eq!(work["problem"], Value::Null);
    }

    #[test]
    fn a_state_file_that_cannot_be_read_says_so_instead_of_nothing_running() {
        assert!(work_of("{")["problem"].as_str().unwrap().contains("state file"));
        assert_eq!(work_of("")["problem"], Value::Null);
    }

    #[test]
    fn the_project_with_the_most_urgent_session_comes_first() {
        let at = |name: &str| Repository { folder: format!("/p/{name}").into(), ..repository(name, 0, 0, 1) };
        let session = |name: &str, folder: &str, state: &str| {
            serde_json::from_value(json!({"key": name, "name": name, "folder": folder, "state": state})).unwrap()
        };
        let (places, elsewhere) = place(
            vec![at("quiet"), at("busy"), at("asks"), at("still")],
            vec![
                session("asks-1", "/p/asks/src", "waiting"),
                session("loose", "/tmp", "working"),
                session("busy-1", "/p/busy", "working"),
                session("asks-2", "/p/asks", "idle"),
            ],
        );
        let names: Vec<(&str, usize)> =
            places.iter().map(|place| (place.repository.name.as_str(), place.sessions.len())).collect();
        assert_eq!(names, [("asks", 2), ("busy", 1), ("quiet", 0), ("still", 0)]);
        assert_eq!((elsewhere.len(), elsewhere[0].name.as_str()), (1, "loose"));
    }

    fn repository(name: &str, changed: usize, unpushed: usize, at: u64) -> Repository {
        Repository { name: name.into(), changed, unpushed, at: Some(at), ..Repository::default() }
    }

    #[test]
    fn projects_with_work_come_first() {
        let broken = Repository { name: "broken".into(), problem: Some("no".into()), ..Repository::default() };
        let sorted = by_work(vec![
            repository("clean", 0, 0, 90),
            repository("cleaner", 0, 0, 95),
            repository("old work", 3, 0, 10),
            repository("new work", 0, 1, 20),
            broken,
        ]);
        let names: Vec<&str> = sorted.iter().map(|project| project.name.as_str()).collect();
        assert_eq!(names, ["broken", "new work", "old work", "cleaner", "clean"]);
    }

    #[test]
    fn the_projects_are_the_ones_rprojects_lists() {
        use projects::git::testing;
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("projects");
        let (_remote, clone) = testing::cloned(&root, "app");
        testing::commit(&clone, "new.txt", "Add a thing");
        fs::write(clone.join("loose.txt"), "x").unwrap();
        testing::init(&folder.path().join("unlisted"));
        let config = folder.path().join("config.toml");
        fs::write(&config, format!("[projects]\nroots = [{:?}]\n", root)).unwrap();
        let list = seen(&Projects::new(config).work(&folder.path().join("none")));
        let app = list["projects"].as_array().unwrap().iter().find(|project| project["name"] == "app").unwrap();
        assert_eq!((&app["changed"], &app["unpushed"], &app["subject"]), (&json!(1), &json!(1), &json!("Add a thing")));
        assert!(app["at"].as_u64().unwrap() > 1_600_000_000_000 && app["branch"] != "");
        assert!(!list.to_string().contains("unlisted"));
        assert_eq!(list["problem"], Value::Null);
    }

    #[test]
    fn a_repository_git_cannot_read_says_why() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("projects/broken/.git")).unwrap();
        let config = folder.path().join("config.toml");
        fs::write(&config, format!("[projects]\nroots = [{:?}]\n", folder.path().join("projects"))).unwrap();
        let list = seen(&Projects::new(config.clone()).work(&folder.path().join("none")));
        assert_eq!(list["projects"][0]["name"], "broken");
        assert!(!list["projects"][0]["problem"].as_str().unwrap().is_empty());
        fs::write(&config, "[projects]\nroots = 3\n").unwrap();
        assert!(
            seen(&Projects::new(config).work(&folder.path().join("none")))["problem"]
                .as_str()
                .unwrap()
                .starts_with("rProjects' ")
        );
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
