//! What git says about one repository, through the git command line as
//! repos.py asks it, rather than through gix: the counts then match the
//! script's to the line, the user's own git config (fsmonitor, includes,
//! credential helpers for a fetch) applies as in a terminal, and nothing large
//! is built. Every command runs with `--no-optional-locks`, so a read never
//! takes the index lock from a commit in progress, and with a time limit, so
//! a repository on a hung disk or a fetch from a server that never answers
//! only ever holds its own row.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitState {
    /// The branch checked out, `(detached)` without one, as porcelain v2 says.
    pub branch: String,
    /// Uncommitted changes, untracked files included: one a line of `git status`.
    pub changed: usize,
    /// Commits on any branch that no remote-tracking branch holds, as the
    /// clone last saw its remotes; none where there is no remote to push to.
    pub unpushed: usize,
    /// The branch's upstream, and how far each is ahead of the other.
    pub upstream: Option<Upstream>,
    pub last_commit: Option<Commit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upstream {
    pub name: String,
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// Unix seconds.
    pub at: u64,
    pub subject: String,
}

impl GitState {
    /// What repos.py counts as work not yet on a remote.
    pub fn has_work(&self) -> bool {
        self.changed > 0 || self.unpushed > 0
    }

    pub fn behind(&self) -> usize {
        self.upstream.as_ref().map_or(0, |upstream| upstream.behind)
    }
}

/// Reads the repository in `folder`. Only `git status` failing fails the read,
/// as only it makes repos.py leave a repository out.
pub fn read(folder: &Path, timeout: Duration) -> Result<GitState, String> {
    let status = git(folder, &["status", "--porcelain=v2", "--branch"], timeout)?;
    let mut state = parse_status(&status);
    let has_remote = git(folder, &["remote"], timeout).is_ok_and(|remotes| !remotes.trim().is_empty());
    if has_remote {
        let count = git(folder, &["rev-list", "--count", "--branches", "--not", "--remotes"], timeout);
        state.unpushed = count.ok().and_then(|count| count.trim().parse().ok()).unwrap_or(0);
    }
    // A repository with no commits yet has no last one.
    state.last_commit = git(folder, &["log", "-1", "--format=%ct%x09%s"], timeout).ok().and_then(|line| {
        let (at, subject) = line.trim_end_matches('\n').split_once('\t')?;
        Some(Commit { at: at.parse().ok()?, subject: subject.to_owned() })
    });
    Ok(state)
}

/// Fetches every remote, dropping the branches they no longer have, so
/// `behind` and `unpushed` say what the remotes hold now.
pub fn fetch(folder: &Path, timeout: Duration) -> Result<(), String> {
    git(folder, &["fetch", "--all", "--prune", "--quiet"], timeout).map(drop)
}

/// The branch and the counts in `git status --porcelain=v2 --branch`.
pub fn parse_status(text: &str) -> GitState {
    let mut state = GitState::default();
    let (mut upstream, mut ahead, mut behind) = (None, 0, 0);
    for line in text.lines() {
        let Some(header) = line.strip_prefix("# ") else {
            state.changed += 1;
            continue;
        };
        if let Some(head) = header.strip_prefix("branch.head ") {
            state.branch = head.to_owned();
        } else if let Some(name) = header.strip_prefix("branch.upstream ") {
            upstream = Some(name.to_owned());
        } else if let Some(counts) = header.strip_prefix("branch.ab ") {
            let mut counts = counts.split_whitespace();
            let mut count = |sign: char| {
                counts.next().and_then(|count| count.strip_prefix(sign)).and_then(|count| count.parse().ok())
            };
            (ahead, behind) = (count('+').unwrap_or(0), count('-').unwrap_or(0));
        }
    }
    state.upstream = upstream.map(|name| Upstream { name, ahead, behind });
    state
}

/// Runs git in `folder` and gives what it printed, or what it said went
/// wrong (`why`).
pub fn git(folder: &Path, arguments: &[&str], timeout: Duration) -> Result<String, String> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(folder)
        .arg("--no-optional-locks")
        .args(arguments)
        // A fetch that wants a password fails rather than waiting for one.
        .env("GIT_TERMINAL_PROMPT", "0")
        // Git's messages in English, so `why` finds its `fatal: ` whatever
        // the user's language. Porcelain output and commit subjects are the
        // same in every locale.
        .env("LC_ALL", "C.UTF-8");
    let Some(finished) = within(command, timeout).map_err(|error| format!("git: {error}"))? else {
        return Err(format!("git {} took longer than {} s", arguments[0], timeout.as_secs()));
    };
    if finished.status.success() {
        return Ok(finished.printed);
    }
    Err(why(&finished.said).map_or_else(|| format!("git {} failed", arguments[0]), str::to_owned))
}

/// What a command printed, once it ended in time.
pub struct Finished {
    pub status: ExitStatus,
    pub printed: String,
    pub said: String,
}

