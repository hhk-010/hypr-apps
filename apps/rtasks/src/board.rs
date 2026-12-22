//! What the window shows, worked out from Todoist's data and nothing else, so
//! it can be tested without a window or a network: the lists down the side
//! (Inbox, projects, labels, filters), the tasks each holds in Todoist's own
//! order, search, and how a task's place and due date read.

use std::collections::{HashMap, HashSet};

use chrono::TimeZone;

use crate::names::Names;
use todoist::{Due, Resources, Task};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Inbox,
    Project,
    Label,
    Filter,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListKey {
    pub kind: Kind,
    /// A project's or filter's id, or a label's name, which is what tasks carry.
    pub id: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct List {
    pub key: ListKey,
    pub name: String,
    /// Todoist's colour, as red, green and blue.
    pub colour: Option<[u8; 3]>,
    /// A filter's query.
    pub query: Option<String>,
}

/// A filter's tasks come from their own call, which may fail on its own.
#[derive(Debug, Clone, PartialEq)]
pub enum FilterTasks {
    Loading,
    Found(Vec<Task>),
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub struct Board {
    pub lists: Vec<List>,
    /// Every label's name, in Todoist's order: what `t` and a number toggle.
    pub labels: Vec<String>,
    /// What a task can be given by name.
    pub names: Names,
    projects: HashMap<String, String>,
    /// A section's name and its place among its project's sections.
    sections: HashMap<String, (String, i64)>,
    /// Every active task; `None` until they have loaded.
    tasks: Option<Vec<Task>>,
    /// Where each task is in `tasks`, so a row finds its parent without a search.
    task_at: HashMap<String, usize>,
    filters: HashMap<String, FilterTasks>,
}

impl Board {
    /// The lists from the sync call: the Inbox, the projects (but those in
    /// `hidden`, by id), the labels, then the filters, personal before shared.
    /// Tasks and filter results already on `self` stay until new ones arrive.
    pub fn take_resources(&mut self, resources: Resources, hidden: &[String]) {
        self.names = Names::of(&resources);
        let mut projects: Vec<_> = resources.projects.into_iter().filter(|p| !p.is_deleted && !p.is_archived).collect();
        projects.sort_by(|a, b| a.order.compare(&b.order));
        let mut labels: Vec<_> = resources.labels.into_iter().filter(|label| !label.is_deleted).collect();
        labels.sort_by(|a, b| a.order.compare(&b.order));
        let live = |mut filters: Vec<todoist::Filter>| {
            filters.retain(|filter| !filter.is_deleted);
            filters.sort_by(|a, b| a.order.compare(&b.order));
            filters
        };
        let filters = live(resources.filters).into_iter().chain(live(resources.workspace_filters));

        self.projects = projects.iter().map(|project| (project.id.clone(), project.name.clone())).collect();
        self.sections = resources
            .sections
            .into_iter()
            .filter(|section| !section.is_deleted && !section.is_archived)
            .map(|section| (section.id, (section.name, section.section_order)))
            .collect();
        self.labels = labels.iter().map(|label| label.name.clone()).collect();

        let list = |kind, id: &str, name: &str, colour: &str| List {
            key: ListKey { kind, id: id.to_owned() },
            name: name.to_owned(),
            colour: colour_of(colour),
            query: None,
        };
        let mut lists = Vec::new();
        lists.extend(projects.iter().filter(|p| p.inbox_project).map(|p| list(Kind::Inbox, &p.id, "Inbox", "")));
        lists.extend(
            projects
                .iter()
                .filter(|p| !p.inbox_project && !hidden.contains(&p.id))
                .map(|p| list(Kind::Project, &p.id, &p.name, &p.color)),
        );
        lists.extend(labels.iter().map(|label| list(Kind::Label, &label.name, &label.name, &label.color)));
        for filter in filters {
            self.filters.entry(filter.id.clone()).or_insert(FilterTasks::Loading);
            lists.push(List {
                query: Some(filter.query.clone()),
                ..list(Kind::Filter, &filter.id, &filter.name, &filter.color)
            });
        }
        self.lists = lists;
    }

    pub fn take_tasks(&mut self, tasks: Vec<Task>) {
        self.task_at = tasks.iter().enumerate().map(|(at, task)| (task.id.clone(), at)).collect();
        self.tasks = Some(tasks);
    }

    pub fn take_filter(&mut self, id: &str, found: FilterTasks) {
        self.filters.insert(id.to_owned(), found);
    }

    /// Shows the task as `changed` at once, wherever it shows, before Todoist
    /// has been told; the next load brings Todoist's own answer.
    pub fn set_task(&mut self, changed: &Task) {
        let filtered = self.filters.values_mut().filter_map(|found| match found {
            FilterTasks::Found(tasks) => Some(tasks),
            _ => None,
        });
        for tasks in self.tasks.iter_mut().chain(filtered) {
            for task in tasks.iter_mut().filter(|task| task.id == changed.id) {
                *task = changed.clone();
            }
        }
    }

    /// The project list task `id` is in, once the tasks have loaded and if
    /// its project is one of the lists shown.
    pub fn list_of_task(&self, id: &str) -> Option<ListKey> {
        let task = self.task(id)?;
        let project =
            |list: &&List| matches!(list.key.kind, Kind::Inbox | Kind::Project) && list.key.id == task.project_id;
        self.lists.iter().find(project).map(|list| list.key.clone())
    }

    pub fn list(&self, key: &ListKey) -> Option<&List> {
        self.lists.iter().find(|list| &list.key == key)
    }

    /// The tasks `list` holds, in the order Todoist shows them; `None` while
    /// they load. A filter that failed gives its reason.
    pub fn tasks_of(&self, list: &List) -> Result<Option<Vec<&Task>>, String> {
        if list.key.kind == Kind::Filter {
            return match self.filters.get(&list.key.id) {
                None | Some(FilterTasks::Loading) => Ok(None),
                Some(FilterTasks::Failed(why)) => Err(why.clone()),
                Some(FilterTasks::Found(tasks)) => Ok(Some(tasks.iter().collect())),
            };
        }
        let Some(tasks) = &self.tasks else { return Ok(None) };
        Ok(Some(match list.key.kind {
            Kind::Label => tasks.iter().filter(|task| task.labels.contains(&list.key.id)).collect(),
            _ => self.nested(tasks.iter().filter(|task| task.project_id == list.key.id).collect()),
        }))
    }

    /// How many of `list`'s tasks pass `counted`, as `tasks_of` would give
    /// them but without putting them in order, which the side's counts on
    /// every frame have no use for.
    pub fn count_of(&self, list: &List, counted: impl Fn(&Task) -> bool) -> Result<Option<usize>, String> {
        if list.key.kind == Kind::Filter {
            return self
                .tasks_of(list)
                .map(|tasks| tasks.map(|tasks| tasks.into_iter().filter(|t| counted(t)).count()));
        }
        let Some(tasks) = &self.tasks else { return Ok(None) };
        let held = |task: &&Task| match list.key.kind {
            Kind::Label => task.labels.contains(&list.key.id),
            _ => task.project_id == list.key.id,
        };
        Ok(Some(tasks.iter().filter(held).filter(|task| counted(task)).count()))
    }

    /// A project's tasks by section (those in none first), then by their order
    /// in it, each subtask right under its parent.
    fn nested<'a>(&self, tasks: Vec<&'a Task>) -> Vec<&'a Task> {
        let ids: HashSet<&str> = tasks.iter().map(|task| task.id.as_str()).collect();
        let mut children: HashMap<&str, Vec<&Task>> = HashMap::new();
        let mut top = Vec::new();
        for task in tasks {
            match task.parent_id.as_deref() {
                Some(parent) if ids.contains(&parent) => children.entry(parent).or_default().push(task),
                _ => top.push(task),
            }
        }
        let mut out = Vec::new();
        self.add_in_order(top, &mut children, &mut out);
        out
    }

    fn add_in_order<'a>(
        &self,
        mut tasks: Vec<&'a Task>,
        children: &mut HashMap<&str, Vec<&'a Task>>,
        out: &mut Vec<&'a Task>,
    ) {
        let section_place =
            |task: &Task| task.section_id.as_ref().and_then(|id| self.sections.get(id)).map_or(-1, |s| s.1);
        tasks.sort_by(|a, b| (section_place(a), a.child_order, &a.id).cmp(&(section_place(b), b.child_order, &b.id)));
        for task in tasks {
            out.push(task);
            if let Some(below) = children.remove(task.id.as_str()) {
                self.add_in_order(below, children, out);
            }
        }
    }

    /// Every task whose name, description, project, section or labels hold
    /// each word of `query`, in any case.
    pub fn search(&self, query: &str) -> Vec<&Task> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let Some(tasks) = &self.tasks else { return Vec::new() };
        tasks
            .iter()
            .filter(|task| {
                let haystack = self.haystack(task);
                words.iter().all(|word| haystack.contains(word.as_str()))
            })
            .collect()
    }

    fn haystack(&self, task: &Task) -> String {
        let mut parts = vec![task.content.as_str(), task.description.as_str()];
        parts.extend(self.projects.get(&task.project_id).map(String::as_str));
        parts.extend(self.section_name(task));
        parts.extend(task.labels.iter().map(String::as_str));
        parts.join(" ").to_lowercase()
    }

    fn section_name(&self, task: &Task) -> Option<&str> {
        task.section_id.as_ref().and_then(|id| self.sections.get(id)).map(|section| section.0.as_str())
    }

    /// Where a task sits: `Project › Section › Parent`. In a project's own list
    /// the project goes without saying and the parent is the row above.
    pub fn place(&self, task: &Task, in_own_project: bool) -> String {
        let mut parts = Vec::new();
        if !in_own_project {
            parts.extend(self.projects.get(&task.project_id).map(String::as_str));
        }
        parts.extend(self.section_name(task));
        if !in_own_project && let Some(parent) = task.parent_id.as_ref().and_then(|id| self.task(id)) {
            parts.push(parent.content.as_str());
        }
        parts.join(" › ")
    }

    /// A task by its id. A filter shared in a team may hold one that is not
    /// among this account's own.
    pub fn task(&self, id: &str) -> Option<&Task> {
        let own = self.task_at.get(id).and_then(|at| self.tasks.as_ref()?.get(*at));
        own.or_else(|| {
            self.filters.values().find_map(|found| match found {
                FilterTasks::Found(tasks) => tasks.iter().find(|task| task.id == id),
                _ => None,
            })
        })
    }
}

