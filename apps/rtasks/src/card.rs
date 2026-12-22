//! The card a task opens on to be changed: one row for each part of it, moved
//! through with the list's keys. Enter on a row types into it, or opens its
//! list, and each change is sent on its own as it is made. Pure: what each
//! row reads, what its list holds and which change a choice makes.

use chrono::NaiveDate;

use todoist::{Change, Task};

use crate::board::due_text;
use crate::dates;
use crate::line::Line;
use crate::names::{Names, fits};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Description,
    Date,
    Priority,
    Project,
    Labels,
    Person,
}

pub const FIELDS: [Field; 7] =
    [Field::Name, Field::Description, Field::Date, Field::Priority, Field::Project, Field::Labels, Field::Person];

impl Field {
    pub fn title(self) -> &'static str {
        match self {
            Field::Name => "Name",
            Field::Description => "Description",
            Field::Date => "Date",
            Field::Priority => "Priority",
            Field::Project => "Project",
            Field::Labels => "Labels",
            Field::Person => "Assigned to",
        }
    }

    /// What it reads for `task`; empty when it has none.
    pub fn value(self, task: &Task, names: &Names, today: NaiveDate) -> String {
        match self {
            Field::Name => task.content.clone(),
            Field::Description => task.description.clone(),
            Field::Date => {
                let day = |day: NaiveDate| day.format("%Y-%m-%d").to_string();
                let tomorrow = today.succ_opt().unwrap_or(today);
                task.due.as_ref().map(|due| due_text(due, &day(today), &day(tomorrow)).0).unwrap_or_default()
            }
            Field::Priority => priority_name(task.priority).to_owned(),
            Field::Project => {
                let project = names.project(&task.project_id);
                let section = project.and_then(|project| {
                    project.sections.iter().find(|section| Some(&section.id) == task.section_id.as_ref())
                });
                let parts = project.map(|p| p.name.as_str()).into_iter().chain(section.map(|s| s.name.as_str()));
                parts.collect::<Vec<_>>().join(" › ")
            }
            Field::Labels => task.labels.iter().map(|label| format!("@{label}")).collect::<Vec<_>>().join("  "),
            Field::Person => {
                let person = task.responsible_uid.as_deref().and_then(|id| names.person(id));
                person.map(|person| person.name.clone()).unwrap_or_default()
            }
        }
    }
}

fn priority_name(priority: u8) -> &'static str {
    match priority {
        4 => "p1",
        3 => "p2",
        2 => "p3",
        _ => "p4, none",
    }
}

/// A row of an open list and the change choosing it makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    pub detail: String,
    pub colour: Option<[u8; 3]>,
    pub indented: bool,
    /// It is what the task has now.
    pub has: bool,
    pub change: Option<Change>,
}

/// A row being typed into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editing {
    pub line: Line,
    /// The row chosen in its list.
    pub row: usize,
    /// What was in the line to start with.
    before: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub task: String,
    pub at: usize,
    pub editing: Option<Editing>,
}

/// What Enter on a row being typed into does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entered {
    /// Leaves the row, with a change if there is one.
    Done(Option<Change>),
    /// Makes the change and stays, to choose another: labels.
    More(Change),
    /// Stays, for this reason.
    Refused(&'static str),
}

impl Card {
    pub fn new(task: &str) -> Self {
        Self { task: task.to_owned(), at: 0, editing: None }
    }

    pub fn field(&self) -> Field {
        FIELDS[self.at]
    }

    pub fn step(&mut self, by: isize) {
        self.at = self.at.saturating_add_signed(by).min(FIELDS.len() - 1);
    }

    /// Starts typing into the row. Its list opens on what the task has now.
    pub fn edit(&mut self, task: &Task, names: &Names) {
        let line = match self.field() {
            Field::Name => Line::new(&task.content),
            Field::Description => Line::with_many_lines(&task.description),
            Field::Date => Line::new(task.due.as_ref().map_or("", |due| &due.string)),
            _ => Line::default(),
        };
        let before = line.text().to_owned();
        self.editing = Some(Editing { line, row: 0, before });
        if self.field() != Field::Labels {
            let row = self.choices(task, names).iter().position(|choice| choice.has).unwrap_or(0);
            self.editing.as_mut().expect("just opened").row = row;
        }
    }

