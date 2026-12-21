//! What the window knows, kept apart from the window so it can be tested:
//! the projects in the order they were found, what git last said of each,
//! which reads and fetches are under way, and the Claude Code sessions that
//! belong to each project. Also the search, which every word typed must match.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::agents::{self, Activity, Session};
use crate::git::GitState;
use crate::paths;
use crate::projects::Project;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub project: Project,
    /// The folder as tmux-sessionizer shows it, under `~`.
    pub shown_folder: String,
    /// What the last read said; `None` until the first one answers.
    pub git: Option<Result<GitState, String>>,
    /// The newest read asked for; older answers are dropped.
    generation: u64,
    pub reading: bool,
    /// A read was asked for while one was under way, which may have looked
    /// before a fetch moved the remote branches: one more follows it.
    read_again: bool,
    pub fetching: bool,
    /// Why the last fetch failed, until the next one works.
    pub fetch_problem: Option<String>,
    /// The project's Claude Code sessions, most urgent first.
    pub sessions: Vec<Session>,
}

impl Row {
    fn of(project: Project, home: &Path) -> Self {
        Self {
            shown_folder: paths::shown(&project.folder, home),
            project,
            git: None,
            generation: 0,
            reading: false,
            read_again: false,
            fetching: false,
            fetch_problem: None,
            sessions: Vec::new(),
        }
    }

    pub fn state(&self) -> Option<&GitState> {
        self.git.as_ref().and_then(|git| git.as_ref().ok())
    }

    /// The session `a` goes to: the one waiting, else the most recent busy one.
    pub fn agent(&self) -> Option<&Session> {
        self.sessions.first()
    }

    pub fn activity(&self) -> Option<Activity> {
        self.agent().map(|session| session.state)
    }

    pub fn waiting(&self) -> bool {
        self.activity() == Some(Activity::Waiting)
    }

    fn matches(&self, words: &[String]) -> bool {
        let branch = self.state().map_or("", |state| state.branch.as_str());
        let haystack = format!("{} {} {}", self.project.name, branch, self.shown_folder).to_lowercase();
        words.iter().all(|word| haystack.contains(word.as_str()))
    }
}

/// The counts the header shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub projects: usize,
    /// Uncommitted changes or unpushed commits, as the bar counts them.
    pub with_work: usize,
    pub behind: usize,
    pub waiting: usize,
    pub reading: usize,
    pub fetching: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Board {
    pub rows: Vec<Row>,
    /// Whether the projects have been looked for yet.
    pub found: bool,
    sessions: Vec<Session>,
    /// Why rAgents' sessions could not be read, if they could not.
    pub agents_problem: Option<String>,
    generation: u64,
}

impl Board {
    /// The projects found, keeping what is known of the ones already shown.
    pub fn take_found(&mut self, found: Vec<Project>, home: &Path) {
        let mut known: HashMap<PathBuf, Row> =
            self.rows.drain(..).map(|row| (row.project.folder.clone(), row)).collect();
        self.rows = found
            .into_iter()
            .map(|project| match known.remove(&project.folder) {
                Some(row) => Row { project, ..row },
                None => Row::of(project, home),
            })
            .collect();
        self.found = true;
        self.place_sessions();
    }

    /// Marks row `index` as being read, and gives what to ask the pool. With a
    /// read already under way nothing is asked now: `take_read` asks for one
    /// more when that one answers, so what is shown is never older than this.
    pub fn start_read(&mut self, index: usize) -> Option<(PathBuf, u64)> {
        self.generation += 1;
        let generation = self.generation;
        let row = self.rows.get_mut(index)?;
        if row.reading {
            row.read_again = true;
            return None;
        }
        row.reading = true;
        row.generation = generation;
        Some((row.project.folder.clone(), generation))
    }

    /// Every row not being read already.
    pub fn start_reads(&mut self) -> Vec<(PathBuf, u64)> {
        (0..self.rows.len()).filter_map(|index| self.start_read(index)).collect()
    }

    /// A read's answer, and the read to ask for next if another was wanted
    /// while it ran.
    pub fn take_read(
        &mut self,
        folder: &Path,
        generation: u64,
        result: Result<GitState, String>,
    ) -> Option<(PathBuf, u64)> {
        let index = self.rows.iter().position(|row| row.project.folder == folder)?;
        let row = &mut self.rows[index];
        if generation < row.generation {
            return None;
        }
        row.reading = false;
        row.git = Some(result);
        if !std::mem::take(&mut row.read_again) {
            return None;
        }
        self.start_read(index)
    }

    /// Marks row `index` as being fetched, unless it is already.
    pub fn start_fetch(&mut self, index: usize) -> Option<PathBuf> {
        let row = self.rows.get_mut(index)?;
        if row.fetching {
            return None;
        }
        row.fetching = true;
        Some(row.project.folder.clone())
    }

    /// A fetch's answer, and the row to read again after it.
    pub fn take_fetched(&mut self, folder: &Path, result: Result<(), String>) -> Option<usize> {
        let index = self.rows.iter().position(|row| row.project.folder == folder)?;
        let row = &mut self.rows[index];
        row.fetching = false;
        row.fetch_problem = result.err();
        Some(index)
    }

