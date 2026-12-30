//! The day as sections of rows, made from what the sources last said. Pure:
//! the screen draws it and the keys walk through it.

use agents::{Activity, Agents, Session};
use chrono::NaiveDateTime;
use projects::Project;
use projects::git::GitState;
use servers::Servers;
use servers::board::{self, STACK_STOPPED, State};

use crate::disks::{self, Disk};
use crate::open::Target;
use crate::tasks::{self, Tasks};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tasks,
    Claude,
    Projects,
    Servers,
    Disks,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Tasks, Kind::Claude, Kind::Projects, Kind::Servers, Kind::Disks];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Tasks => "Tasks",
            Kind::Claude => "Claude",
            Kind::Projects => "Projects",
            Kind::Servers => "Servers",
            Kind::Disks => "Disks",
        }
    }
}

/// What a colour means; `draw` decides which of the terminal's it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Plain,
    Faint,
    Good,
    Busy,
    Notice,
    Warning,
    Bad,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    /// What it is, whatever else changes: the cursor stays on it.
    pub key: String,
    /// The colour of the dot in front.
    pub mark: Tone,
    pub title: String,
    /// Said faintly after the title: a project, a branch, a prompt.
    pub note: String,
    /// At the right end.
    pub detail: String,
    pub tone: Tone,
    /// A bar before the detail, from 0 to 1.
    pub bar: Option<f64>,
    pub target: Option<Target>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub kind: Kind,
    /// Beside the name, such as `2 waiting`.
    pub summary: String,
    pub items: Vec<Item>,
    /// Said where the items would be when there are none.
    pub empty: &'static str,
    /// Why what is shown may be old, or missing.
    pub problem: Option<String>,
}

/// What each source said last; `None` before its first answer.
#[derive(Default)]
pub struct Day {
    pub tasks: Option<Tasks>,
    pub tasks_problem: Option<String>,
    pub agents: Agents,
    pub agents_problem: Option<String>,
    pub projects: Option<Vec<(Project, Result<GitState, String>)>>,
    pub servers: Option<Servers>,
    pub disks: Option<Vec<Disk>>,
}

impl Day {
    /// Every section, in order. `at` is now in Unix seconds, `now` on this
    /// machine's clock.
    pub fn sections(&self, now: NaiveDateTime, at: u64) -> Vec<Section> {
        Kind::ALL
            .into_iter()
            .map(|kind| match kind {
                Kind::Tasks => self.tasks(now),
                Kind::Claude => self.claude(at),
                Kind::Projects => self.projects(),
                Kind::Servers => self.servers(),
                Kind::Disks => self.disks(),
            })
            .collect()
    }

    fn tasks(&self, now: NaiveDateTime) -> Section {
        let mut found = self.tasks.clone().unwrap_or_default();
        tasks::sort(&mut found.tasks);
        let mut late = 0;
        let items: Vec<Item> = found
            .tasks
            .iter()
            .map(|task| {
                let (detail, passed) = tasks::when(task, now);
                late += usize::from(passed);
                Item {
                    key: format!("task {}", task.id),
                    mark: match task.priority {
                        4 => Tone::Bad,
                        3 => Tone::Warning,
                        2 => Tone::Notice,
                        _ => Tone::Faint,
                    },
                    title: one_line(&tasks::plain(&task.content)),
                    note: found.projects.get(&task.project_id).map(|name| one_line(name)).unwrap_or_default(),
                    detail,
                    tone: if passed { Tone::Bad } else { Tone::Plain },
                    target: Some(Target::Task(task.id.clone())),
                    ..Item::default()
                }
            })
            .collect();
        let summary = match (items.len(), late) {
            (0, _) => String::new(),
            (due, 0) => format!("{due} due"),
            (due, late) => format!("{due} due, {late} late"),
        };
        let empty = if self.tasks.is_some() { "Nothing due today" } else { "Asking Todoist…" };
        Section { kind: Kind::Tasks, summary, items, empty, problem: self.tasks_problem.clone() }
    }

    fn claude(&self, at: u64) -> Section {
        let mut sessions: Vec<&Session> = self.agents.rows.iter().collect();
        sessions.sort_by(|a, b| (a.state, &a.name).cmp(&(b.state, &b.name)));
        let waiting = sessions.iter().filter(|session| session.state == Activity::Waiting).count();
        let items = sessions
            .into_iter()
            .map(|session| {
                let (mark, tone) = match session.state {
                    Activity::Waiting => (Tone::Warning, Tone::Warning),
                    Activity::Working => (Tone::Busy, Tone::Plain),
                    Activity::Done => (Tone::Good, Tone::Plain),
                    Activity::Idle => (Tone::Faint, Tone::Faint),
                };
                // One in a tag came from a program, such as another agent.
                let prompt = session.prompt.as_deref().filter(|prompt| !prompt.starts_with('<')).unwrap_or_default();
                Item {
                    key: format!("session {}", session.key),
                    mark,
                    title: one_line(&session.name),
                    note: one_line(prompt),
                    detail: format!("{} {}", session.state.name(), ago(at.saturating_sub(session.at / 1000))),
                    tone,
                    target: Some(Target::Session(session.clone())),
                    ..Item::default()
                }
            })
            .collect();
        let summary = if waiting > 0 { format!("{waiting} waiting for you") } else { String::new() };
        let problem = self.agents_problem.clone().or_else(|| self.agents.problem.clone());
        Section { kind: Kind::Claude, summary, items, empty: "No sessions", problem }
    }