    /// The list under the row being typed into, narrowed by what is typed.
    pub fn choices(&self, task: &Task, names: &Names) -> Vec<Choice> {
        let Some(editing) = &self.editing else { return Vec::new() };
        let typed = editing.line.text().trim();
        let row = |name: &str, has: bool, change: Change| Choice {
            name: name.to_owned(),
            detail: String::new(),
            colour: None,
            indented: false,
            has,
            change: Some(change),
        };
        let mut rows: Vec<(usize, Choice)> = Vec::new();
        match self.field() {
            Field::Name | Field::Description => {}
            // Until other words are typed, the days most often meant.
            Field::Date if typed.is_empty() || typed == editing.before.trim() => {
                // First, so Enter on a row only looked at changes nothing.
                if let Some(due) = task.due.as_ref().filter(|due| !due.string.is_empty()) {
                    let now = row(&due.string, true, Change::Due(Some(due.string.clone())));
                    rows.push((0, Choice { detail: "as it is now".into(), ..now }));
                }
                for (name, words) in [
                    ("Today", "today"),
                    ("Tomorrow", "tomorrow"),
                    ("This weekend", "this weekend"),
                    ("Next week", "next week"),
                ] {
                    rows.push((0, row(name, false, Change::Due(Some(words.to_owned())))));
                }
                if task.due.is_some() {
                    rows.push((0, row("No date", false, Change::Due(None))));
                }
            }
            Field::Date => {}
            Field::Priority => {
                for priority in [4, 3, 2, 1] {
                    let name = priority_name(priority);
                    let has = task.priority.max(1) == priority;
                    // `1` as well as `p1`.
                    if let Some(fit) = fits(name, typed) {
                        rows.push((fit, row(name, has, Change::Priority(priority))));
                    }
                }
            }
            Field::Project => {
                for project in &names.projects {
                    let here = task.project_id == project.id;
                    let place = |section: Option<String>| Change::Place { project: project.id.clone(), section };
                    let whole = fits(&project.name, typed);
                    if let Some(fit) = whole {
                        let has = here && task.section_id.is_none();
                        rows.push((fit, Choice { colour: project.colour, ..row(&project.name, has, place(None)) }));
                    }
                    for section in &project.sections {
                        let has = here && task.section_id.as_ref() == Some(&section.id);
                        let choice = row(&section.name, has, place(Some(section.id.clone())));
                        match (whole, fits(&section.name, typed)) {
                            (Some(fit), _) => rows.push((fit, Choice { indented: true, ..choice })),
                            (None, Some(fit)) => {
                                rows.push((3 + fit, Choice { detail: project.name.clone(), ..choice }));
                            }
                            (None, None) => {}
                        }
                    }
                }
            }
            Field::Labels => {
                let toggled = |name: &str| {
                    let mut labels = task.labels.clone();
                    match labels.iter().position(|label| label == name) {
                        Some(at) => _ = labels.remove(at),
                        None => labels.push(name.to_owned()),
                    }
                    Change::Labels(labels)
                };
                for label in &names.labels {
                    if let Some(fit) = fits(&label.name, typed) {
                        let has = task.labels.contains(&label.name);
                        rows.push((
                            fit,
                            Choice { colour: label.colour, ..row(&label.name, has, toggled(&label.name)) },
                        ));
                    }
                }
                let known = names.labels.iter().any(|label| label.name.to_lowercase() == typed.to_lowercase());
                if !typed.is_empty() && !known {
                    let has = task.labels.iter().any(|label| label == typed);
                    rows.push((9, Choice { detail: "new label".into(), ..row(typed, has, toggled(typed)) }));
                }
            }
            Field::Person => {
                let members = names.members(&task.project_id);
                if members.is_empty() {
                    let why = "Only a task in a shared project can be assigned";
                    rows.push((0, Choice { change: None, ..row(why, false, Change::Assignee(None)) }));
                } else if let Some(fit) = fits("Nobody", typed) {
                    rows.push((fit, row("Nobody", task.responsible_uid.is_none(), Change::Assignee(None))));
                }
                for person in members {
                    if let Some(fit) = fits(&person.name, typed) {
                        let has = task.responsible_uid.as_ref() == Some(&person.id);
                        rows.push((fit, row(&person.name, has, Change::Assignee(Some(person.id.clone())))));
                    }
                }
            }
        }
        rows.sort_by_key(|(fit, _)| *fit);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// Enter: what is typed in a row of words, or the row chosen in a list.
    /// `row` is one that was clicked.
    pub fn enter(&self, task: &Task, names: &Names, clicked: Option<usize>) -> Entered {
        let Some(editing) = &self.editing else { return Entered::Done(None) };
        let typed = editing.line.text().trim();
        let changed = typed != editing.before.trim();
        let choices = self.choices(task, names);
        match self.field() {
            Field::Name if typed.is_empty() => return Entered::Refused("A task needs a name"),
            Field::Name => return Entered::Done(changed.then(|| Change::Content(typed.to_owned()))),
            Field::Description => return Entered::Done(changed.then(|| Change::Description(typed.to_owned()))),
            // Emptied, it is to have no date.
            Field::Date if clicked.is_none() && changed && typed.is_empty() => {
                return Entered::Done(Some(Change::Due(None)));
            }
            Field::Date if clicked.is_none() && changed => {
                return Entered::Done(Some(Change::Due(Some(dates::in_todoists_words(typed)))));
            }
            _ => {}
        }
        let Some(choice) = choices.get(clicked.unwrap_or(editing.row)) else {
            return Entered::Refused("Nothing here has that name");
        };
        match (&choice.change, self.field()) {
            (None, _) => Entered::Done(None),
            (Some(change), Field::Labels) => Entered::More(change.clone()),
            (Some(_), _) if choice.has => Entered::Done(None),
            (Some(change), _) => Entered::Done(Some(change.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use todoist::Due;

    use super::*;
    use crate::names::tests::resources;

    fn names() -> Names {
        Names::of(&resources())
    }

    fn task() -> Task {
        Task {
            id: "1".into(),
            content: "Send draft".into(),
            project_id: "paper".into(),
            section_id: Some("methods".into()),
            labels: vec!["Review".into()],
            priority: 4,
            responsible_uid: Some("2".into()),
            due: Some(Due { date: "2026-12-22".into(), string: "22 Dec".into(), is_recurring: false }),
            ..Task::default()
        }
    }

    /// The card with `field` being typed into, holding `typed`.
    fn editing(field: Field, typed: Option<&str>) -> Card {
        let mut card = Card::new("1");
        card.at = FIELDS.iter().position(|one| *one == field).unwrap();
        card.edit(&task(), &names());
        if let Some(typed) = typed {
            let editing = card.editing.as_mut().unwrap();
            editing.line = Line::new(typed);
            editing.row = 0;
        }
        card
    }

    fn enter(field: Field, typed: Option<&str>) -> Entered {
        editing(field, typed).enter(&task(), &names(), None)
    }

    fn listed(field: Field, typed: Option<&str>) -> Vec<String> {
        editing(field, typed).choices(&task(), &names()).into_iter().map(|choice| choice.name).collect()
    }

    #[test]
    fn each_row_reads_what_the_task_has() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let values = FIELDS.map(|field| field.value(&task(), &names(), today));
        assert_eq!(values, ["Send draft", "", "Today", "p1", "Paper Two › The Methods", "@Review", "Ann Lee"]);
    }

    #[test]
    fn words_are_changed_only_if_they_differ_and_a_name_is_needed() {
        assert_eq!(enter(Field::Name, None), Entered::Done(None));
        assert_eq!(enter(Field::Name, Some("Send it ")), Entered::Done(Some(Change::Content("Send it".into()))));
        assert_eq!(enter(Field::Name, Some(" ")), Entered::Refused("A task needs a name"));
        assert_eq!(enter(Field::Description, Some("a\nb")), Entered::Done(Some(Change::Description("a\nb".into()))));
    }

    #[test]
    fn a_date_is_typed_or_chosen_and_emptied_is_taken_away() {
        assert_eq!(listed(Field::Date, None), ["22 Dec", "Today", "Tomorrow", "This weekend", "Next week", "No date"]);
        assert_eq!(enter(Field::Date, None), Entered::Done(None));
        assert!(listed(Field::Date, Some("every monday")).is_empty());
        let due = |words: &str| Entered::Done(Some(Change::Due(Some(words.into()))));
        assert_eq!(enter(Field::Date, Some("2moro 9am")), due("tomorrow 9am"));
        assert_eq!(enter(Field::Date, Some("")), Entered::Done(Some(Change::Due(None))));
        assert_eq!(editing(Field::Date, None).enter(&task(), &names(), Some(2)), due("tomorrow"));
    }

    #[test]
    fn a_list_opens_on_what_the_task_has_and_choosing_it_again_changes_nothing() {
        let card = editing(Field::Project, None);
        let choices = card.choices(&task(), &names());
        assert_eq!(choices[card.editing.as_ref().unwrap().row].name, "The Methods");
        assert_eq!(card.enter(&task(), &names(), None), Entered::Done(None));
        let place = |project: &str, section: Option<&str>| {
            Entered::Done(Some(Change::Place { project: project.into(), section: section.map(Into::into) }))
        };
        assert_eq!(enter(Field::Project, Some("bills")), place("home", Some("bills")));
        assert_eq!(enter(Field::Project, Some("inb")), place("in", None));
        assert_eq!(enter(Field::Project, Some("nowhere")), Entered::Refused("Nothing here has that name"));
        assert_eq!(enter(Field::Priority, Some("2")), Entered::Done(Some(Change::Priority(3))));
    }

    #[test]
    fn labels_are_added_and_removed_without_leaving_the_list() {
        let labels = |names: &[&str]| Entered::More(Change::Labels(names.iter().map(|name| (*name).into()).collect()));
        assert_eq!(enter(Field::Labels, None), labels(&[]));
        assert_eq!(enter(Field::Labels, Some("read")), labels(&["Review", "Read later"]));
        assert_eq!(enter(Field::Labels, Some("Fun")), labels(&["Review", "Fun"]));
    }

    #[test]
    fn only_a_shared_projects_task_can_be_assigned() {
        assert_eq!(listed(Field::Person, None), ["Nobody", "Ann Lee", "Zed Moss"]);
        assert_eq!(enter(Field::Person, Some("zed")), Entered::Done(Some(Change::Assignee(Some("1".into())))));
        let own = Task { project_id: "home".into(), ..task() };
        let mut card = Card::new("1");
        card.at = 6;
        card.edit(&own, &names());
        assert_eq!(card.choices(&own, &names()).len(), 1);
        assert_eq!(card.enter(&own, &names(), None), Entered::Done(None));
    }
}
