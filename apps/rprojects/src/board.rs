//! What the window knows, kept apart from the window so it can be tested:
//! the projects in the order they were found, what git last said of each,
//! which reads and fetches are under way, and the Claude Code sessions, under
//! the project each belongs to or at the end when it belongs to none. Also the
//! lines the list is made of, and the search, which every word typed must match.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::agents::{self, Activity, Agents, Session};
use crate::git::GitState;
use crate::paths;
use crate::projects::Project;
use crate::usage::Usage;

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
    /// The project's Claude Code sessions by name, so a line keeps its place
    /// whatever its session does.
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
        self.sessions.iter().min_by_key(|session| (session.state, Reverse(session.at)))
    }

    /// What the search looks in: the name, the branch and the folder.
    fn words(&self) -> String {
        let branch = self.state().map_or("", |state| state.branch.as_str());
        format!("{} {} {}", self.project.name, branch, self.shown_folder)
    }
}

/// One line of the list, each of which the selection can be on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// `Board::rows[_]`.
    Project(usize),
    /// A session under the project `row`, or in no project, by its place in
    /// `Row::sessions` or `Board::elsewhere`.
    Session { row: Option<usize>, at: usize },
}

/// What a line is of, which holds while lines come and go above it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    Project(PathBuf),
    /// By rAgents' key.
    Session(String),
}

fn has_words(text: &str, words: &[String]) -> bool {
    let text = text.to_lowercase();
    words.iter().all(|word| text.contains(word.as_str()))
}

/// The counts the header shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    pub projects: usize,
    /// Uncommitted changes or unpushed commits, as the bar counts them.
    pub with_work: usize,
    pub behind: usize,
    /// Sessions, not projects.
    pub waiting: usize,
    pub reading: usize,
    pub fetching: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Board {
    pub rows: Vec<Row>,
    /// Whether the projects have been looked for yet.
    pub found: bool,
    agents: Agents,
    /// The sessions in no project's folder, by name.
    pub elsewhere: Vec<Session>,
    /// Why rAgents' state file could not be read, if it could not.
    agents_problem: Option<String>,
    home: PathBuf,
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
        self.home = home.to_owned();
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

    pub fn take_agents(&mut self, agents: Result<Agents, String>) {
        match agents {
            Ok(agents) => {
                self.agents = agents;
                self.agents_problem = None;
            }
            // What was last read stays, rather than every session going at once.
            Err(problem) => self.agents_problem = Some(problem),
        }
        self.place_sessions();
    }

    pub fn usage(&self) -> &Usage {
        &self.agents.usage
    }

    /// What is wrong with rAgents: its state file, or the config it read.
    pub fn agents_problem(&self) -> Option<String> {
        let config = || self.agents.problem.as_ref().map(|problem| format!("rAgents: {problem}"));
        self.agents_problem.clone().or_else(config)
    }

    fn place_sessions(&mut self) {
        // Until the projects are found, no session can be said to be in none.
        if !self.found {
            return;
        }
        let folders: Vec<&Path> = self.rows.iter().map(|row| row.project.folder.as_path()).collect();
        let mut placed: Vec<Vec<Session>> = vec![Vec::new(); self.rows.len()];
        let mut elsewhere = Vec::new();
        let mut sessions = self.agents.rows.clone();
        sessions.sort_by(|a, b| (&a.name, &a.key).cmp(&(&b.name, &b.key)));
        for session in sessions {
            match agents::owner(&folders, &session.folder) {
                Some(index) => placed[index].push(session),
                None => elsewhere.push(session),
            }
        }
        for (row, sessions) in self.rows.iter_mut().zip(placed) {
            row.sessions = sessions;
        }
        self.elsewhere = elsewhere;
    }

    /// The list's lines that the search lets through: each project with its
    /// sessions under it, then the sessions in no project. Every word typed
    /// must be in a project's name, branch or folder, in any case, which keeps
    /// all its sessions, or in those and one session's name and prompt, which
    /// keeps the project with that session.
    pub fn lines(&self, query: &str) -> Vec<Line> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let found = |around: &str, session: &Session| {
            has_words(&format!("{around} {} {}", session.name, session.prompt.as_deref().unwrap_or("")), &words)
        };
        let mut lines = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            let around = row.words();
            let whole = has_words(&around, &words);
            let sessions: Vec<Line> = (0..row.sessions.len())
                .filter(|&at| whole || found(&around, &row.sessions[at]))
                .map(|at| Line::Session { row: Some(index), at })
                .collect();
            if whole || !sessions.is_empty() {
                lines.push(Line::Project(index));
                lines.extend(sessions);
            }
        }
        lines.extend(
            (0..self.elsewhere.len())
                .filter(|&at| found(&self.shown_folder(&self.elsewhere[at]), &self.elsewhere[at]))
                .map(|at| Line::Session { row: None, at }),
        );
        lines
    }

    /// The project a line is, or is under.
    pub fn row_of(&self, line: Line) -> Option<usize> {
        match line {
            Line::Project(row) => Some(row),
            Line::Session { row, .. } => row,
        }
    }

    /// The session a line is, if it is one.
    pub fn session(&self, line: Line) -> Option<&Session> {
        match line {
            Line::Project(_) => None,
            Line::Session { row: Some(row), at } => self.rows.get(row)?.sessions.get(at),
            Line::Session { row: None, at } => self.elsewhere.get(at),
        }
    }

    pub fn subject(&self, line: Line) -> Option<Subject> {
        match line {
            Line::Project(row) => Some(Subject::Project(self.rows.get(row)?.project.folder.clone())),
            Line::Session { .. } => self.session(line).map(|session| Subject::Session(session.key.clone())),
        }
    }

    /// A session's folder under `~`.
    pub fn shown_folder(&self, session: &Session) -> String {
        paths::shown(Path::new(&session.folder), &self.home)
    }

    pub fn summary(&self) -> Summary {
        let count = |test: &dyn Fn(&Row) -> bool| self.rows.iter().filter(|row| test(row)).count();
        Summary {
            projects: self.rows.len(),
            with_work: count(&|row| row.state().is_some_and(GitState::has_work)),
            behind: count(&|row| row.state().is_some_and(|state| state.behind() > 0)),
            waiting: self.agents.rows.iter().filter(|session| session.state == Activity::Waiting).count(),
            reading: count(&|row| row.reading),
            fetching: count(&|row| row.fetching),
        }
    }
}