    pub fn take_sessions(&mut self, sessions: Result<Vec<Session>, String>) {
        match sessions {
            Ok(sessions) => {
                self.sessions = sessions;
                self.agents_problem = None;
            }
            // The sessions last read stay: rAgents rewrites the file often,
            // and a read can land in the middle of a write.
            Err(problem) => self.agents_problem = Some(problem),
        }
        self.place_sessions();
    }

    fn place_sessions(&mut self) {
        let folders: Vec<&Path> = self.rows.iter().map(|row| row.project.folder.as_path()).collect();
        let mut placed: Vec<Vec<Session>> = vec![Vec::new(); self.rows.len()];
        for session in &self.sessions {
            if let Some(index) = agents::owner(&folders, &session.folder) {
                placed[index].push(session.clone());
            }
        }
        for (row, mut sessions) in self.rows.iter_mut().zip(placed) {
            sessions.sort_by(|a, b| a.state.cmp(&b.state).then(b.at.cmp(&a.at)));
            row.sessions = sessions;
        }
    }

    /// The rows the search lets through, in order: each word typed must be in
    /// the project's name, branch or folder, in any case.
    pub fn matching(&self, query: &str) -> Vec<usize> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        (0..self.rows.len()).filter(|&index| self.rows[index].matches(&words)).collect()
    }

    pub fn summary(&self) -> Summary {
        let count = |test: &dyn Fn(&Row) -> bool| self.rows.iter().filter(|row| test(row)).count();
        Summary {
            projects: self.rows.len(),
            with_work: count(&|row| row.state().is_some_and(GitState::has_work)),
            behind: count(&|row| row.state().is_some_and(|state| state.behind() > 0)),
            waiting: count(&|row| row.waiting()),
            reading: count(&|row| row.reading),
            fetching: count(&|row| row.fetching),
        }
    }
}

/// The place in `shown` (row indices) of the next row after `from` whose
/// session waits, going round.
pub fn next_waiting(board: &Board, shown: &[usize], from: usize) -> Option<usize> {
    let count = shown.len();
    (1..=count).map(|step| (from + step) % count).find(|&at| board.rows[shown[at]].waiting())
}

