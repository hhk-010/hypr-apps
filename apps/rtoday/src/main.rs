//! rToday: the day on one screen, in the terminal. Due tasks, Claude Code's
//! sessions, projects, servers and disks, each a key away from the app it
//! belongs to. It only reads: `sources` asks, `day` makes the rows, `app`
//! moves through them and `draw` puts them on the screen.

mod app;
mod config;
mod day;
mod disks;
mod draw;
mod open;
mod paths;
mod sources;
mod tasks;

use std::io::{self, IsTerminal};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use chrono::Local;
use hyprland::Hyprland;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, DisableFocusChange, EnableFocusChange, Event};
use ratatui::crossterm::execute;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use app::{App, Note, Wish};
use config::Config;
use sources::{News, Setup, Sources};

const USAGE: &str = "rToday: the day on one screen.

  rToday     due tasks, Claude Code's sessions, projects, servers and disks

  j k h l    move          1 to 5   to a section
  /          search        Enter    open it in the app it belongs to
  r          ask again     ?        every key
  q          close

~/.config/rToday/config.toml says which tasks and disks, and how often.
";

/// How often rAgents' file is read and the clock drawn, with the focus and without.
const LOOK: Duration = Duration::from_secs(2);
const GLANCE: Duration = Duration::from_secs(30);
/// Coming back sooner than this does not ask everything again.
const FRESH: Duration = Duration::from_secs(5);
/// How many times less often everything is asked without the focus.
const SLOWER: u32 = 5;

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--help" | "-h") => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some(other) => {
            eprint!("rToday: unknown option {other}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("rToday: it needs a terminal to draw in");
        return ExitCode::FAILURE;
    }
    // HTTPS through rustls needs its cryptography chosen once, before any
    // call: ring, as rTasks chooses it.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    // Its panic hook puts the terminal back too.
    let terminal = match ratatui::try_init() {
        Ok(terminal) => terminal,
        Err(problem) => {
            eprintln!("rToday: {problem}");
            return ExitCode::FAILURE;
        }
    };
    let _ = execute!(io::stdout(), EnableFocusChange);
    let ended = Show::start().run(terminal);
    let _ = execute!(io::stdout(), DisableFocusChange);
    ratatui::restore();
    match ended {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("rToday: {problem}");
            ExitCode::FAILURE
        }
    }
}

struct Show {
    app: App,
    config: Config,
    tmux: projects::config::Open,
    agents_file: std::path::PathBuf,
    sources: Sources,
    news: Receiver<News>,
    tell: Sender<News>,
    focused: bool,
    asked: Instant,
}

impl Show {
    fn start() -> Show {
        let (config, problem) = config::load(&paths::config_file());
        // Theirs say what is wrong with them in their own windows.
        let (projects, _) = projects::config::load(&paths::projects_config_file());
        let (servers, _) = servers::config::load(&paths::servers_config_file());
        let mut app = App::default();
        app.note = problem.map(Note::Wrong);
        app.day.tasks = tasks::saved(&paths::tasks_file());
        let (tell, news) = channel();
        listen(&tell);
        let (tmux, agents_file) = (projects.open.clone(), projects.agents.file());
        let setup = Setup {
            config: config.clone(),
            projects,
            servers,
            home: settings::home_folder(),
            tasks_file: paths::tasks_file(),
        };
        let sources = Sources::start(setup, &tell);
        sources.refresh();
        Show { app, config, tmux, agents_file, sources, news, tell, focused: true, asked: Instant::now() }
    }

    fn run(mut self, mut terminal: DefaultTerminal) -> io::Result<()> {
        loop {
            self.look();
            let now = Local::now();
            let meters = agents::usage::meters(&self.app.day.agents.usage, &now);
            terminal.draw(|frame| draw::draw(frame, &mut self.app, now.naive_local(), &meters))?;
            let first = match self.news.recv_timeout(if self.focused { LOOK } else { GLANCE }) {
                Ok(news) => Some(news),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            };
            // All that came in meanwhile is one new picture.
            let waiting: Vec<News> = first.into_iter().chain(self.news.try_iter()).collect();
            for news in waiting {
                if !self.take(news) {
                    return Ok(());
                }
            }
            let every = self.config.refresh.every() * if self.focused { 1 } else { SLOWER };
            if self.asked.elapsed() >= every {
                self.refresh();
            }
        }
    }

    /// What can be read at once, and the rows made of everything.
    fn look(&mut self) {
        match agents::read(&self.agents_file) {
            Ok(agents) => (self.app.day.agents, self.app.day.agents_problem) = (agents, None),
            // What was read before still stands.
            Err(problem) => self.app.day.agents_problem = Some(problem),
        }
        let now = Local::now();
        self.app.update(now.naive_local(), now.timestamp().try_into().unwrap_or(0));
    }

    fn refresh(&mut self) {
        self.asked = Instant::now();
        self.sources.refresh();
    }

    /// Takes one piece of news in; false when it is the end.
    fn take(&mut self, news: News) -> bool {
        let day = &mut self.app.day;
        match news {
            News::Tasks(Ok(tasks)) => (day.tasks, day.tasks_problem) = (Some(tasks), None),
            // The tasks from before stay, under what went wrong.
            News::Tasks(Err(problem)) => {
                day.tasks.get_or_insert_default();
                day.tasks_problem = Some(problem);
            }
            News::Projects(read) => day.projects = Some(read),
            News::Servers(servers) => day.servers = Some(*servers),
            News::Disks(disks) => day.disks = Some(disks),
            News::Opened(Ok(said)) => self.app.note = Some(Note::Told(said)),
            News::Opened(Err(problem)) => self.app.note = Some(Note::Wrong(problem)),
            News::Terminal(Event::FocusGained) => {
                self.focused = true;
                if self.asked.elapsed() >= FRESH {
                    self.refresh();
                }
            }
            News::Terminal(Event::FocusLost) => self.focused = false,
            News::Terminal(Event::Key(key)) if key.is_press() => {
                // The rows may have changed since the last picture.
                self.look();
                match self.app.press(key) {
                    Some(Wish::Quit) => return false,
                    Some(Wish::Refresh) => {
                        self.refresh();
                        self.app.note = Some(Note::Told("Asking everything again…".to_owned()));
                    }
                    Some(Wish::Open(target)) => self.open(target),
                    None => {}
                }
            }
            News::Terminal(_) => {}
            News::End => return false,
        }
        true
    }

    /// On a thread, as tmux may take a while to start.
    fn open(&mut self, target: open::Target) {
        let (config, tmux, tell) = (self.config.open.clone(), self.tmux.clone(), self.tell.clone());
        self.app.note = Some(Note::Told("Opening…".to_owned()));
        thread::spawn(move || {
            let opened = open::open(target, &config, &tmux, Hyprland::connect().ok().as_ref());
            let _ = tell.send(News::Opened(opened));
        });
    }
}

/// The keys and the signals, each from a thread that waits for them.
fn listen(tell: &Sender<News>) {
    let keys = tell.clone();
    thread::spawn(move || {
        while let Ok(event) = event::read() {
            if keys.send(News::Terminal(event)).is_err() {
                return;
            }
        }
        let _ = keys.send(News::End);
    });
    let Ok(mut signals) = Signals::new([SIGHUP, SIGINT, SIGTERM]) else { return };
    let end = tell.clone();
    thread::spawn(move || {
        if signals.forever().next().is_some() {
            let _ = end.send(News::End);
        }
    });
}