/// The place in `lines` of the next session after `from` that waits, going round.
pub fn next_waiting(board: &Board, lines: &[Line], from: usize) -> Option<usize> {
    let count = lines.len();
    let waits = |line| board.session(line).is_some_and(|session| session.state == Activity::Waiting);
    (1..=count).map(|step| (from + step) % count).find(|&at| waits(lines[at]))
}

/// Where half a screen `direction` (down, or up when negative) of `from`
/// lands, over lines of these `heights`: at least one line on.
pub fn half_page(heights: &[f32], from: usize, direction: i32, screen: f32) -> usize {
    let mut left = screen / 2.0;
    let mut at = from;
    loop {
        let next = at.saturating_add_signed(direction.signum() as isize);
        if next == at || next >= heights.len() {
            return at;
        }
        left -= heights[next];
        if left < 0.0 && at != from {
            return at;
        }
        at = next;
    }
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
        Session { key: name.into(), name: name.into(), folder: folder.into(), state, at, prompt: None, pane: None }
    }

    fn sessions(rows: Vec<Session>) -> Result<Agents, String> {
        Ok(Agents { rows, ..Agents::default() })
    }

    fn under(row: usize, at: usize) -> Line {
        Line::Session { row: Some(row), at }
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
        let matching = |query: &str| -> Vec<usize> {
            board.lines(query).into_iter().filter_map(|line| board.row_of(line)).collect()
        };
        assert_eq!(matching(""), [0, 1, 2]);
        assert_eq!(matching("APPS"), [0]);
        assert_eq!(matching("~/projects"), [0]);
        assert_eq!(matching("site login"), [2]);
        assert_eq!(matching("site main"), Vec::<usize>::new());
    }

    #[test]
    fn the_search_finds_a_session_by_its_name_or_prompt_under_its_project() {
        let mut board = board(&["/p/app", "/p/notes"]);
        let asked = |name: &str, folder: &str, prompt: &str| Session {
            prompt: Some(prompt.into()),
            ..session(name, folder, Activity::Working, 1)
        };
        board.take_agents(sessions(vec![
            asked("app-1", "/p/app", "Fix the footer"),
            asked("app-2", "/p/app", "Add a header"),
            asked("scratch", "/home/me/tmp", "Try the footer"),
        ]));
        let all = [Line::Project(0), under(0, 0), under(0, 1)];
        assert_eq!(board.lines("p/app"), all, "the project's own words keep every session");
        assert_eq!(board.lines("app-2"), [Line::Project(0), under(0, 1)]);
        assert_eq!(board.lines("FOOTER"), [Line::Project(0), under(0, 0), Line::Session { row: None, at: 0 }]);
        assert_eq!(board.lines("~/tmp footer"), [Line::Session { row: None, at: 0 }]);
        assert_eq!(board.lines("notes footer"), []);
    }

    #[test]
    fn sessions_go_under_their_projects_by_name_and_the_rest_to_the_end() {
        let mut board = board(&["/p/app", "/p/app/vendor/lib", "/p/notes"]);
        board.take_agents(sessions(vec![
            session("app-2", "/p/app/src", Activity::Waiting, 1),
            session("app-1", "/p/app", Activity::Working, 5),
            session("lib", "/p/app/vendor/lib", Activity::Done, 1),
            session("elsewhere", "/tmp", Activity::Waiting, 1),
        ]));
        let names = |row: &Row| row.sessions.iter().map(|session| session.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&board.rows[0]), ["app-1", "app-2"]);
        assert_eq!(names(&board.rows[1]), ["lib"]);
        let lines = [
            Line::Project(0),
            under(0, 0),
            under(0, 1),
            Line::Project(1),
            under(1, 0),
            Line::Project(2),
            Line::Session { row: None, at: 0 },
        ];
        assert_eq!(board.lines(""), lines);
        assert_eq!(board.session(lines[6]).map(|session| session.name.as_str()), Some("elsewhere"));
        assert_eq!(board.summary().waiting, 2, "a session in no project counts too");
    }

    #[test]
    fn a_goes_to_the_waiting_session_or_else_the_busy_one_last_heard_of() {
        let mut board = board(&["/p/app"]);
        let mut agent = |states: [(Activity, u64); 3]| {
            let named = states.iter().zip(["app-1", "app-2", "app-3"]);
            board.take_agents(sessions(named.map(|(&(state, at), name)| session(name, "/p/app", state, at)).collect()));
            board.rows[0].agent().unwrap().name.clone()
        };
        assert_eq!(agent([(Activity::Working, 9), (Activity::Waiting, 1), (Activity::Done, 5)]), "app-2");
        assert_eq!(agent([(Activity::Working, 3), (Activity::Done, 9), (Activity::Working, 5)]), "app-3");
    }

    #[test]
    fn a_line_is_known_by_its_subject_when_sessions_come_above_it() {
        let mut board = board(&["/p/app"]);
        board.take_agents(sessions(vec![session("app-2", "/p/app", Activity::Working, 1)]));
        let subject = board.subject(under(0, 0)).unwrap();
        assert_eq!(subject, Subject::Session("app-2".into()));
        board.take_agents(sessions(vec![
            session("app-1", "/p/app", Activity::Working, 1),
            session("app-2", "/p/app", Activity::Working, 1),
        ]));
        assert_eq!(board.subject(under(0, 1)), Some(subject));
        assert_eq!(board.subject(Line::Project(0)), Some(Subject::Project("/p/app".into())));
    }

    #[test]
    fn sessions_read_before_the_projects_wait_for_them() {
        let mut board = Board::default();
        board.take_agents(sessions(vec![session("app-1", "/p/app", Activity::Working, 1)]));
        assert_eq!(board.lines(""), []);
        board.take_found(vec![project("/p/app")], Path::new(HOME));
        assert_eq!(board.lines(""), [Line::Project(0), under(0, 0)]);
    }

    #[test]
    fn half_a_page_goes_by_the_lines_heights_and_at_least_one() {
        let heights = [60.0, 30.0, 30.0, 60.0, 60.0, 30.0];
        assert_eq!(half_page(&heights, 0, 1, 240.0), 3, "30 + 30 + 60");
        assert_eq!(half_page(&heights, 3, 1, 240.0), 5, "no further than the last");
        assert_eq!(half_page(&heights, 5, -1, 240.0), 3);
        assert_eq!(half_page(&heights, 2, 1, 40.0), 3, "a line taller than half the window");
        assert_eq!(half_page(&[], 0, 1, 240.0), 0);
    }

    #[test]
    fn a_broken_read_of_the_sessions_keeps_the_last_ones() {
        let mut board = board(&["/p/app"]);
        board.take_agents(sessions(vec![session("app-1", "/p/app", Activity::Waiting, 1)]));
        board.take_agents(Err("rAgents' state file: EOF".into()));
        assert_eq!((board.rows[0].sessions.len(), board.agents_problem().is_some()), (1, true));
        board.take_found(vec![project("/p/app")], Path::new(HOME));
        assert_eq!(board.rows[0].sessions.len(), 1, "finding again keeps them too");
        board.take_agents(Ok(Agents { problem: Some("config.toml: line 3".into()), ..Agents::default() }));
        assert_eq!(board.agents_problem().as_deref(), Some("rAgents: config.toml: line 3"));
    }

    #[test]
    fn next_waiting_goes_round_the_sessions_shown() {
        let mut board = board(&["/p/a", "/p/b", "/p/c", "/p/d"]);
        board.take_agents(sessions(vec![
            session("a", "/p/a", Activity::Waiting, 1),
            session("b", "/p/b", Activity::Working, 1),
            session("c", "/p/c", Activity::Waiting, 1),
        ]));
        // a, its session, b, its session, c, its session, d.
        let lines = board.lines("");
        assert_eq!(next_waiting(&board, &lines, 0), Some(1), "from the project onto its own session");
        assert_eq!(next_waiting(&board, &lines, 1), Some(5));
        assert_eq!(next_waiting(&board, &lines, 5), Some(1));
        assert_eq!(next_waiting(&board, &board.lines("p/b"), 0), None);
        assert_eq!(next_waiting(&board, &[], 0), None);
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