    fn projects(&self) -> Section {
        let read = self.projects.as_deref().unwrap_or_default();
        let with_work = read.iter().filter(|(_, state)| state.as_ref().is_ok_and(GitState::has_work)).count();
        let items = read
            .iter()
            .map(|(project, state)| {
                let (mark, note, detail, tone) = match state {
                    Ok(state) => {
                        let counts =
                            [(state.changed, "changed"), (state.unpushed, "unpushed"), (state.behind(), "behind")];
                        let said: Vec<String> = counts
                            .into_iter()
                            .filter(|(count, _)| *count > 0)
                            .map(|(count, word)| format!("{count} {word}"))
                            .collect();
                        if said.is_empty() {
                            (Tone::Good, state.branch.clone(), "clean".to_owned(), Tone::Faint)
                        } else {
                            (Tone::Warning, state.branch.clone(), said.join(", "), Tone::Plain)
                        }
                    }
                    Err(problem) => (Tone::Bad, String::new(), one_line(problem), Tone::Bad),
                };
                Item {
                    key: format!("project {}", project.folder.display()),
                    mark,
                    title: one_line(&project.name),
                    note: one_line(&note),
                    detail,
                    tone,
                    target: Some(Target::Project {
                        session: project.session.clone(),
                        folder: project.folder.to_string_lossy().into_owned(),
                    }),
                    ..Item::default()
                }
            })
            .collect();
        let summary = if with_work > 0 { format!("{with_work} to commit or push") } else { String::new() };
        let empty = if self.projects.is_some() { "No projects found" } else { "Reading git…" };
        Section { kind: Kind::Projects, summary, items, empty, problem: None }
    }

    fn servers(&self) -> Section {
        let rows = self.servers.as_ref().map(|servers| board::rows(Some(servers))).unwrap_or_default();
        let items: Vec<Item> = rows
            .into_iter()
            .filter(|row| row.kind == board::Kind::Server && row.state != State::Unwanted)
            .map(|row| {
                let (mark, tone) = match row.state {
                    State::On => (Tone::Good, Tone::Plain),
                    State::Busy => (Tone::Busy, Tone::Plain),
                    State::Wrong => (Tone::Bad, Tone::Bad),
                    State::Off | State::Asking | State::Unwanted => (Tone::Faint, Tone::Faint),
                };
                // The hint in it is rServers' key.
                let detail = if row.status == STACK_STOPPED { "Stack stopped".to_owned() } else { row.status };
                Item {
                    key: format!("server {}", row.title),
                    mark,
                    title: row.title,
                    detail: one_line(&detail),
                    tone,
                    target: Some(Target::Servers),
                    ..Item::default()
                }
            })
            .collect();
        let wrong = items.iter().filter(|item| item.mark == Tone::Bad).count();
        let summary = if wrong > 0 { format!("{wrong} in trouble") } else { String::new() };
        let empty = if self.servers.is_some() { "None run on this machine" } else { "Asking the servers…" };
        Section { kind: Kind::Servers, summary, items, empty, problem: None }
    }

    fn disks(&self) -> Section {
        let items = self.disks.iter().flatten().map(|disk| {
            let tone = match disk.used {
                0.9.. => Tone::Bad,
                0.8.. => Tone::Warning,
                _ => Tone::Good,
            };
            Item {
                key: format!("disk {}", disk.path),
                mark: tone,
                title: one_line(&disk.path),
                detail: format!("{} free of {}", disks::size(disk.free), disks::size(disk.size)),
                bar: Some(disk.used),
                ..Item::default()
            }
        });
        let empty = if self.disks.is_some() { "No disks found" } else { "Reading the disks…" };
        Section { kind: Kind::Disks, summary: String::new(), items: items.collect(), empty, problem: None }
    }
}