/// How a due date reads: "Today" or "Tomorrow" with its time if it has one,
/// otherwise Todoist's own words; ↻ when it repeats. The flag says overdue.
/// `today` and `tomorrow` are `YYYY-MM-DD` in local time.
pub fn due_text(due: &Due, today: &str, tomorrow: &str) -> (String, bool) {
    due_text_in(due, today, tomorrow, &chrono::Local)
}

/// `due_text` with the clock in `zone`, which decides the day and time of a
/// task given a time zone of its own (`Due::in_zone`). A date Todoist wrote
/// in some other form is shown as it came.
fn due_text_in(due: &Due, today: &str, tomorrow: &str, zone: &impl TimeZone) -> (String, bool) {
    let here = due.in_zone(zone);
    let day = here.map_or_else(|| due.date.clone(), |(day, _)| day.format("%Y-%m-%d").to_string());
    let day = day.as_str();
    let mut text = if day == today || day == tomorrow {
        let mut word = if day == today { "Today" } else { "Tomorrow" }.to_owned();
        if let Some(time) = here.and_then(|(_, time)| time) {
            word.push(' ');
            word.push_str(&time.format("%H:%M").to_string());
        }
        word
    } else if due.string.is_empty() {
        day.to_owned()
    } else {
        due.string.clone()
    };
    if due.is_recurring {
        text.push_str(" ↻");
    }
    (text, !day.is_empty() && day < today)
}

