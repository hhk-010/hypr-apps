//! The threads that do the waiting, so the window never does. A pool of
//! threads reads repositories, each on its own, so a slow one (a large
//! working tree, a network disk) only holds its own row; fetches go through
//! the same pool but never take its last thread, so the counts keep coming
//! while every remote is fetched. One more thread runs Enter's and `a`'s
//! commands in order, and one watches rAgents' state file.
//!
//! The window sends `Request`s and takes `Reply`s whenever a thread wakes it,
//! as rTasks' worker does.

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

use crate::agents::{self, Agents};
use crate::config::{Config, Open};
use crate::git::{self, GitState};
use crate::open::{self, Act};
use crate::projects::{self, Project};

/// How often rAgents' state file is looked at; it is only read when it changed.
const AGENTS_EVERY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone)]
pub struct Setup {
    pub roots: Vec<PathBuf>,
    pub depth: usize,
    pub threads: usize,
    pub read_timeout: Duration,
    pub fetch_timeout: Duration,
    pub open: Open,
    pub agents_file: PathBuf,
}

impl Setup {
    pub fn of(config: &Config) -> Self {
        Self {
            roots: config.projects.root_folders(),
            depth: config.projects.depth,
            threads: config.git.thread_count(),
            read_timeout: Duration::from_secs(config.git.read_timeout_seconds.max(1)),
            fetch_timeout: Duration::from_secs(config.git.fetch_timeout_seconds.max(1)),
            open: config.open.clone(),
            agents_file: config.agents.file(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Looks for the projects again.
    Find,
    /// Reads one repository; the reply carries `generation` back, so the
    /// window keeps only the newest read of each.
    Read {
        folder: PathBuf,
        generation: u64,
    },
    Fetch {
        folder: PathBuf,
    },
    Act(Act),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Found(Vec<Project>),
    Read { folder: PathBuf, generation: u64, result: Result<GitState, String> },
    Fetched { folder: PathBuf, result: Result<(), String> },
    Acted(Result<String, String>),
    Agents(Result<Agents, String>),
}

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Queue {
    /// Finds and reads, which are quick and come first.
    quick: VecDeque<Request>,
    fetches: VecDeque<PathBuf>,
    fetching: usize,
    closed: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
    /// The config's part each job is done by, replaced when the config is
    /// read again; the number of threads stays as it was at the start.
    setup: Mutex<Arc<Setup>>,
}

impl Shared {
    fn setup(&self) -> Arc<Setup> {
        self.setup.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }
}

/// The pool's sending end. Dropping it stops every thread once it is done
/// with what it is doing.
pub struct Pool {
    shared: Arc<Shared>,
    actions: Sender<Act>,
}

impl Pool {
    pub fn spawn(setup: Setup, wake: impl Fn() + Send + Sync + 'static) -> (Self, Receiver<Reply>) {
        let wake: Wake = Arc::new(wake);
        let (replies, received) = mpsc::channel();
        let threads = setup.threads;
        let setup = Mutex::new(Arc::new(setup));
        let shared = Arc::new(Shared { queue: Mutex::new(Queue::default()), ready: Condvar::new(), setup });
        // Fetches may take every thread but one, which is kept for reads.
        let most_fetching = threads.saturating_sub(1).max(1);
        for _ in 0..threads {
            let (shared, replies, wake) = (shared.clone(), replies.clone(), wake.clone());
            thread::spawn(move || work(&shared, most_fetching, &replies, &*wake));
        }
        let (actions, acts) = mpsc::channel::<Act>();
        {
            let (shared, replies, wake) = (shared.clone(), replies.clone(), wake.clone());
            thread::spawn(move || {
                for act in acts {
                    let hyprland = hyprland::Hyprland::connect().ok();
                    let acted = open::run(&act, &shared.setup().open, hyprland.as_ref());
                    if replies.send(Reply::Acted(acted)).is_err() {
                        break;
                    }
                    wake();
                }
            });
        }
        {
            let shared = shared.clone();
            thread::spawn(move || watch_agents(&shared, &replies, &*wake));
        }
        (Self { shared, actions }, received)
    }

    /// Does every job from now on by `setup`, a config read again; the
    /// threads already started stay, however many it asks for.
    pub fn configure(&self, setup: Setup) {
        *self.shared.setup.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::new(setup);
    }

    pub fn send(&self, request: Request) {
        if let Request::Act(act) = request {
            // The thread only stops when the pool does.
            let _ = self.actions.send(act);
            return;
        }
        let mut queue = self.shared.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match request {
            Request::Fetch { folder } => {
                if !queue.fetches.contains(&folder) {
                    queue.fetches.push_back(folder);
                }
            }
            request => queue.quick.push_back(request),
        }
        self.shared.ready.notify_one();
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        let mut queue = self.shared.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        queue.closed = true;
        self.shared.ready.notify_all();
    }
}

enum Job {
    Quick(Request),
    Fetch(PathBuf),
}

fn work(shared: &Shared, most_fetching: usize, replies: &Sender<Reply>, wake: &(dyn Fn() + Send + Sync)) {
    loop {
        let job = {
            let mut queue = shared.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            loop {
                if queue.closed {
                    return;
                }
                if let Some(request) = queue.quick.pop_front() {
                    break Job::Quick(request);
                }
                if queue.fetching < most_fetching
                    && let Some(folder) = queue.fetches.pop_front()
                {
                    queue.fetching += 1;
                    break Job::Fetch(folder);
                }
                queue = shared.ready.wait(queue).unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };
        let setup = shared.setup();
        let reply = match job {
            Job::Quick(Request::Find) => Reply::Found(projects::find(&setup.roots, setup.depth)),
            Job::Quick(Request::Read { folder, generation }) => {
                let result = git::read(&folder, setup.read_timeout);
                Reply::Read { folder, generation, result }
            }
            Job::Quick(Request::Fetch { .. } | Request::Act(_)) => continue,
            Job::Fetch(folder) => {
                let result = git::fetch(&folder, setup.fetch_timeout);
                let mut queue = shared.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                queue.fetching -= 1;
                shared.ready.notify_one();
                drop(queue);
                Reply::Fetched { folder, result }
            }
        };
        if replies.send(reply).is_err() {
            return;
        }
        wake();
    }
}

/// Sends rAgents' sessions whenever its state file changes, and once at the
/// start, until the window stops listening.
fn watch_agents(shared: &Shared, replies: &Sender<Reply>, wake: &(dyn Fn() + Send + Sync)) {
    let mut last: Option<(PathBuf, Option<(SystemTime, u64)>)> = None;
    loop {
        // Asked each time, as a config read again may name another file.
        let file = shared.setup().agents_file.clone();
        let meta = fs::metadata(&file).ok();
        let seen = (file, meta.map(|meta| (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len())));
        if last.as_ref() != Some(&seen) {
            if replies.send(Reply::Agents(agents::read(&seen.0))).is_err() {
                return;
            }
            last = Some(seen);
            wake();
        }
        thread::sleep(AGENTS_EVERY);
    }
}

/// Reads every project on `threads` threads at once and gives the results in
/// the projects' order, for `--status`.
pub fn read_all(projects: Vec<Project>, threads: usize, timeout: Duration) -> Vec<(Project, Result<GitState, String>)> {
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<Result<GitState, String>>>> = projects.iter().map(|_| Mutex::new(None)).collect();
    thread::scope(|scope| {
        for _ in 0..threads.clamp(1, projects.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(project) = projects.get(at) else { return };
                    let result = git::read(&project.folder, timeout);
                    *results[at].lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(result);
                }
            });
        }
    });
    let results = results.into_iter().map(|result| {
        result.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner()).unwrap_or(Err("not read".to_owned()))
    });
    projects.into_iter().zip(results).collect()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::git::testing::*;
    use crate::status;