/// How long ago, in the largest unit that fits.
pub fn ago(seconds: u64) -> String {
    match seconds {
        0..60 => "just now".to_owned(),
        60..3_600 => format!("{}m ago", seconds / 60),
        3_600..86_400 => format!("{}h ago", seconds / 3_600),
        86_400..2_592_000 => format!("{}d ago", seconds / 86_400),
        2_592_000..31_536_000 => format!("{}mo ago", seconds / 2_592_000),
        _ => format!("{}y ago", seconds / 31_536_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::Upstream;

    const HOME: &str = "/home/me";

    fn project(folder: &str) -> Project {
        Project::of(PathBuf::from(folder))
    }

    fn board(folders: &[&str]) -> Board {
        let mut board = Board::default();
        board.take_found(folders.iter().map(|folder| project(folder)).collect(), Path::new(HOME));
        board
    }

    fn state(branch: &str, changed: usize, unpushed: usize, behind: usize) -> GitState {
        let upstream = Some(Upstream { name: "origin/main".into(), ahead: 0, behind });
        GitState { branch: branch.into(), changed, unpushed, upstream, last_commit: None }
    }

    fn session(name: &str, folder: &str, state: Activity, at: u64) -> Session {
        Session { key: name.into(), name: name.into(), folder: folder.into(), state, at, pane: None }
    }

    #[test]
    fn a_read_answers_its_row_and_an_older_read_is_dropped() {
        let mut board = board(&["/home/me/projects/app"]);
        let folder = PathBuf::from("/home/me/projects/app");
        let (_, first) = board.start_read(0).unwrap();
        assert_eq!(board.take_read(&folder, first, Ok(state("main", 1, 0, 0))), None);
        let (_, second) = board.start_read(0).unwrap();
        board.take_read(&folder, first, Ok(state("old", 0, 0, 0)));
        assert!(board.rows[0].reading, "the older answer is not the one waited for");
        board.take_read(&folder, second, Ok(state("main", 2, 0, 0)));
        assert_eq!((board.rows[0].reading, board.rows[0].state().map(|state| state.changed)), (false, Some(2)));
    }

    #[test]
    fn a_read_asked_for_during_another_follows_it_once() {
        let mut board = board(&["/p/app"]);
        let (folder, first) = board.start_read(0).unwrap();
        // A fetch answers while the read runs, which may have looked before it.
        assert_eq!(board.start_read(0), None, "one read at a time");
        assert_eq!(board.start_read(0), None);
        let (again, second) = board.take_read(&folder, first, Ok(state("main", 0, 0, 0))).unwrap();
        assert_eq!((again.as_path(), board.rows[0].reading), (folder.as_path(), true));
        assert_eq!(board.take_read(&folder, second, Ok(state("main", 0, 0, 1))), None, "only one more");
        assert_eq!((board.rows[0].reading, board.rows[0].state().map(GitState::behind)), (false, Some(1)));
    }

    #[test]
    fn finding_again_keeps_what_was_read_and_drops_what_is_gone() {
        let mut board = board(&["/p/a", "/p/b"]);
        let (folder, generation) = board.start_read(1).unwrap();
        board.take_read(&folder, generation, Ok(state("dev", 0, 0, 0)));
        board.take_found(vec![project("/p/b"), project("/p/c")], Path::new(HOME));
        let names: Vec<&str> = board.rows.iter().map(|row| row.project.name.as_str()).collect();
        assert_eq!(names, ["b", "c"]);
        assert_eq!(board.rows[0].state().map(|state| state.branch.as_str()), Some("dev"));
        assert_eq!(board.rows[1].git, None);
    }

    #[test]
    fn the_search_wants_every_word_in_the_name_branch_or_folder() {
        let mut board = board(&["/home/me/projects/personal-apps", "/home/me/linux-dotfiles", "/srv/site"]);
        let (folder, generation) = board.start_read(2).unwrap();
        board.take_read(&folder, generation, Ok(state("feature/Login", 0, 0, 0)));
        assert_eq!(board.matching(""), [0, 1, 2]);
        assert_eq!(board.matching("APPS"), [0]);
        assert_eq!(board.matching("~/projects"), [0]);
        assert_eq!(board.matching("site login"), [2]);
        assert_eq!(board.matching("site main"), Vec::<usize>::new());
    }

    #[test]
    fn sessions_go_to_their_projects_waiting_first() {
        let mut board = board(&["/p/app", "/p/app/vendor/lib", "/p/notes"]);
        board.take_sessions(Ok(vec![
            session("app-1", "/p/app", Activity::Working, 5),
            session("app-2", "/p/app/src", Activity::Waiting, 1),
            session("lib", "/p/app/vendor/lib", Activity::Done, 1),
            session("elsewhere", "/tmp", Activity::Waiting, 1),
        ]));
        let names = |row: &Row| row.sessions.iter().map(|session| session.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&board.rows[0]), ["app-2", "app-1"]);
        assert_eq!(names(&board.rows[1]), ["lib"]);
        assert!(board.rows[0].waiting() && !board.rows[1].waiting() && board.rows[2].agent().is_none());
        assert_eq!(board.summary().waiting, 1);
    }

    #[test]
    fn a_broken_read_of_the_sessions_keeps_the_last_ones() {
        let mut board = board(&["/p/app"]);
        board.take_sessions(Ok(vec![session("app-1", "/p/app", Activity::Waiting, 1)]));
        board.take_sessions(Err("rAgents' state file: EOF".into()));
        assert_eq!((board.rows[0].sessions.len(), board.agents_problem.is_some()), (1, true));
        board.take_found(vec![project("/p/app")], Path::new(HOME));
        assert_eq!(board.rows[0].sessions.len(), 1, "finding again keeps them too");
    }

    #[test]
    fn next_waiting_goes_round_the_rows_shown() {
        let mut board = board(&["/p/a", "/p/b", "/p/c", "/p/d"]);
        board.take_sessions(Ok(vec![
            session("a", "/p/a", Activity::Waiting, 1),
            session("c", "/p/c", Activity::Waiting, 1),
        ]));
        let shown = [0, 1, 2, 3];
        assert_eq!(next_waiting(&board, &shown, 0), Some(2));
        assert_eq!(next_waiting(&board, &shown, 2), Some(0));
        assert_eq!(next_waiting(&board, &[1, 3], 0), None);
    }

    #[test]
    fn a_fetch_is_asked_once_and_its_failure_kept_until_one_works() {
        let mut board = board(&["/p/a"]);
        let folder = board.start_fetch(0).unwrap();
        assert_eq!(board.start_fetch(0), None);
        assert_eq!(board.take_fetched(&folder, Err("Could not resolve host".into())), Some(0));
        assert_eq!(board.rows[0].fetch_problem.as_deref(), Some("Could not resolve host"));
        board.start_fetch(0);
        board.take_fetched(&folder, Ok(()));
        assert_eq!((board.rows[0].fetching, board.rows[0].fetch_problem.clone()), (false, None));
    }

    #[test]
    fn the_summary_counts_what_the_bar_counts() {
        let mut board = board(&["/p/a", "/p/b", "/p/c"]);
        for (index, state) in
            [state("main", 2, 0, 0), state("main", 0, 3, 1), state("main", 0, 0, 0)].into_iter().enumerate()
        {
            let (folder, generation) = board.start_read(index).unwrap();
            board.take_read(&folder, generation, Ok(state));
        }
        let summary = board.summary();
        assert_eq!((summary.projects, summary.with_work, summary.behind, summary.reading), (3, 2, 1, 0));
    }

    #[test]
    fn ages_are_said_in_the_largest_unit_that_fits() {
        let said: Vec<String> = [0, 59, 60, 3_599, 3_600, 90_000, 2_592_000, 40_000_000].map(ago).into();
        assert_eq!(said, ["just now", "just now", "1m ago", "59m ago", "1h ago", "1d ago", "1mo ago", "1y ago"]);
    }
}