/// Runs `command` with no input and waits at most `timeout` for it, giving
/// `None` when it took longer. It runs in its own process group, so a command
/// past its time is stopped with what it started: ssh under a fetch, the shell
/// under an alias. The stopped command is reaped on a thread of its own, as one
/// stuck on a hung disk does not die until its read returns, and waiting for
/// it here would hold the caller past its time after all.
pub fn within(mut command: Command, timeout: Duration) -> Result<Option<Finished>, String> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    // Read on threads, so a full pipe never stops the command before it can finish.
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let printed = thread::spawn(move || read_all(out.as_mut()));
    let said = thread::spawn(move || read_all(err.as_mut()));
    let started = Instant::now();
    let mut pause = Duration::from_millis(1);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= timeout => {
                stop_group(child.id());
                let _ = child.kill();
                thread::spawn(move || child.wait());
                return Ok(None);
            }
            Ok(None) => {
                thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(20));
            }
            Err(error) => return Err(error.to_string()),
        }
    };
    // Something it put in the background can keep its pipes open after it
    // ended (a terminal started without its output sent elsewhere), and
    // reading to their end would wait as long as that runs. It is left
    // running: the command itself finished, and it may be what was asked for.
    let mut pause = Duration::from_millis(1);
    while !(printed.is_finished() && said.is_finished()) {
        if started.elapsed() >= timeout {
            return Ok(None);
        }
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(20));
    }
    // The release profile aborts on a panic, so the readers cannot have left one.
    let printed = printed.join().expect("git's stdout reader panicked");
    let said = said.join().expect("git's stderr reader panicked");
    Ok(Some(Finished { status, printed, said }))
}

/// Why git failed, from what it wrote to stderr: its first `fatal:` line, the
/// cause, as the lines after it are hints ("Stopping at filesystem boundary",
/// "Please make sure you have the correct access rights"). A remote that could
/// not be read says its cause on the line before instead ("Permission denied
/// (publickey)", "ERROR: Repository not found"), as ssh or the server wrote it.
/// Without a `fatal:` line, the last line.
fn why(said: &str) -> Option<&str> {
    let lines: Vec<&str> = said.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let Some(at) = lines.iter().position(|line| line.starts_with("fatal: ")) else {
        return lines.last().copied();
    };
    let fatal = &lines[at]["fatal: ".len()..];
    match lines[..at].last() {
        Some(cause) if fatal == "Could not read from remote repository." => Some(cause),
        _ => Some(fatal),
    }
}

