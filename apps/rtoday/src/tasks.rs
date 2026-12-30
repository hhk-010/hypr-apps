//! The tasks due: asked of Todoist with the filter in the config, and kept in
//! a file, so the next start shows them at once and still does offline.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

use bitwarden::secrets::{Secrets, Token};
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};
use todoist::{Problem, Task, Todoist};

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Tasks {
    pub tasks: Vec<Task>,
    /// The projects' names by their ids.
    pub projects: HashMap<String, String>,
}

/// Where the tasks come from. The token stays in memory only.
pub struct Source {
    pub api: String,
    pub secrets: Secrets,
    pub token_name: String,
    pub query: String,
    pub token: Token,
}

impl Source {
    /// The tasks now. The projects' names are asked for only when a task is
    /// in one that `known` does not name.
    pub fn load(&mut self, known: &HashMap<String, String>) -> Result<Tasks, String> {
        let query = self.query.clone();
        let tasks = self.call(|todoist| todoist.filter(&query))?;
        let mut projects = known.clone();
        if tasks.iter().any(|task| !projects.contains_key(&task.project_id)) {
            let resources = self.call(Todoist::resources)?;
            projects = resources.projects.into_iter().map(|project| (project.id, project.name)).collect();
        }
        Ok(Tasks { tasks, projects })
    }

    fn call<T>(&mut self, call: impl Fn(&Todoist) -> Result<T, Problem>) -> Result<T, String> {
        let refused = |problem: &Problem| matches!(problem, Problem::Refused);
        let api = &self.api;
        self.token
            .with(&self.secrets, &self.token_name, refused, |token| call(&Todoist::at(api, token.to_owned())))
            .map_err(|problem| problem.to_string())?
            .map_err(|problem| problem.to_string())
    }
}

/// The copy from the last time, if there is one that can be read.
pub fn saved(path: &Path) -> Option<Tasks> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Written beside its place and renamed onto it, so a crash mid-write never
/// leaves half a file.
pub fn save(path: &Path, tasks: &Tasks) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let partial = path.with_extension("json.new");
    fs::write(&partial, serde_json::to_vec(tasks)?)?;
    fs::rename(&partial, path)
}

/// The latest first: what is overdue, then today's by time, those without one
/// last, and the most urgent first among equals.
pub fn sort(tasks: &mut [Task]) {
    tasks.sort_by_key(|task| {
        let (day, time) = due(task).unwrap_or((NaiveDate::MAX, None));
        (day, time.is_none(), time, Reverse(task.priority))
    });
}

pub fn due(task: &Task) -> Option<(NaiveDate, Option<NaiveTime>)> {
    task.due.as_ref()?.here()
}

/// When it is due as said at `now`, and whether that has passed.
pub fn when(task: &Task, now: NaiveDateTime) -> (String, bool) {
    let Some((day, time)) = due(task) else { return (String::new(), false) };
    let late = (now.date() - day).num_days();
    let at = time.map(|time| time.format("%-I:%M %p").to_string());
    match late {
        0 => (at.unwrap_or_default(), time.is_some_and(|time| time < now.time())),
        1 => ("yesterday".to_owned(), true),
        2.. => (format!("{late} days late"), true),
        _ => (day.format("%a %-d %b").to_string(), false),
    }
}