    const LONG: Duration = Duration::from_secs(30);

    fn setup(root: &std::path::Path, threads: usize) -> Setup {
        Setup {
            roots: vec![root.to_path_buf()],
            depth: 2,
            threads,
            read_timeout: LONG,
            fetch_timeout: LONG,
            open: Open { command: "true".into(), workspace: 0, terminal_class: String::new() },
            agents_file: root.join("no-state.json"),
        }
    }

    fn next(replies: &Receiver<Reply>) -> Reply {
        replies.recv_timeout(LONG).expect("the pool answered")
    }

    #[test]
    fn the_pool_finds_reads_fetches_and_runs_and_says_when_ragents_has_no_sessions() {
        let root = tempfile::tempdir().unwrap();
        let projects = root.path().join("projects");
        let (_, clone) = cloned(&projects, "app");
        let (pool, replies) = Pool::spawn(setup(&projects, 2), || {});
        assert_eq!(next(&replies), Reply::Agents(Ok(Agents::default())));
        pool.send(Request::Find);
        let Reply::Found(found) = next(&replies) else { panic!("not found") };
        assert_eq!(found.iter().map(|project| project.name.as_str()).collect::<Vec<_>>(), ["app"]);
        pool.send(Request::Read { folder: clone.clone(), generation: 7 });
        let Reply::Read { generation, result, .. } = next(&replies) else { panic!("not read") };
        assert_eq!((generation, result.map(|state| state.branch)), (7, Ok("main".to_owned())));
        pool.send(Request::Fetch { folder: clone.clone() });
        assert_eq!(next(&replies), Reply::Fetched { folder: clone, result: Ok(()) });
        pool.send(Request::Act(Act::Open { session: "app".into(), folder: "/p/app".into() }));
        assert_eq!(next(&replies), Reply::Acted(Ok("Opened app in tmux".into())));
    }