/// Only what can be drawn: a line break or an escape sequence in a task or a
/// prompt would move the rest of the screen.
fn one_line(text: &str) -> String {
    let spaced: String = text.chars().map(|character| if character.is_control() { ' ' } else { character }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn ago(seconds: u64) -> String {
    match seconds {
        0..60 => "now".to_owned(),
        60..3_600 => format!("{} min", seconds / 60),
        3_600..86_400 => format!("{} h", seconds / 3_600),
        _ => format!("{} d", seconds / 86_400),
    }
}

#[cfg(test)]
pub mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use chrono::NaiveDate;
    use projects::git::Upstream;
    use todoist::{Due, Task};

    use super::*;

    pub const AT: u64 = 1_800_000_000;

    pub fn noon() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 30).unwrap().and_hms_opt(12, 0, 0).unwrap()
    }

    fn task(id: &str, content: &str, date: &str, priority: u8) -> Task {
        Task {
            id: id.into(),
            content: content.into(),
            project_id: "p".into(),
            priority,
            due: Some(Due { date: date.into(), ..Due::default() }),
            ..Task::default()
        }
    }

    fn session(name: &str, state: Activity, minutes: u64, prompt: Option<&str>) -> Session {
        Session {
            key: name.into(),
            name: name.into(),
            folder: "/p/app".into(),
            state,
            at: (AT - minutes * 60) * 1000,
            prompt: prompt.map(str::to_owned),
            pane: None,
        }
    }

    /// A day with something in every section but the servers.
    pub fn day() -> Day {
        let state = |changed, unpushed, behind| {
            let upstream = Some(Upstream { name: "origin/main".into(), ahead: unpushed, behind });
            Ok(GitState { branch: "main".into(), changed, unpushed, upstream, last_commit: None })
        };
        let project = |name: &str| Project::of(PathBuf::from(format!("/p/{name}")));
        Day {
            tasks: Some(Tasks {
                tasks: vec![
                    task("1", "Send the **report**", "2026-12-30T17:00:00", 1),
                    task("2", "Pay the rent", "2026-12-27", 4),
                ],
                projects: HashMap::from([("p".into(), "Home".into())]),
            }),
            agents: Agents {
                rows: vec![
                    session("app-2", Activity::Working, 0, Some("Fix the\nbuild")),
                    session("app-1", Activity::Waiting, 5, Some("Allow Bash?")),
                    session("app-3", Activity::Done, 90, Some("<agent-message from=\"a\">")),
                ],
                ..Agents::default()
            },
            projects: Some(vec![(project("app"), state(3, 1, 0)), (project("site"), state(0, 0, 0))]),
            disks: Some(vec![Disk { path: "/".into(), size: 1_000_000_000_000, free: 50_000_000_000, used: 0.95 }]),
            ..Day::default()
        }
    }

    fn section(day: &Day, kind: Kind) -> Section {
        day.sections(noon(), AT).into_iter().find(|section| section.kind == kind).unwrap()
    }

    fn said(section: &Section) -> Vec<(&str, &str, &str)> {
        section.items.iter().map(|item| (item.title.as_str(), item.note.as_str(), item.detail.as_str())).collect()
    }

    #[test]
    fn tasks_say_when_and_where_and_the_late_ones_are_counted() {
        let tasks = section(&day(), Kind::Tasks);
        assert_eq!(said(&tasks), [("Pay the rent", "Home", "3 days late"), ("Send the report", "Home", "5:00 PM")]);
        assert_eq!((tasks.summary.as_str(), tasks.items[0].tone), ("2 due, 1 late", Tone::Bad));
    }

    #[test]
    fn the_session_waiting_for_you_comes_first_with_its_prompt_on_one_line() {
        let claude = section(&day(), Kind::Claude);
        assert_eq!(
            said(&claude),
            [
                ("app-1", "Allow Bash?", "waiting 5 min"),
                ("app-2", "Fix the build", "working now"),
                ("app-3", "", "done 1 h")
            ]
        );
        assert_eq!(claude.summary, "1 waiting for you");
    }

    #[test]
    fn projects_say_what_is_not_pushed_or_that_they_are_clean() {
        let mut day = day();
        day.projects.as_mut().unwrap().push((Project::of("/p/broken".into()), Err("not a repository".into())));
        let projects = section(&day, Kind::Projects);
        assert_eq!(
            said(&projects),
            [("app", "main", "3 changed, 1 unpushed"), ("site", "main", "clean"), ("broken", "", "not a repository")]
        );
        assert_eq!(projects.summary, "1 to commit or push");
    }

    #[test]
    fn a_nearly_full_disk_is_red() {
        let disks = section(&day(), Kind::Disks);
        assert_eq!((disks.items[0].mark, disks.items[0].detail.as_str()), (Tone::Bad, "50 GB free of 1.0 TB"));
        assert_eq!(disks.items[0].target, None);
    }

    #[test]
    fn a_source_that_has_not_answered_says_it_is_asked_and_one_with_nothing_says_that() {
        let asked = Day::default();
        assert_eq!(section(&asked, Kind::Tasks).empty, "Asking Todoist…");
        assert_eq!(section(&asked, Kind::Servers).empty, "Asking the servers…");
        let nothing = Day { tasks: Some(Tasks::default()), ..Day::default() };
        assert_eq!(section(&nothing, Kind::Tasks).empty, "Nothing due today");
    }

    #[test]
    fn nothing_that_moves_the_cursor_reaches_the_screen() {
        assert_eq!(one_line("a\tb\x1b[2J\r\n  c"), "a b [2J c");
    }
}