/// The text without Markdown's signs: a link's words, and no `**` or `` ` ``.
pub fn plain(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(open) = rest.find('[') {
        let link = rest[open..].find("](").and_then(|middle| {
            let end = rest[open + middle..].find(')')?;
            Some((&rest[open + 1..open + middle], open + middle + end + 1))
        });
        match link {
            Some((words, end)) if !words.contains('[') => {
                out.push_str(&rest[..open]);
                out.push_str(words);
                rest = &rest[end..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "")
}

#[cfg(test)]
mod tests {
    use fake_server::{FakeServer, Reply};
    use serde_json::json;
    use todoist::Due;

    use super::*;

    fn task(id: &str, date: &str, priority: u8) -> Task {
        Task {
            id: id.into(),
            content: id.into(),
            project_id: "p".into(),
            priority,
            due: Some(Due { date: date.into(), ..Due::default() }),
            ..Task::default()
        }
    }

    fn noon() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 30).unwrap().and_hms_opt(12, 0, 0).unwrap()
    }

    fn source(api: String) -> Source {
        Source {
            api,
            secrets: Secrets::read_by(|name| Ok(format!("the {name}"))),
            token_name: "token".into(),
            query: "today".into(),
            token: Token::default(),
        }
    }

    #[test]
    fn a_task_says_how_late_it_is() {
        let said = |date| when(&task("t", date, 1), noon());
        assert_eq!(said("2026-12-27"), ("3 days late".into(), true));
        assert_eq!(said("2026-12-29T17:00:00"), ("yesterday".into(), true));
        assert_eq!(said("2026-12-30"), (String::new(), false));
        assert_eq!(said("2026-12-30T09:30:00"), ("9:30 AM".into(), true));
        assert_eq!(said("2026-12-30T17:00:00"), ("5:00 PM".into(), false));
        assert_eq!(said("2027-01-02"), ("Sat 2 Jan".into(), false));
        assert_eq!(when(&Task::default(), noon()), (String::new(), false));
    }

    #[test]
    fn late_tasks_come_first_then_todays_by_time_then_by_priority() {
        let mut tasks = vec![
            task("low", "2026-12-30", 1),
            task("urgent", "2026-12-30", 4),
            task("evening", "2026-12-30T18:00:00", 1),
            task("morning", "2026-12-30T08:00:00", 1),
            task("late", "2026-12-20", 1),
        ];
        sort(&mut tasks);
        let order: Vec<&str> = tasks.iter().map(|task| task.id.as_str()).collect();
        assert_eq!(order, ["late", "morning", "evening", "urgent", "low"]);
    }

    #[test]
    fn markdown_is_read_as_its_words() {
        assert_eq!(plain("Read [the paper](https://x.org/a) **today**"), "Read the paper today");
        assert_eq!(plain("fix [WIP] in `main` (now)"), "fix [WIP] in main (now)");
        assert_eq!(plain("[ ] [a](b"), "[ ] [a](b");
        assert_eq!(plain("راجع [النتائج](u)"), "راجع النتائج");
    }

    #[test]
    fn the_filter_is_asked_and_the_names_only_when_one_is_missing() {
        let found = json!({"results": [task("1", "2026-12-30", 1)], "next_cursor": null});
        let names = json!({"projects": [{"id": "p", "name": "Dev"}]});
        let api =
            FakeServer::start(vec![Reply::json(200, found.clone()), Reply::json(200, names), Reply::json(200, found)]);
        let mut source = source(api.address());
        let first = source.load(&HashMap::new()).unwrap();
        assert_eq!((first.tasks.len(), first.projects["p"].as_str()), (1, "Dev"));
        assert_eq!(source.load(&first.projects).unwrap(), first);
        let requests = api.requests();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[0].header("authorization"), Some("Bearer the token"));
    }

    #[test]
    fn offline_and_a_missing_secret_are_said() {
        let mut offline = source(FakeServer::closed_address());
        assert_eq!(offline.load(&HashMap::new()).unwrap_err(), "Can't reach Todoist (offline?)");
        let mut none = source(FakeServer::closed_address());
        none.secrets = Secrets::read_by(|name| Err(bitwarden::secrets::Problem::NoSecret(name.to_owned())));
        assert!(none.load(&HashMap::new()).unwrap_err().contains("No secret named \"token\""));
    }

    #[test]
    fn the_saved_copy_comes_back_and_a_broken_one_is_none() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rToday").join("tasks.json");
        let tasks =
            Tasks { tasks: vec![task("1", "2026-12-30", 4)], projects: HashMap::from([("p".into(), "Dev".into())]) };
        save(&path, &tasks).unwrap();
        assert_eq!(saved(&path), Some(tasks));
        fs::write(&path, "{").unwrap();
        assert_eq!(saved(&path), None);
    }
}