    #[test]
    fn a_slow_fetch_never_holds_a_read_back() {
        let root = tempfile::tempdir().unwrap();
        let projects = root.path().join("projects");
        let slow = init(&projects.join("slow"));
        // A remote whose fetch hangs: git runs the "upload pack" as a command.
        run(&slow, &["remote", "add", "origin", "ext::sh -c sleep% 3"]);
        run(&slow, &["config", "protocol.ext.allow", "always"]);
        let quick = init(&projects.join("quick"));
        let (pool, replies) = Pool::spawn(setup(&projects, 2), || {});
        next(&replies);
        pool.send(Request::Fetch { folder: slow });
        thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        pool.send(Request::Read { folder: quick, generation: 1 });
        assert!(matches!(next(&replies), Reply::Read { .. }), "the read came first");
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_change_to_ragents_state_file_is_sent_again() {
        let root = tempfile::tempdir().unwrap();
        let setup = setup(root.path(), 2);
        let (_pool, replies) = Pool::spawn(setup.clone(), || {});
        assert_eq!(next(&replies), Reply::Agents(Ok(Agents::default())));
        let row =
            r#"{"rows": [{"key": "k", "name": "app-1", "project": "app", "folder": "/p/app", "state": "waiting"}]}"#;
        fs::write(&setup.agents_file, row).unwrap();
        let Reply::Agents(Ok(agents)) = next(&replies) else { panic!("no sessions") };
        assert_eq!(agents.rows[0].name, "app-1");
    }

    #[test]
    fn a_config_read_again_finds_under_its_roots_and_watches_its_state_file() {
        let root = tempfile::tempdir().unwrap();
        let (first, second) = (root.path().join("first"), root.path().join("second"));
        cloned(&first, "old");
        cloned(&second, "new");
        let (pool, replies) = Pool::spawn(setup(&first, 2), || {});
        assert_eq!(next(&replies), Reply::Agents(Ok(Agents::default())));
        let moved = setup(&second, 2);
        let row =
            r#"{"rows": [{"key": "k", "name": "new-1", "project": "new", "folder": "/p/new", "state": "waiting"}]}"#;
        fs::write(&moved.agents_file, row).unwrap();
        pool.configure(moved);
        pool.send(Request::Find);
        let mut found = None;
        let mut agents = None;
        while found.is_none() || agents.is_none() {
            match next(&replies) {
                Reply::Found(projects) => found = Some(projects),
                Reply::Agents(Ok(read)) => agents = Some(read),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(found.unwrap().iter().map(|project| project.name.as_str()).collect::<Vec<_>>(), ["new"]);
        assert_eq!(agents.unwrap().rows[0].name, "new-1");
    }

    /// The dotfiles' own repos.py, where it is checked out beside this
    /// repository, prints what `--status` prints for the same repositories.
    #[test]
    fn status_prints_what_repos_py_prints() {
        let beside = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../linux-dotfiles");
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("linux-dotfiles");
        let Some(script) = [beside, home]
            .into_iter()
            .map(|dotfiles| dotfiles.join("home/.local/share/noctalia/plugins/bar-extras/repos.py"))
            .find(|script| script.exists())
        else {
            return;
        };
        let has_python = std::process::Command::new("python3").arg("--version").output().is_ok();
        if !has_python {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let projects = root.path().join("projects");
        let (_, pushed) = cloned(&projects, "pushed");
        commit(&pushed, "more.txt", "Not pushed");
        fs::write(pushed.join("README"), "changed").unwrap();
        let local = init(&projects.join("local.site"));
        commit(&local, "a", "Only here");
        let (_, clean) = cloned(&projects, "clean");
        run(&clean, &["checkout", "--quiet", "--detach"]);
        let found = projects::find(std::slice::from_ref(&projects), 1);
        let ours = status::json(&read_all(found, 4, LONG));
        let theirs = std::process::Command::new("python3")
            .arg(&script)
            .env("REPO_FOLDERS", format!("{}/*", projects.display()))
            .output()
            .unwrap();
        assert_eq!(format!("{ours}\n"), String::from_utf8_lossy(&theirs.stdout));
    }
}
