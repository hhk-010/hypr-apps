//! The threads behind the window, so it never waits on a server or a command.
//! The asker asks every server on the bar's schedule while the window is in
//! view, at once when the window asks (it opened, came back into view, or
//! `r`), and a few times quickly after a command, while what it started comes
//! up. The runner runs one command at a time and passes on each line it
//! prints, so the status line shows what media-stack is doing as it does it.
//! Each reply wakes the window.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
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
/// How long a command may run before it is stopped. media-stack's slowest
/// step is pulling images on a start, which takes minutes, not this; a command
/// still running after it is stuck (a wedged Docker daemon), and would
/// otherwise hold every key, and the process once the window is gone, for good.
const LIMIT: Duration = Duration::from_secs(15 * 60);
/// How long a stopped command gets to end before it is killed.
const GRACE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// One round now.
    Now,
    /// A round now, then a few quick ones: something is starting.
    Soon,
    /// The window is out of view: no rounds on the schedule, since nobody sees
    /// them and the bar asks for itself. Asks still get their round.
    Hidden,
    /// The window is in view again: the schedule goes on.
    Shown,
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
    /// A command was not run, as another copy's is still running.
    Refused(String),
    Opened(Result<(), String>),
}

type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Worker {
    asks: Sender<Ask>,
    /// The places and schedule of a config read again.
    configured: Sender<(Places, Duration)>,
    jobs: Sender<Job>,
    commands: Commands,
    current: Current,
    outbox: Sender<Reply>,
    wake: Wake,
    pub replies: Receiver<Reply>,
}

impl Worker {
    /// Starts both threads; `wake` is called after each reply. They end when
    /// the window drops the worker. `job_lock` is held while a command runs.
    pub fn spawn(places: Places, every: Duration, job_lock: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let wake: Wake = Arc::new(wake);
        let (outbox, replies) = channel();
        let (asks, asked) = channel();
        let (configured, configurations) = channel();
        let (jobs, given) = channel();
        let commands = Commands::default();
        let current = Current::default();
        let send = sender(outbox.clone(), wake.clone());
        thread::spawn(move || asker(places, every, &asked, &configurations, &send));
        let send = sender(outbox.clone(), wake.clone());
        let after = asks.clone();
        let done = commands.clone();
        let running = current.clone();
        thread::spawn(move || runner(&given, &send, &after, &done, &running, &job_lock));
        Self { asks, configured, jobs, commands, current, outbox, wake, replies }
    }

    /// The commands given and not yet finished, which outlive the window.
    pub fn commands(&self) -> Commands {
        self.commands.clone()
    }

    pub fn ask(&self, ask: Ask) {
        // The threads only stop when the window does.
        let _ = self.asks.send(ask);
    }

    /// Asks with these from now on, starting with a round now.
    pub fn configure(&self, places: Places, every: Duration) {
        let _ = self.configured.send((places, every));
        self.ask(Ask::Now);
    }

    pub fn run(&self, job: Job) {
        self.commands.given();
        if self.jobs.send(job).is_err() {
            self.commands.finished();
        }
    }