/// Todoist's colour names as red, green and blue.
pub fn colour_of(name: &str) -> Option<[u8; 3]> {
    let hex: u32 = match name {
        "berry_red" => 0xb8256f,
        "red" => 0xdb4035,
        "orange" => 0xff9933,
        "yellow" => 0xfad000,
        "olive_green" => 0xafb83b,
        "lime_green" => 0x7ecc49,
        "green" => 0x299438,
        "mint_green" => 0x6accbc,
        "teal" => 0x158fad,
        "sky_blue" => 0x14aaf5,
        "light_blue" => 0x96c3eb,
        "blue" => 0x4073ff,
        "grape" => 0x884dff,
        "violet" => 0xaf38eb,
        "lavender" => 0xeb96eb,
        "magenta" => 0xe05194,
        "salmon" => 0xff8d85,
        "charcoal" => 0x808080,
        "grey" => 0xb8b8b8,
        "taupe" => 0xccac93,
        _ => return None,
    };
    Some([(hex >> 16) as u8, (hex >> 8) as u8, hex as u8])
}

#[cfg(test)]
pub mod tests {
    use super::*;

    use todoist::{Filter, Label, Order, Project, Section};

    pub fn task(id: &str, project: &str) -> Task {
        Task {
            id: id.into(),
            content: format!("Task {id}"),
            project_id: project.into(),
            priority: 1,
            ..Task::default()
        }
    }

    fn ordered(number: i64) -> Order {
        Order { child_order: Some(number), ..Order::default() }
    }