/// Kills the process group `leader` leads, through kill(1), which std does
/// not offer without a C library binding.
fn stop_group(leader: u32) {
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{leader}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn read_all(pipe: Option<&mut impl Read>) -> String {
    let mut bytes = Vec::new();
    if let Some(pipe) = pipe {
        let _ = pipe.read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Real repositories for the tests, made with the git on this machine and
/// none of its user's config.
#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    pub fn run(folder: &Path, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(arguments)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub fn init(folder: &Path) -> PathBuf {
        fs::create_dir_all(folder).unwrap();
        run(folder, &["init", "--quiet", "-b", "main"]);
        folder.to_path_buf()
    }

    pub fn commit(folder: &Path, file: &str, subject: &str) {
        fs::write(folder.join(file), subject).unwrap();
        run(folder, &["add", file]);
        run(folder, &["commit", "--quiet", "-m", subject]);
    }

    /// A bare remote, and a clone of it with one commit pushed.
    pub fn cloned(root: &Path, name: &str) -> (PathBuf, PathBuf) {
        let remote = root.join(format!("{name}.git"));
        fs::create_dir_all(&remote).unwrap();
        run(&remote, &["init", "--quiet", "--bare", "-b", "main"]);
        let clone = root.join(name);
        run(root, &["clone", "--quiet", remote.to_str().unwrap(), clone.to_str().unwrap()]);
        commit(&clone, "README", "First");
        run(&clone, &["push", "--quiet", "-u", "origin", "main"]);
        (remote, clone)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::testing::*;
    use super::*;

    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn porcelain_v2_gives_the_branch_its_upstream_and_the_changes() {
        let status = "# branch.oid 4b825dc\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +2 -3\n\
                      1 .M N... 100644 100644 100644 a b src/app.rs\n? notes.txt\n";
        let state = parse_status(status);
        assert_eq!((state.branch.as_str(), state.changed), ("main", 2));
        assert_eq!(state.upstream, Some(Upstream { name: "origin/main".into(), ahead: 2, behind: 3 }));
    }

    #[test]
    fn a_detached_head_and_no_upstream_are_said_as_git_says_them() {
        let state = parse_status("# branch.oid 4b825dc\n# branch.head (detached)\n");
        assert_eq!((state.branch.as_str(), state.changed, state.upstream), ("(detached)", 0, None));
    }

    #[test]
    fn a_clean_clone_has_nothing_to_do() {
        let root = tempfile::tempdir().unwrap();
        let (_, clone) = cloned(root.path(), "app");
        let state = read(&clone, LONG).unwrap();
        assert_eq!((state.branch.as_str(), state.changed, state.unpushed, state.behind()), ("main", 0, 0, 0));
        assert_eq!(state.last_commit.map(|commit| commit.subject), Some("First".to_owned()));
        assert!(!read(&clone, LONG).unwrap().has_work());
    }

    #[test]
    fn changes_and_commits_on_any_branch_not_pushed_are_counted() {
        let root = tempfile::tempdir().unwrap();
        let (_, clone) = cloned(root.path(), "app");
        commit(&clone, "a.txt", "Second");
        run(&clone, &["switch", "--quiet", "-c", "side"]);
        commit(&clone, "b.txt", "On the side");
        run(&clone, &["switch", "--quiet", "main"]);
        fs::write(clone.join("README"), "changed").unwrap();
        fs::write(clone.join("new.txt"), "untracked").unwrap();
        let state = read(&clone, LONG).unwrap();
        assert_eq!((state.changed, state.unpushed), (2, 2));
        assert_eq!(state.upstream.map(|upstream| (upstream.ahead, upstream.behind)), Some((1, 0)));
    }

    #[test]
    fn a_fetch_shows_what_the_remote_got_from_elsewhere() {
        let root = tempfile::tempdir().unwrap();
        let (remote, clone) = cloned(root.path(), "app");
        let other = root.path().join("other");
        run(root.path(), &["clone", "--quiet", remote.to_str().unwrap(), other.to_str().unwrap()]);
        commit(&other, "c.txt", "From elsewhere");
        run(&other, &["push", "--quiet"]);
        assert_eq!(read(&clone, LONG).unwrap().behind(), 0, "nothing is fetched by a read");
        fetch(&clone, LONG).unwrap();
        assert_eq!(read(&clone, LONG).unwrap().behind(), 1);
    }

    #[test]
    fn a_repository_with_no_remote_has_nothing_to_push() {
        let root = tempfile::tempdir().unwrap();
        let folder = init(&root.path().join("local"));
        commit(&folder, "a.txt", "Only here");
        let state = read(&folder, LONG).unwrap();
        assert_eq!((state.unpushed, state.upstream), (0, None));
    }

    #[test]
    fn a_repository_with_no_commits_reads_without_a_last_one() {
        let root = tempfile::tempdir().unwrap();
        let folder = init(&root.path().join("empty"));
        let state = read(&folder, LONG).unwrap();
        assert_eq!((state.branch.as_str(), state.last_commit), ("main", None));
    }

    #[test]
    fn a_folder_that_is_no_repository_says_why() {
        let root = tempfile::tempdir().unwrap();
        let problem = read(root.path(), LONG).unwrap_err();
        assert!(problem.contains("not a git repository"), "{problem}");
    }

    #[test]
    fn a_fetch_that_cannot_reach_its_remote_fails_with_gits_words() {
        let root = tempfile::tempdir().unwrap();
        let (remote, clone) = cloned(root.path(), "app");
        fs::remove_dir_all(remote).unwrap();
        let problem = fetch(&clone, LONG).unwrap_err();
        assert!(problem.contains("does not appear to be a git repository"), "{problem}");
    }

    #[test]
    fn gits_first_fatal_line_says_why_and_the_hints_after_it_do_not() {
        let boundary = "fatal: not a git repository (or any parent up to mount point /)\n\
                        Stopping at filesystem boundary (GIT_DISCOVERY_ACROSS_FILESYSTEM not set).\n";
        assert_eq!(why(boundary), Some("not a git repository (or any parent up to mount point /)"));
        let gone = "fatal: '/gone' does not appear to be a git repository\n\
                    fatal: Could not read from remote repository.\n\n\
                    Please make sure you have the correct access rights\nand the repository exists.\n";
        assert_eq!(why(gone), Some("'/gone' does not appear to be a git repository"));
    }

    #[test]
    fn a_remote_that_cannot_be_read_says_the_cause_ssh_gave_before_it() {
        let denied = "git@github.com: Permission denied (publickey).\n\
                      fatal: Could not read from remote repository.\n\n\
                      Please make sure you have the correct access rights\n";
        assert_eq!(why(denied), Some("git@github.com: Permission denied (publickey)."));
        let missing = "ERROR: Repository not found.\nfatal: Could not read from remote repository.\n";
        assert_eq!(why(missing), Some("ERROR: Repository not found."));
        let alone = "fatal: Could not read from remote repository.\n";
        assert_eq!(why(alone), Some("Could not read from remote repository."));
    }

    #[test]
    fn without_a_fatal_line_the_last_line_says_why() {
        assert_eq!(why("warning: a\nerror: could not lock config file\n\n"), Some("error: could not lock config file"));
        assert_eq!(why(" \n"), None);
    }

    #[test]
    fn a_git_command_past_its_time_is_stopped() {
        let root = tempfile::tempdir().unwrap();
        let folder = init(&root.path().join("slow"));
        // An alias that sleeps stands in for a hung disk or server.
        run(&folder, &["config", "alias.slow", "!sleep 5"]);
        let started = Instant::now();
        let problem = git(&folder, &["slow"], Duration::from_millis(200)).unwrap_err();
        assert!(problem.contains("took longer"), "{problem}");
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
