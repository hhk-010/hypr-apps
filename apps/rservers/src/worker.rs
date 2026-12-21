//! The threads behind the window, so it never waits on a server or a command.
//! The asker asks every server on the bar's schedule, at once when the window
//! asks (it opened, came back into view, or `r`), and a few times quickly
//! after a command, while what it started comes up. The runner runs one
//! command at a time and passes on each line it prints, so the status line
//! shows what media-stack is doing as it does it. Each reply wakes the window.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use crate::ask;
use crate::config::Config;
use crate::jobs::{Job, plain};
use crate::open::{self, Page};
use crate::servers::{self, Detail, Places, Servers};

/// Between the quick rounds after a command or an opening.
const QUICK: Duration = Duration::from_secs(4);
const QUICK_ROUNDS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// One round now.
    Now,
    /// A round now, then a few quick ones: something is starting.
    Soon,
}

#[derive(Debug)]
pub enum Reply {
    Asking,
    Answered(Box<Servers>),
    /// A line the running command printed.
    Said(String),
    Finished {
        label: String,
        success: bool,
        /// The last line it printed, if any.
        last: Option<String>,
    },
    Opened(Result<(), String>),
}

type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Worker {
    asks: Sender<Ask>,
    jobs: Sender<Job>,
    commands: Commands,
    outbox: Sender<Reply>,
    wake: Wake,
    pub replies: Receiver<Reply>,
}

impl Worker {
    /// Starts both threads; `wake` is called after each reply. They end when
    /// the window drops the worker.
    pub fn spawn(places: Places, every: Duration, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let wake: Wake = Arc::new(wake);
        let (outbox, replies) = channel();
        let (asks, asked) = channel();
        let (jobs, given) = channel();
        let commands = Commands::default();
        let send = sender(outbox.clone(), wake.clone());
        thread::spawn(move || asker(&places, every, &asked, &send));
        let send = sender(outbox.clone(), wake.clone());
        let after = asks.clone();
        let done = commands.clone();
        thread::spawn(move || runner(&given, &send, &after, &done));
        Self { asks, jobs, commands, outbox, wake, replies }
    }

    /// The commands given and not yet finished, which outlive the window.
    pub fn commands(&self) -> Commands {
        self.commands.clone()
    }

    pub fn ask(&self, ask: Ask) {
        // The threads only stop when the window does.
        let _ = self.asks.send(ask);
    }

    pub fn run(&self, job: Job) {
        self.commands.given();
        if self.jobs.send(job).is_err() {
            self.commands.finished();
        }
    }

    /// Opens a page on a thread of its own, so it never waits behind a check.
    pub fn open(&self, page: Page, config: Config) {
        let send = sender(self.outbox.clone(), self.wake.clone());
        thread::spawn(move || {
            let opened = hyprland::Hyprland::connect()
                .map_err(|problem| problem.to_string())
                .and_then(|hyprland| open::open(&hyprland, &page, &config, std::process::id()));
            send(Reply::Opened(opened));
        });
    }
}

/// Sends a reply and wakes the window; false once the window is gone.
fn sender(outbox: Sender<Reply>, wake: Wake) -> impl Fn(Reply) -> bool {
    move |reply| {
        let sent = outbox.send(reply).is_ok();
        wake();
        sent
    }
}