    /// Stops the command running, with what it started; a no-op when none is.
    pub fn cancel(&self) {
        self.current.stop("cancelled with Ctrl+c", "-TERM");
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

fn asker(
    mut places: Places,
    mut every: Duration,
    asked: &Receiver<Ask>,
    configurations: &Receiver<(Places, Duration)>,
    send: &impl Fn(Reply) -> bool,
) {
    let mut quick = 0;
    let mut hidden = false;
    let mut round = true;
    loop {
        // Sent before the ask that wakes this, so the round asks with them.
        for (new_places, new_every) in configurations.try_iter() {
            (places, every) = (new_places, new_every);
        }
        if round && (!send(Reply::Asking) || !send(Reply::Answered(Box::new(servers::ask(&places, Detail::Full))))) {
            return;
        }
        let first = match (quick > 0, hidden) {
            (true, _) => asked.recv_timeout(QUICK),
            (false, false) => asked.recv_timeout(every),
            (false, true) => asked.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match first {
            Ok(ask) => {
                // Several asks waiting are one round.
                round = false;
                for ask in std::iter::once(ask).chain(asked.try_iter()) {
                    match ask {
                        Ask::Now => round = true,
                        Ask::Soon => {
                            round = true;
                            quick = QUICK_ROUNDS;
                        }
                        Ask::Hidden => hidden = true,
                        Ask::Shown => hidden = false,
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                quick = u32::saturating_sub(quick, 1);
                round = true;
            }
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

/// The process group a running command leads, and why it was stopped, once
/// it was.
type Running = Option<(u32, Option<&'static str>)>;

/// The command running, so Ctrl+c and the time limit can stop it.
#[derive(Clone, Default)]
struct Current(Arc<Mutex<Running>>);

impl Current {
    fn stop(&self, why: &'static str, signal: &str) {
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((group, stopped)) = current.as_mut() {
            stopped.get_or_insert(why);
            stop_group(*group, signal);
        }
    }

    fn set(&self, group: Option<u32>) -> Option<&'static str> {
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let stopped = current.and_then(|(_, stopped)| stopped);
        *current = group.map(|group| (group, None));
        stopped
    }
}

/// Signals the process group `leader` leads, through kill(1), which std does
/// not offer without a C library binding.
fn stop_group(leader: u32, signal: &str) {
    let _ = Command::new("kill")
        .args([signal, "--", &format!("-{leader}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn runner(
    given: &Receiver<Job>,
    send: &impl Fn(Reply) -> bool,
    asks: &Sender<Ask>,
    commands: &Commands,
    current: &Current,
    job_lock: &Path,
) {
    for job in given {
        let finished = match lock_jobs(job_lock, &job.label) {
            Ok(_held) => run(&job, send, current),
            Err(running) => Reply::Refused(running),
        };
        commands.finished();
        if !send(finished) {
            return;
        }
        let _ = asks.send(Ask::Soon);
    }
}

/// Takes the lock every copy of rServers runs its commands under, so a window
/// opened while a closed one's command still runs cannot start another beside
/// it: a stack shown stopped half way through a restart invites `s`. The lock
/// holds the label, for the copy refused to name. It is freed when the file
/// is closed, so a copy that dies frees it too.
fn lock_jobs(path: &Path, label: &str) -> Result<Option<File>, String> {
    let Ok(mut file) = OpenOptions::new().create(true).truncate(false).write(true).open(path) else {
        // Without a lock the command still runs, as before there was one.
        return Ok(None);
    };
    match file.try_lock() {
        Ok(()) => {
            let _ = file.set_len(0).and_then(|()| file.write_all(label.as_bytes()));
            Ok(Some(file))
        }
        Err(fs::TryLockError::WouldBlock) => {
            let running = fs::read_to_string(path).unwrap_or_default();
            let running = if running.is_empty() { "A command" } else { running.trim() };
            Err(format!("{running} is still running in a closed rServers window"))
        }
        Err(fs::TryLockError::Error(_)) => Ok(None),
    }
}

/// Runs `job` with its output and errors in one stream, as a terminal shows
/// them, passing on each line as it comes. It runs in a process group of its
/// own, so Ctrl+c and the time limit stop what it started too.
fn run(job: &Job, send: &impl Fn(Reply) -> bool, current: &Current) -> Reply {
    let finished = |success, last| Reply::Finished { label: job.label.clone(), success, last };
    let (reader, writer) = match std::io::pipe() {
        Ok(pipe) => pipe,
        Err(problem) => return finished(false, Some(problem.to_string())),
    };
    let mut command = Command::new(&job.program);
    command.args(&job.arguments).stdin(Stdio::null()).process_group(0);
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
    current.set(Some(child.id()));
    let (done, ended) = channel::<()>();
    let watch = current.clone();
    thread::spawn(move || {
        if ended.recv_timeout(LIMIT) == Err(RecvTimeoutError::Timeout) {
            watch.stop("stopped after 15 minutes", "-TERM");
            if ended.recv_timeout(GRACE) == Err(RecvTimeoutError::Timeout) {
                watch.stop("stopped after 15 minutes", "-KILL");
            }
        }
    });
    let mut last = None;
    // Read to the end whatever a line holds: stopping early would leave the
    // command writing into a pipe nobody reads, which kills it at its next line.
    let mut reader = BufReader::new(reader);
    let mut bytes = Vec::new();
    while reader.read_until(b'\n', &mut bytes).is_ok_and(|read| read > 0) {
        let line = plain(&String::from_utf8_lossy(&bytes));
        bytes.clear();
        if !line.is_empty() {
            send(Reply::Said(line.clone()));
            last = Some(line);
        }
    }
    let success = child.wait().is_ok_and(|status| status.success());
    drop(done);
    match current.set(None) {
        Some(why) => finished(false, Some(why.to_owned())),
        None => finished(success, last),
    }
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
        let worker = Worker::spawn(
            quiet_places(folder.path()),
            Duration::from_secs(3600),
            folder.path().join("job.lock"),
            || {},
        );
        assert!(next_answer(&worker, Duration::from_secs(10)), "no first round");
        worker.ask(Ask::Now);
        assert!(next_answer(&worker, Duration::from_secs(10)), "no round on asking");
    }

    #[test]
    fn a_config_read_again_asks_at_once_and_then_on_its_own_schedule() {
        let folder = tempfile::tempdir().unwrap();
        let worker = Worker::spawn(
            quiet_places(folder.path()),
            Duration::from_secs(3600),
            folder.path().join("job.lock"),
            || {},
        );
        assert!(next_answer(&worker, Duration::from_secs(10)), "no first round");
        worker.configure(quiet_places(folder.path()), Duration::from_millis(100));
        assert!(next_answer(&worker, Duration::from_secs(10)), "no round on reading the config");
        assert!(next_answer(&worker, Duration::from_secs(10)), "the new schedule was not kept");
    }

    #[test]
    fn a_commands_lines_come_as_it_prints_them_and_a_round_follows() {
        let folder = tempfile::tempdir().unwrap();
        let worker = Worker::spawn(
            quiet_places(folder.path()),
            Duration::from_secs(3600),
            folder.path().join("job.lock"),
            || {},
        );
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
        let worker = Worker::spawn(
            quiet_places(folder.path()),
            Duration::from_secs(3600),
            folder.path().join("job.lock"),
            || {},
        );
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
    fn a_hidden_window_gets_no_rounds_on_the_schedule_but_still_on_asking() {
        let folder = tempfile::tempdir().unwrap();
        let worker = Worker::spawn(
            quiet_places(folder.path()),
            Duration::from_millis(50),
            folder.path().join("job.lock"),
            || {},
        );
        assert!(next_answer(&worker, Duration::from_secs(10)), "no first round");
        worker.ask(Ask::Hidden);
        // A round already under way when it was hidden may still come.
        next_answer(&worker, Duration::from_millis(300));
        assert!(!next_answer(&worker, Duration::from_millis(400)), "a round while hidden");
        worker.ask(Ask::Now);
        assert!(next_answer(&worker, Duration::from_secs(10)), "no round on asking while hidden");
        assert!(!next_answer(&worker, Duration::from_millis(400)), "the schedule went on while hidden");
        worker.ask(Ask::Shown);
        assert!(next_answer(&worker, Duration::from_secs(10)), "no round on the schedule once shown");
    }

    #[test]
    fn a_line_that_is_not_utf8_does_not_stop_the_reading() {
        let folder = tempfile::tempdir().unwrap();
        let program = script(folder.path(), "media-stack", r"printf 'caf\351\n'; sleep 0.1; echo after; echo done");
        let job = Job { label: "x".into(), program, arguments: Vec::new() };
        let said = Mutex::new(Vec::new());
        let reply = run(
            &job,
            &|reply| {
                if let Reply::Said(line) = reply {
                    said.lock().unwrap().push(line);
                }
                true
            },
            &Current::default(),
        );
        let Reply::Finished { success, last, .. } = reply else { panic!("not finished") };
        assert_eq!(said.into_inner().unwrap(), ["caf\u{fffd}", "after", "done"]);
        assert_eq!((success, last.as_deref()), (true, Some("done")));
    }

    #[test]
    fn a_command_is_refused_while_another_copys_command_holds_the_lock() {
        let folder = tempfile::tempdir().unwrap();
        let lock = folder.path().join("job.lock");
        let _held = lock_jobs(&lock, "media-stack restart").unwrap().unwrap();
        let worker = Worker::spawn(quiet_places(folder.path()), Duration::from_secs(3600), lock.clone(), || {});
        let program = script(folder.path(), "media-stack", "echo started");
        worker.run(Job { label: "media-stack start".into(), program, arguments: vec!["start".into()] });
        let refused = loop {
            match worker.replies.recv_timeout(Duration::from_secs(10)).unwrap() {
                Reply::Refused(refused) => break refused,
                Reply::Finished { .. } => panic!("it ran beside the other copy's command"),
                _ => {}
            }
        };
        assert_eq!(refused, "media-stack restart is still running in a closed rServers window");
        drop(_held);
        // A process another test starts meanwhile shares the lock until it
        // runs its program, so it may take a moment to be free.
        let deadline = Instant::now() + Duration::from_secs(2);
        while lock_jobs(&lock, "media-stack start").is_err() {
            assert!(Instant::now() < deadline, "the lock was not freed");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn cancelling_stops_the_command_and_what_it_started() {
        let folder = tempfile::tempdir().unwrap();
        let worker = Worker::spawn(
            quiet_places(folder.path()),
            Duration::from_secs(3600),
            folder.path().join("job.lock"),
            || {},
        );
        let program = script(folder.path(), "media-stack", "echo waiting; sleep 30 & wait");
        worker.run(Job { label: "media-stack start".into(), program, arguments: vec!["start".into()] });
        let started = Instant::now();
        let finished = loop {
            match worker.replies.recv_timeout(Duration::from_secs(10)).unwrap() {
                Reply::Said(_) => worker.cancel(),
                finished @ Reply::Finished { .. } => break finished,
                _ => {}
            }
        };
        assert!(started.elapsed() < Duration::from_secs(10), "the sleep it started was left holding the pipe");
        let Reply::Finished { success, last, .. } = finished else { unreachable!() };
        assert_eq!((success, last.as_deref()), (false, Some("cancelled with Ctrl+c")));
    }

    #[test]
    fn a_missing_program_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let job = Job { label: "x".into(), program: folder.path().join("missing"), arguments: Vec::new() };
        let Reply::Finished { success, last, .. } = run(&job, &|_| true, &Current::default()) else {
            panic!("not finished")
        };
        assert!(!success);
        assert!(last.unwrap().contains("missing"));
    }
}
