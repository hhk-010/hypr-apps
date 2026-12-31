//! What the screen shows, asked on a thread for each source, so a slow server
//! or a hung disk holds back only its own section. Each answers with `News`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, SyncSender, sync_channel};
use std::thread;
use std::time::Duration;

use bitwarden::secrets::{Secrets, Token};
use disks::Disk;
use projects::Project;
use projects::git::GitState;
use ratatui::crossterm::event::Event;
use servers::{Detail, Places, Servers};

use crate::config::Config;
use crate::tasks::{self, Source, Tasks};

pub enum News {
    Tasks(Result<Tasks, String>),
    Projects(Vec<(Project, Result<GitState, String>)>),
    Servers(Box<Servers>),
    Disks(Vec<Disk>),
    /// What came of opening something.
    Opened(Result<String, String>),
    Terminal(Event),
    /// The terminal is gone, or a signal asked for the end.
    End,
}

pub struct Setup {
    pub config: Config,
    pub projects: projects::config::Config,
    pub servers: servers::config::Config,
    pub home: PathBuf,
    pub tasks_file: PathBuf,
}

/// One line to each source's thread.
pub struct Sources(Vec<SyncSender<()>>);

impl Sources {
    pub fn start(setup: Setup, news: &Sender<News>) -> Sources {
        let Setup { config, projects, servers, home, tasks_file } = setup;
        let mut source = Source {
            api: todoist::API.to_owned(),
            secrets: Secrets::default(),
            token_name: config.tasks.token,
            query: config.tasks.query,
            token: Token::default(),
        };
        let mut names: HashMap<String, String> = tasks::saved(&tasks_file).unwrap_or_default().projects;
        let ask_tasks = move || {
            let loaded = source.load(&names);
            if let Ok(tasks) = &loaded {
                names.clone_from(&tasks.projects);
                // A copy that cannot be written only costs the next start its head start.
                let _ = tasks::save(&tasks_file, tasks);
            }
            News::Tasks(loaded)
        };
        let ask_projects = move || {
            let found = projects::find(&projects.projects.root_folders(), projects.projects.depth);
            let timeout = Duration::from_secs(projects.git.read_timeout_seconds.max(1));
            News::Projects(projects::read_all(found, projects.git.thread_count(), timeout))
        };
        let places = Places::of(&servers, &home);
        let ask_servers = move || News::Servers(Box::new(servers::ask(&places, Detail::Line)));
        let folders: Vec<PathBuf> = config.disks.paths.iter().map(|path| settings::expand(path)).collect();
        let ask_disks = move || News::Disks(disks::read(&folders));
        Sources(vec![
            spawn(ask_tasks, news.clone()),
            spawn(ask_projects, news.clone()),
            spawn(ask_servers, news.clone()),
            spawn(ask_disks, news.clone()),
        ])
    }

    /// Asks everything again. A source still busy with the last time is asked
    /// once more when it is done.
    pub fn refresh(&self) {
        for source in &self.0 {
            let _ = source.try_send(());
        }
    }
}

fn spawn(mut ask: impl FnMut() -> News + Send + 'static, news: Sender<News>) -> SyncSender<()> {
    let (send, asked) = sync_channel(1);
    thread::spawn(move || {
        while asked.recv().is_ok() {
            if news.send(ask()).is_err() {
                return;
            }
        }
    });
    send
}