fn asker(places: &Places, every: Duration, asked: &Receiver<Ask>, send: &impl Fn(Reply) -> bool) {
    let mut quick = 0;
    loop {
        if !send(Reply::Asking) || !send(Reply::Answered(Box::new(servers::ask(places, Detail::Full)))) {
            return;
        }
        let wait = if quick > 0 {
            quick -= 1;
            QUICK
        } else {
            every
        };
        match asked.recv_timeout(wait) {
            Ok(ask) => {
                // Several asks waiting are one round.
                if std::iter::once(ask).chain(asked.try_iter()).any(|ask| ask == Ask::Soon) {
                    quick = QUICK_ROUNDS;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// How many commands were given and have not finished. The window can close
/// while one runs, and the process must not end under it then: media-stack
/// writes to a pipe only this process reads, so it would die at its next
/// line, half way through starting the stack, or in `check` with the tunnel
/// stopped. `main` waits on this once the window is gone.
#[derive(Clone, Default)]
pub struct Commands(Arc<(Mutex<usize>, Condvar)>);

impl Commands {
    fn given(&self) {
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
    }

    fn finished(&self) {
        let mut count = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        *count = count.saturating_sub(1);
        self.0.1.notify_all();
    }

    /// Returns once every command given has finished.
    pub fn wait(&self) {
        let count = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _idle = self.0.1.wait_while(count, |count| *count > 0).unwrap_or_else(PoisonError::into_inner);
    }
}

fn runner(given: &Receiver<Job>, send: &impl Fn(Reply) -> bool, asks: &Sender<Ask>, commands: &Commands) {
    for job in given {
        let finished = run(&job, send);
        commands.finished();
        if !send(finished) {
            return;
        }
        let _ = asks.send(Ask::Soon);
    }
}

/// Runs `job` with its output and errors in one stream, as a terminal shows
/// them, passing on each line as it comes.
fn run(job: &Job, send: &impl Fn(Reply) -> bool) -> Reply {
    let finished = |success, last| Reply::Finished { label: job.label.clone(), success, last };
    let (reader, writer) = match std::io::pipe() {
        Ok(pipe) => pipe,
        Err(problem) => return finished(false, Some(problem.to_string())),
    };
    let mut command = Command::new(&job.program);
    command.args(&job.arguments).stdin(Stdio::null());
    match writer.try_clone() {
        Ok(errors) => command.stdout(writer).stderr(errors),
        Err(problem) => return finished(false, Some(problem.to_string())),
    };
    let child = ask::spawn(&mut command);
    // The command holds the pipe's writing ends; the reading end sees its end
    // only once they are all gone.
    drop(command);
    let mut child = match child {
        Ok(child) => child,
        Err(problem) => return finished(false, Some(format!("{}: {problem}", job.program.display()))),
    };
    let mut last = None;
    for line in BufReader::new(reader).lines().map_while(Result::ok) {
        let line = plain(&line);
        if !line.is_empty() {
            send(Reply::Said(line.clone()));
            last = Some(line);
        }
    }
    let success = child.wait().is_ok_and(|status| status.success());
    finished(success, last)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Instant;

    use super::*;
    use crate::servers::Tools;
    use crate::testing::script;

    fn quiet_places(folder: &Path) -> Places {
        let closed = fake_server::FakeServer::closed_address();
        Places {
            tools: Tools {
                systemctl: script(folder, "systemctl", "exit 0"),
                tailscale: script(folder, "tailscale", "exit 1"),
                ss: script(folder, "ss", "exit 1"),
            },
            tailscale_unit: "tailscaled.service".into(),
            jellyfin_unit: "jellyfin.service".into(),
            jellyfin_port: 1,
            sunshine_unit: "sunshine.service".into(),
            sunshine_port: 1,
            stack_unit: "media-stack.service".into(),
            gluetun: closed.clone(),
            qbittorrent: closed.clone(),
            sonarr: closed.clone(),
            radarr: closed.clone(),
            prowlarr: closed,
            settings: folder.to_owned(),
        }
    }

    fn next_answer(worker: &Worker, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match worker.replies.recv_timeout(left) {
                Ok(Reply::Answered(_)) => return true,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
        false
    }

    #[test]
    fn the_first_round_comes_at_once_and_r_asks_again_before_the_schedule() {
        let folder = tempfile::tempdir().unwrap();
        let worker = Worker::spawn(quiet_places(folder.path()), Duration::from_secs(3600), || {});
        assert!(next_answer(&worker, Duration::from_secs(10)), "no first round");
        worker.ask(Ask::Now);
        assert!(next_answer(&worker, Duration::from_secs(10)), "no round on asking");
    }

    #[test]
    fn a_commands_lines_come_as_it_prints_them_and_a_round_follows() {
        let folder = tempfile::tempdir().unwrap();
        let worker = Worker::spawn(quiet_places(folder.path()), Duration::from_secs(3600), || {});
        assert!(next_answer(&worker, Duration::from_secs(10)));
        let program = script(
            folder.path(),
            "media-stack",
            r"printf '\033[1;34m==>\033[0m Starting\n'; echo 'no forwarded port yet' >&2; exit 1",
        );
        worker.run(Job { label: "media-stack start".into(), program, arguments: vec!["start".into()] });
        let mut said = Vec::new();
        let finished = loop {
            match worker.replies.recv_timeout(Duration::from_secs(10)).unwrap() {
                Reply::Said(line) => said.push(line),
                finished @ Reply::Finished { .. } => break finished,
                _ => {}
            }
        };
        assert_eq!(said, ["==> Starting", "no forwarded port yet"]);
        let Reply::Finished { label, success, last } = finished else { unreachable!() };
        assert_eq!(
            (label.as_str(), success, last.as_deref()),
            ("media-stack start", false, Some("no forwarded port yet"))
        );
        assert!(next_answer(&worker, Duration::from_secs(10)), "no round after the command");
    }

    #[test]
    fn a_command_given_is_waited_for_after_the_window_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let worker = Worker::spawn(quiet_places(folder.path()), Duration::from_secs(3600), || {});
        let program = script(folder.path(), "media-stack", "sleep 0.3; echo started");
        worker.run(Job { label: "media-stack start".into(), program, arguments: vec!["start".into()] });
        let commands = worker.commands();
        let started = Instant::now();
        drop(worker);
        commands.wait();
        assert!(started.elapsed() >= Duration::from_millis(250), "it did not wait for the command");
        Commands::default().wait();
    }

    #[test]
    fn a_missing_program_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let job = Job { label: "x".into(), program: folder.path().join("missing"), arguments: Vec::new() };
        let Reply::Finished { success, last, .. } = run(&job, &|_| true) else { panic!("not finished") };
        assert!(!success);
        assert!(last.unwrap().contains("missing"));
    }
}