    pub fn resources() -> Resources {
        let project = |id: &str, name: &str, place, inbox| Project {
            id: id.into(),
            name: name.into(),
            color: "red".into(),
            inbox_project: inbox,
            order: ordered(place),
            ..Project::default()
        };
        Resources {
            projects: vec![
                project("dev", "Dev", 2, false),
                project("in", "Inbox", 0, true),
                project("hc", "HealthConnect", 1, false),
                Project { is_archived: true, ..project("old", "Old", 3, false) },
                project("jmr", "JMR", 4, false),
            ],
            sections: vec![
                Section { id: "s2".into(), name: "Later".into(), section_order: 2, ..Section::default() },
                Section { id: "s1".into(), name: "Now".into(), section_order: 1, ..Section::default() },
            ],
            labels: vec![
                Label { id: "1".into(), name: "Completed".into(), order: ordered(2), ..Label::default() },
                Label { id: "2".into(), name: "Review".into(), order: ordered(1), ..Label::default() },
            ],
            filters: vec![Filter { id: "f".into(), name: "Today".into(), query: "today".into(), ..Filter::default() }],
            workspace_filters: vec![Filter { id: "w".into(), name: "Team".into(), ..Filter::default() }],
            ..Resources::default()
        }
    }

    fn board() -> Board {
        let mut board = Board::default();
        board.take_resources(resources(), &["jmr".to_owned()]);
        board
    }

    fn names(board: &Board) -> Vec<&str> {
        board.lists.iter().map(|list| list.name.as_str()).collect()
    }

    fn ids(tasks: &[&Task]) -> Vec<String> {
        tasks.iter().map(|task| task.id.clone()).collect()
    }

    #[test]
    fn a_task_is_found_in_its_projects_list_unless_the_project_is_hidden() {
        let mut board = board();
        assert_eq!(board.list_of_task("1"), None, "no tasks yet");
        board.take_tasks(vec![task("1", "dev"), task("2", "in"), task("3", "jmr")]);
        assert_eq!(board.list_of_task("1"), Some(ListKey { kind: Kind::Project, id: "dev".into() }));
        assert_eq!(board.list_of_task("2"), Some(ListKey { kind: Kind::Inbox, id: "in".into() }));
        assert_eq!(board.list_of_task("3"), None);
        assert_eq!(board.list_of_task("9"), None);
    }

    #[test]
    fn the_inbox_comes_first_then_projects_labels_and_filters_in_todoists_order() {
        assert_eq!(names(&board()), ["Inbox", "HealthConnect", "Dev", "Review", "Completed", "Today", "Team"]);
    }

    #[test]
    fn hidden_and_archived_projects_are_left_out_of_the_lists() {
        let board = board();
        assert!(!names(&board).contains(&"JMR"));
        assert!(!names(&board).contains(&"Old"));
    }

    #[test]
    fn a_projects_tasks_go_by_section_then_order_with_subtasks_under_their_parent() {
        let mut board = board();
        let mut tasks = vec![
            Task { section_id: Some("s2".into()), child_order: 1, ..task("later", "dev") },
            Task { section_id: Some("s1".into()), child_order: 2, ..task("now-2", "dev") },
            Task { section_id: Some("s1".into()), child_order: 1, ..task("now-1", "dev") },
            Task { child_order: 5, ..task("loose", "dev") },
            Task { parent_id: Some("now-1".into()), child_order: 1, ..task("sub", "dev") },
            task("elsewhere", "hc"),
        ];
        tasks.rotate_left(2);
        board.take_tasks(tasks);
        let dev = board.list(&ListKey { kind: Kind::Project, id: "dev".into() }).unwrap();
        let shown = board.tasks_of(dev).unwrap().unwrap();
        assert_eq!(ids(&shown), ["loose", "now-1", "sub", "now-2", "later"]);
    }

    #[test]
    fn a_label_holds_every_task_that_carries_it() {
        let mut board = board();
        board.take_tasks(vec![
            Task { labels: vec!["Review".into()], ..task("1", "dev") },
            task("2", "dev"),
            Task { labels: vec!["Review".into(), "Completed".into()], ..task("3", "hc") },
        ]);
        let review = board.list(&ListKey { kind: Kind::Label, id: "Review".into() }).unwrap();
        assert_eq!(ids(&board.tasks_of(review).unwrap().unwrap()), ["1", "3"]);
    }

    #[test]
    fn a_filter_is_loading_until_its_own_answer_comes() {
        let mut board = board();
        let today = board.list(&ListKey { kind: Kind::Filter, id: "f".into() }).unwrap().clone();
        assert_eq!(board.tasks_of(&today), Ok(None));
        board.take_filter("f", FilterTasks::Found(vec![task("9", "dev")]));
        assert_eq!(ids(&board.tasks_of(&today).unwrap().unwrap()), ["9"]);
        board.take_filter("f", FilterTasks::Failed("bad query".into()));
        assert_eq!(board.tasks_of(&today), Err("bad query".into()));
    }

