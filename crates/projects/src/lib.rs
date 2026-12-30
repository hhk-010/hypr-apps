//! The projects, for rProjects and rToday: finding them (here), reading each
//! one's git state (`git`), opening one in tmux (`open`), and rProjects' config,
//! which says where they are (`config`).
//!
//! Which folders are projects: the git repositories tmux-sessionizer offers,
//! found the way its `fd -t d -d 2 . ~/projects` finds folders. A root that is
//! a repository itself counts too, so one kept outside `~/projects` can be
//! named on its own. Hidden folders and links are left out, as `fd` leaves them
//! out unless asked.

pub mod config;
pub mod git;
pub mod open;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use crate::git::GitState;

/// How long the roots may take to search. A root on a network mount that went
/// away hangs in a folder read and does not answer a kill, so its search is left
/// on its thread and finds nothing, rather than holding the list, and
/// `--status` with it, for good. A real search takes milliseconds.
const ROOT_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// The folder's own name, which repos.py reports.
    pub name: String,
    pub folder: PathBuf,
    /// The tmux session tmux-sessionizer and the dotfiles' leader keys give
    /// the folder, so all of them reach the same session.
    pub session: String,
}

impl Project {
    pub fn of(folder: PathBuf) -> Self {
        let name = folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        Self { session: session_name(&name), name, folder }
    }
}

/// tmux reads `.` and `:` in a target as separators, so tmux-sessionizer
/// writes them as `_`.
pub fn session_name(folder_name: &str) -> String {
    folder_name.replace(['.', ':'], "_")
}

/// Every repository in `roots`, in the order of the roots and then by path,
/// each once, down to `depth` levels below its root. Each root is searched on
/// a thread of its own, and a root still searching at `ROOT_LIMIT` finds none.
pub fn find(roots: &[PathBuf], depth: usize) -> Vec<Project> {
    let searches: Vec<_> = roots.iter().map(|root| search(root.clone(), depth)).collect();
    let deadline = Instant::now() + ROOT_LIMIT;
    let mut found: Vec<PathBuf> = Vec::new();
    for search in searches {
        let left = deadline.saturating_duration_since(Instant::now());
        for folder in search.recv_timeout(left).unwrap_or_default() {
            // Two roots can overlap, or one can be named twice.
            let same = |known: &PathBuf| known == &folder || same_folder(known, &folder);
            if !found.iter().any(same) {
                found.push(folder);
            }
        }
    }
    found.into_iter().map(Project::of).collect()
}

/// The repositories in `root` and below it, sorted, sent when the search ends.
fn search(root: PathBuf, depth: usize) -> Receiver<Vec<PathBuf>> {
    let (send, found) = mpsc::channel();
    thread::spawn(move || {
        let mut here = Vec::new();
        if is_repository(&root) {
            here.push(root.clone());
        }
        walk(&root, depth, &mut here);
        here.sort();
        let _ = send.send(here);
    });
    found
}

fn walk(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        // The entry's own type, so a link to a folder is not followed.
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        if !is_folder || hidden {
            continue;
        }
        let path = entry.path();
        if is_repository(&path) {
            found.push(path.clone());
        }
        walk(&path, depth - 1, found);
    }
}

/// A `.git` folder, or the `.git` file of a worktree or submodule, as
/// repos.py checks.
fn is_repository(folder: &Path) -> bool {
    folder.join(".git").exists()
}

fn same_folder(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Reads every project on `threads` threads at once and gives the results in
/// the projects' order, for `rProjects --status` and rToday.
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
    use super::*;

    fn repository(path: &Path) {
        fs::create_dir_all(path.join(".git")).unwrap();
    }

    fn names(projects: &[Project], root: &Path) -> Vec<String> {
        projects.iter().map(|project| project.folder.strip_prefix(root).unwrap().display().to_string()).collect()
    }

    #[test]
    fn repositories_are_found_two_levels_down_in_order() {
        let root = tempfile::tempdir().unwrap();
        let projects = root.path().join("projects");
        repository(&projects.join("zeta"));
        repository(&projects.join("alpha"));
        repository(&projects.join("work").join("api"));
        repository(&projects.join("work").join("deep").join("too-deep"));
        fs::create_dir_all(projects.join("notes")).unwrap();
        let found = find(std::slice::from_ref(&projects), 2);
        assert_eq!(names(&found, &projects), ["alpha", "work/api", "zeta"]);
    }

    #[test]
    fn a_root_that_is_a_repository_counts_and_comes_first() {
        let root = tempfile::tempdir().unwrap();
        let dotfiles = root.path().join("linux-dotfiles");
        repository(&dotfiles);
        repository(&dotfiles.join("extras").join("vendored"));
        let found = find(std::slice::from_ref(&dotfiles), 2);
        assert_eq!(names(&found, &dotfiles), ["", "extras/vendored"]);
        assert_eq!(found[0].name, "linux-dotfiles");
    }

    #[test]
    fn hidden_folders_and_links_are_left_out() {
        let root = tempfile::tempdir().unwrap();
        let projects = root.path().join("projects");
        repository(&projects.join(".cache").join("clone"));
        repository(&root.path().join("elsewhere"));
        fs::create_dir_all(&projects).unwrap();
        std::os::unix::fs::symlink(root.path().join("elsewhere"), projects.join("linked")).unwrap();
        repository(&projects.join("real"));
        assert_eq!(names(&find(std::slice::from_ref(&projects), 2), &projects), ["real"]);
    }

    #[test]
    fn roots_keep_their_order_and_a_folder_comes_once() {
        let root = tempfile::tempdir().unwrap();
        let (projects, dotfiles) = (root.path().join("projects"), root.path().join("linux-dotfiles"));
        repository(&projects.join("app"));
        repository(&dotfiles);
        let found = find(&[dotfiles.clone(), projects.clone(), projects.clone(), root.path().join("missing")], 2);
        let folders: Vec<&Path> = found.iter().map(|project| project.folder.as_path()).collect();
        assert_eq!(folders, [dotfiles.as_path(), projects.join("app").as_path()]);
    }

    #[test]
    fn the_session_is_the_folder_name_with_dots_and_colons_made_underscores() {
        assert_eq!(Project::of(PathBuf::from("/p/site.github.io")).session, "site_github_io");
        assert_eq!(session_name("a:b"), "a_b");
    }
}