    #[test]
    fn a_new_sync_keeps_the_last_filter_results_on_screen() {
        let mut board = board();
        board.take_filter("f", FilterTasks::Found(vec![task("9", "dev")]));
        board.take_resources(resources(), &[]);
        let today = board.list(&ListKey { kind: Kind::Filter, id: "f".into() }).unwrap().clone();
        assert_eq!(board.tasks_of(&today).unwrap().unwrap().len(), 1);
    }

    #[test]
    fn a_changed_task_shows_at_once_in_labels_and_filters() {
        let mut board = board();
        board.take_tasks(vec![task("1", "dev")]);
        board.take_filter("f", FilterTasks::Found(vec![task("1", "dev")]));
        board.set_task(&Task { labels: vec!["Review".to_owned()], ..task("1", "dev") });
        let review = board.list(&ListKey { kind: Kind::Label, id: "Review".into() }).unwrap();
        assert_eq!(ids(&board.tasks_of(review).unwrap().unwrap()), ["1"]);
        let today = board.list(&ListKey { kind: Kind::Filter, id: "f".into() }).unwrap();
        assert_eq!(board.tasks_of(today).unwrap().unwrap()[0].labels, ["Review"]);
    }

    #[test]
    fn search_finds_every_word_in_any_field_and_any_case() {
        let mut board = board();
        board.take_tasks(vec![
            Task { content: "Write the methods".into(), section_id: Some("s1".into()), ..task("1", "hc") },
            Task { content: "Write tests".into(), labels: vec!["Review".into()], ..task("2", "dev") },
            Task { content: "Call".into(), description: "about the write-up".into(), ..task("3", "dev") },
        ]);
        assert_eq!(ids(&board.search("write")), ["1", "2", "3"]);
        assert_eq!(ids(&board.search("WRITE healthconnect now")), ["1"]);
        assert_eq!(ids(&board.search("write review")), ["2"]);
        assert!(board.search("nothing").is_empty());
    }

    #[test]
    fn a_tasks_place_names_project_section_and_parent_outside_its_project() {
        let mut board = board();
        let parent = Task { content: "Chapter 2".into(), ..task("p", "hc") };
        let child = Task { section_id: Some("s1".into()), parent_id: Some("p".into()), ..task("c", "hc") };
        board.take_tasks(vec![parent, child.clone()]);
        assert_eq!(board.place(&child, false), "HealthConnect › Now › Chapter 2");
        assert_eq!(board.place(&child, true), "Now");
    }

    #[test]
    fn due_dates_read_as_today_or_tomorrow_with_the_time() {
        let due = |date: &str, string: &str, recurring| Due {
            date: date.into(),
            string: string.into(),
            is_recurring: recurring,
        };
        let (today, tomorrow) = ("2026-12-21", "2026-12-22");
        assert_eq!(due_text(&due("2026-12-21", "today", false), today, tomorrow), ("Today".into(), false));
        assert_eq!(
            due_text(&due("2026-12-22T17:30:00", "x", false), today, tomorrow),
            ("Tomorrow 17:30".into(), false)
        );
        assert_eq!(
            due_text(&due("2026-12-28", "every monday", true), today, tomorrow),
            ("every monday ↻".into(), false)
        );
        assert_eq!(due_text(&due("2026-12-01", "", false), today, tomorrow), ("2026-12-01".into(), true));
    }

    #[test]
    fn a_due_time_in_utc_reads_in_local_time() {
        let due = Due { date: "2026-12-22T21:30:00Z".into(), string: "23 Dec 00:30".into(), is_recurring: false };
        let three_east = chrono::FixedOffset::east_opt(3 * 3600).unwrap();
        assert_eq!(
            due_text_in(&due, "2026-12-22", "2026-12-23", &three_east),
            ("Tomorrow 00:30".into(), false),
            "past midnight there, so not today"
        );
        let early = Due { date: "2026-12-22T01:00:00.000000Z".into(), string: "21 Dec 20:00".into(), ..due };
        let five_west = chrono::FixedOffset::west_opt(5 * 3600).unwrap();
        assert_eq!(
            due_text_in(&early, "2026-12-22", "2026-12-23", &five_west),
            ("21 Dec 20:00".into(), true),
            "still yesterday there, so overdue"
        );
    }

    #[test]
    fn todoists_colour_names_become_colours() {
        assert_eq!(colour_of("red"), Some([0xdb, 0x40, 0x35]));
        assert_eq!(colour_of("charcoal"), Some([0x80, 0x80, 0x80]));
        assert_eq!(colour_of("plaid"), None);
    }
}
