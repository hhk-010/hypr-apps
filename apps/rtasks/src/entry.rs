//! A new task as it is typed, in the words of Todoist's Quick Add: which
//! words are its project, section, labels, person, priority and date, so they
//! can be highlighted and sent as such, and the list that `#`, `/`, `@` and
//! `+` open to choose from. Pure: the window draws what this says.
//!
//! A task goes to Todoist with the ids of what was found here, not its names:
//! Quick Add leaves unclear how a name with a space in it is written, and
//! every person's has one. What Quick Add knows and this does not (a holiday, a
//! `{deadline}`, a `!reminder`) still goes to it as typed; see `sending`.

use std::ops::Range;

use todoist::NewTask;

use crate::dates;
use crate::line::Line;
use crate::names::{Names, Person, Project, Section, fits};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Project,
    Section,
    Label,
    Person,
    /// As `Task::priority`: 4 is p1.
    Priority(u8),
    Date,
    Description,
}

/// The words understood, and what they mean.
#[derive(Debug, Default)]
pub struct Reading<'a> {
    /// In order, never overlapping.
    pub parts: Vec<(Range<usize>, Part)>,
    pub project: Option<&'a Project>,
    pub section: Option<&'a Section>,
    pub person: Option<&'a Person>,
    pub labels: Vec<String>,
    pub priority: u8,
    pub date: Option<String>,
    pub description: String,
    /// What is left: the task's name.
    pub title: String,
}

/// How a task is sent to Todoist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sending {
    Parts(NewTask),
    /// As typed, for Quick Add to read.
    Words(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    /// Said dimmer after the name.
    pub detail: String,
    pub colour: Option<[u8; 3]>,
    pub indented: bool,
    /// What it puts in the line; `None` for a row that only explains.
    pub insert: Option<String>,
}

/// The list open under the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choosing {
    /// From the sign that opened it to the cursor.
    pub typed: Range<usize>,
    pub rows: Vec<Choice>,
    /// What is typed is already a whole name, so Enter need not choose it.
    pub complete: bool,
}

/// The line and what was decided about it with a key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub line: Line,
    /// Dates to be read as plain words, as in "Write the monthly report".
    plain: Vec<String>,
    /// Where the sign of a list closed with Escape is.
    closed: Option<usize>,
    /// The row chosen in the open list.
    pub row: usize,
}

impl Entry {
    /// Back to the first row after the text changed, and no list kept closed
    /// once its sign is gone.
    pub fn changed(&mut self) {
        self.row = 0;
        if self.closed.is_some_and(|at| !self.line.text()[at.min(self.line.text().len())..].starts_with(SIGNS)) {
            self.closed = None;
        }
    }

    pub fn reading<'a>(&self, names: &'a Names) -> Reading<'a> {
        read(self.line.text(), names, &self.plain)
    }

    pub fn choosing(&self, names: &Names) -> Option<Choosing> {
        choosing(self.line.text(), self.line.cursor(), names).filter(|list| self.closed != Some(list.typed.start))
    }

    /// Escape on an open list: only the list goes.
    pub fn close_list(&mut self, list: &Choosing) {
        self.closed = Some(list.typed.start);
    }

    /// Puts row `row` of `list` in the line. A task has one project and one
    /// person, so the one named before goes.
    pub fn choose(&mut self, list: &Choosing, row: usize, names: &Names) {
        let Some(insert) = list.rows.get(row).and_then(|choice| choice.insert.clone()) else { return };
        let text = self.line.text();
        let sign = text[list.typed.start..].chars().next();
        let replaced = |part: Part| match sign {
            Some('#') => matches!(part, Part::Project | Part::Section),
            Some('/') => part == Part::Section,
            Some('+') => part == Part::Person,
            _ => false,
        };
        // The rest of a word the cursor is inside goes with what was typed.
        let word = text[list.typed.end..].find(char::is_whitespace).map_or(text.len(), |at| list.typed.end + at);
        let parts = self.reading(names).parts;
        let known = parts.iter().find(|(range, _)| range.start == list.typed.start).map_or(0, |(range, _)| range.end);
        let word = word.max(known);
        let mut old: Vec<Range<usize>> = parts
            .into_iter()
            .filter(|(range, part)| replaced(*part) && (range.end <= list.typed.start || range.start >= word))
            .map(|(range, _)| range)
            .collect();
        old.push(list.typed.start..word);
        old.sort_by_key(|range| range.start);
        let mut cursor = 0;
        for range in old.into_iter().rev() {
            let chosen = range.start == list.typed.start;
            let text = self.line.text();
            let mut end = range.end;
            if text[end..].starts_with(' ') {
                end += 1;
            }
            let with = if chosen { format!("{insert} ") } else { String::new() };
            let removed = end - range.start;
            self.line.replace(range.start..end, &with);
            cursor =
                if chosen { range.start + with.len() } else { cursor - if range.start < cursor { removed } else { 0 } };
        }
        self.line.replace(cursor..cursor, "");
        self.closed = None;
        self.changed();
    }

    /// Makes the date plain words, or every date a date again when there is
    /// none left to change.
    pub fn toggle_date(&mut self, names: &Names) {
        let reading = self.reading(names);
        let date = reading.parts.iter().find(|(_, part)| *part == Part::Date);
        match date {
            Some((range, _)) => self.plain.push(self.line.text()[range.clone()].to_owned()),
            None => self.plain.clear(),
        }
    }

    /// How to send the task, or `None` while it has no name.
    pub fn sending(&self, names: &Names) -> Option<Sending> {
        let reading = self.reading(names);
        if reading.title.is_empty() {
            return None;
        }
        let text = self.line.text();
        // Quick Add reads a name up to the first space.
        let one_word = |part: &(Range<usize>, Part)| match part.1 {
            Part::Person => false,
            Part::Project | Part::Section | Part::Label => !text[part.0.clone()].contains(char::is_whitespace),
            _ => true,
        };
        let more_for_todoist = reading.date.is_none() || has_more_for_todoist(&reading.title);
        if self.plain.is_empty() && more_for_todoist && reading.parts.iter().all(one_word) {
            return Some(Sending::Words(text.trim().to_owned()));
        }
        Some(Sending::Parts(NewTask {
            content: reading.title,
            description: reading.description,
            project_id: reading.project.map(|project| project.id.clone()),
            section_id: reading.section.map(|section| section.id.clone()),
            labels: reading.labels,
            priority: reading.priority,
            assignee_id: reading.person.map(|person| person.id.clone()),
            due: reading.date.as_deref().map(dates::in_todoists_words),
        }))
    }
}

/// What opens a list.
const SIGNS: [char; 4] = ['#', '/', '@', '+'];

/// A deadline, a reminder or how long it takes: Quick Add's, not read here.
fn has_more_for_todoist(title: &str) -> bool {
    let words: Vec<&str> = title.split_whitespace().collect();
    let digit = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
    title.contains('{') && title.contains('}')
        || words.iter().any(|word| word.strip_prefix('!').is_some_and(digit))
        || words.windows(2).any(|pair| pair[0] == "for" && digit(pair[1]))
}

/// The places a word starts.
fn starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    let mut after_space = true;
    text.char_indices().filter_map(move |(at, character)| {
        let start = after_space && !character.is_whitespace();
        after_space = character.is_whitespace();
        start.then_some(at)
    })
}

/// How many bytes of `text` the name takes up from its start, in any case, if
/// the name ends where a word does.
fn takes(text: &str, name: &str) -> Option<usize> {
    let mut rest = text.chars();
    for wanted in name.chars() {
        let same = rest.next().is_some_and(|c| c == wanted || c.to_lowercase().eq(wanted.to_lowercase()));
        if !same {
            return None;
        }
    }
    let after = rest.as_str();
    let ends = !after.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-'));
    (ends && !name.is_empty()).then_some(text.len() - after.len())
}

/// The longest of the names `text` starts with, so "Home Office" is not "Home".
fn longest<'a, T>(text: &str, all: impl IntoIterator<Item = &'a T>, name: fn(&T) -> &str) -> Option<(usize, &'a T)> {
    let mut best: Option<(usize, &T)> = None;
    for one in all {
        if let Some(length) = takes(text, name(one))
            && best.is_none_or(|(longest, _)| length > longest)
        {
            best = Some((length, one));
        }
    }
    best
}

fn read<'a>(text: &str, names: &'a Names, plain: &[String]) -> Reading<'a> {
    let mut reading = Reading::default();
    let mut parts: Vec<(Range<usize>, Part)> = Vec::new();
    // The description is everything after `//`, whatever it holds.
    let described = starts(text).find(|at| text[*at..].starts_with("//") && !text[at + 2..].starts_with('/'));
    let end = described.unwrap_or(text.len());
    if let Some(at) = described {
        reading.description = text[at + 2..].trim().to_owned();
        parts.push((at..text.len(), Part::Description));
    }
    let typed = &text[..end];

    // The last one named is the one meant, as with the date.
    for at in starts(typed) {
        let Some(rest) = typed[at..].strip_prefix('#') else { continue };
        if let Some((length, project)) = longest(rest, &names.projects, |project| &project.name) {
            parts.retain(|(_, part)| *part != Part::Project);
            parts.push((at..at + 1 + length, Part::Project));
            reading.project = Some(project);
        }
    }
    // A task with no project goes to the Inbox, whose sections these then are.
    let place = reading.project.or_else(|| names.projects.iter().find(|project| project.inbox));
    // `#Work/Admin` as well as `#Work /Admin`.
    let joined = parts.iter().filter(|(_, part)| *part == Part::Project).map(|(range, _)| range.end).next();
    let mut signs: Vec<usize> = starts(typed).chain(joined).collect();
    signs.sort_unstable();
    for at in signs {
        if parts.iter().any(|(range, _)| range.contains(&at)) {
            continue;
        }
        let rest = &typed[at..];
        if let Some(rest) = rest.strip_prefix('/') {
            let sections = place.into_iter().flat_map(|project| &project.sections);
            if let Some((length, section)) = longest(rest, sections, |section| &section.name) {
                parts.retain(|(_, part)| *part != Part::Section);
                parts.push((at..at + 1 + length, Part::Section));
                reading.section = Some(section);
            }
        } else if let Some(rest) = rest.strip_prefix('@') {
            // A label nobody has yet is made by Todoist with the task.
            let known = longest(rest, &names.labels, |label| &label.name).map(|(length, label)| (length, &*label.name));
            let new = rest.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-'))).unwrap_or(rest.len());
            let new = (new > 0).then(|| (new, &rest[..new]));
            if let Some((length, name)) = known.or(new) {
                parts.push((at..at + 1 + length, Part::Label));
                if !reading.labels.iter().any(|label| label == name) {
                    reading.labels.push(name.to_owned());
                }
            }
        } else if let Some(rest) = rest.strip_prefix('+') {
            let members = place.map(|project| names.members(&project.id)).unwrap_or_default();
            if let Some((length, person)) = longest(rest, members, |person| &person.name) {
                parts.retain(|(_, part)| *part != Part::Person);
                parts.push((at..at + 1 + length, Part::Person));
                reading.person = Some(person);
            }
        } else {
            let word = rest.split(char::is_whitespace).next().unwrap_or_default();
            let priority = match word {
                "p1" | "P1" => 4,
                "p2" | "P2" => 3,
                "p3" | "P3" => 2,
                "p4" | "P4" => 1,
                _ => continue,
            };
            parts.retain(|(_, part)| !matches!(part, Part::Priority(_)));
            parts.push((at..at + word.len(), Part::Priority(priority)));
            reading.priority = priority;
        }
    }

    // The date is looked for between them, so a project called "Friday" is none.
    parts.sort_by_key(|(range, _)| range.start);
    let mut from = 0;
    let mut date = None;
    for stop in parts.iter().map(|(range, _)| range.clone()).chain(std::iter::once(end..end)) {
        if from < stop.start {
            let found = dates::find(&text[from..stop.start], |phrase| plain.iter().any(|words| words == phrase));
            date = found.map(|range| from + range.start..from + range.end).or(date);
        }
        from = from.max(stop.end);
    }
    if let Some(range) = date {
        reading.date = Some(text[range.clone()].to_owned());
        parts.push((range, Part::Date));
        parts.sort_by_key(|(range, _)| range.start);
    }

    let mut title = String::new();
    let mut from = 0;
    for (range, _) in &parts {
        title.push_str(&text[from..range.start]);
        title.push(' ');
        from = range.end;
    }
    title.push_str(&text[from..]);
    reading.title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    reading.parts = parts;
    reading
}

/// The list for the sign the cursor is after, if one fits what is typed.
fn choosing(text: &str, cursor: usize, names: &Names) -> Option<Choosing> {
    let before = &text[..cursor];
    let reading = read(text, names, &[]);
    let after_project = |at: usize| reading.parts.iter().any(|(range, part)| *part == Part::Project && range.end == at);
    let at = before
        .char_indices()
        .rev()
        .find(|(at, character)| {
            let starts_a_word = before[..*at].chars().next_back().is_none_or(char::is_whitespace);
            SIGNS.contains(character) && (starts_a_word || *character == '/' && after_project(*at))
        })
        .map(|(at, _)| at)?;
    // Past `//` everything is the description.
    if reading.parts.iter().any(|(range, part)| *part == Part::Description && range.start <= at) {
        return None;
    }
    let sign = before[at..].chars().next()?;
    let typed = &before[at + 1..];
    let trimmed = typed.trim_end();
    if typed.starts_with(char::is_whitespace) {
        return None;
    }
    // A space after a whole name ends it, though a longer name starts so too.
    if typed.len() > trimmed.len() {
        let name = at + 1 + trimmed.len();
        if choosing(&text[..name], name, names).is_some_and(|list| list.complete) {
            return None;
        }
    }
    let place = reading.project.or_else(|| names.projects.iter().find(|project| project.inbox));
    let mut rows: Vec<(usize, Choice)> = Vec::new();
    let row = |name: &str, detail: &str, colour, insert: String| Choice {
        name: name.to_owned(),
        detail: detail.to_owned(),
        colour,
        indented: false,
        insert: Some(insert),
    };
    match sign {
        '#' => {
            for project in &names.projects {
                let whole = |section: &Section| format!("#{} /{}", project.name, section.name);
                let section_row = |section: &Section| row(&section.name, "", None, whole(section));
                match fits(&project.name, typed) {
                    // Its sections stay under it.
                    Some(fit) => {
                        rows.push((fit, row(&project.name, "", project.colour, format!("#{}", project.name))));
                        let under = project.sections.iter().map(|s| (fit, Choice { indented: true, ..section_row(s) }));
                        rows.extend(under);
                    }
                    None => rows.extend(project.sections.iter().filter_map(|section| {
                        let fit = fits(&section.name, typed)?;
                        Some((3 + fit, Choice { detail: project.name.clone(), ..section_row(section) }))
                    })),
                }
            }
        }
        '/' => rows.extend(place.into_iter().flat_map(|project| &project.sections).filter_map(|section| {
            Some((fits(&section.name, typed)?, row(&section.name, "", None, format!("/{}", section.name))))
        })),
        '@' => rows.extend(names.labels.iter().filter_map(|label| {
            Some((fits(&label.name, typed)?, row(&label.name, "", label.colour, format!("@{}", label.name))))
        })),
        _ => {
            let members = place.map(|project| names.members(&project.id)).unwrap_or_default();
            // `+5 days` is a date.
            if typed.starts_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            if members.is_empty() && !typed.contains(char::is_whitespace) {
                let why = match reading.project {
                    Some(project) => format!("{} isn't shared with anyone", project.name),
                    None => "Name a shared project first, with #".to_owned(),
                };
                rows.push((0, Choice { insert: None, ..row(&why, "", None, String::new()) }));
            }
            rows.extend(members.into_iter().filter_map(|person| {
                Some((fits(&person.name, typed)?, row(&person.name, "", None, format!("+{}", person.name))))
            }));
        }
    }
    rows.sort_by_key(|(fit, _)| *fit);
    let mut rows: Vec<Choice> = rows.into_iter().map(|(_, row)| row).collect();
    let is_whole = |row: &Choice| row.insert.is_some() && row.name.to_lowercase() == trimmed.to_lowercase();
    let complete = !trimmed.is_empty() && rows.first().is_some_and(is_whole);
    if typed.ends_with(char::is_whitespace) && rows.is_empty() {
        return None;
    }
    if sign == '@' && !typed.is_empty() && !rows.iter().any(is_whole) && !typed.contains(char::is_whitespace) {
        rows.push(row(typed, "new label", None, format!("@{typed}")));
    }
    (!rows.is_empty()).then_some(Choosing { typed: at..cursor, rows, complete })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::names::tests::resources;

    fn names() -> Names {
        Names::of(&resources())
    }

    fn entry(text: &str) -> Entry {
        Entry { line: Line::new(text), ..Entry::default() }
    }

    fn rows(text: &str) -> Vec<String> {
        entry(text)
            .choosing(&names())
            .map(|list| list.rows.into_iter().map(|row| row.insert.unwrap_or(row.name)).collect())
            .unwrap_or_default()
    }

    fn parts(text: &str) -> NewTask {
        match entry(text).sending(&names()) {
            Some(Sending::Parts(new)) => new,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn every_part_of_a_task_is_found_and_the_rest_is_its_name() {
        let names = names();
        let entry =
            entry("Send draft tomorrow 5pm #Paper Two /The Methods @Read later +Ann Lee p1 to Bo // Both files");
        let reading = entry.reading(&names);
        let text = entry.line.text();
        let found: Vec<_> = reading.parts.iter().map(|(range, part)| (&text[range.clone()], *part)).collect();
        assert_eq!(
            found,
            [
                ("tomorrow 5pm", Part::Date),
                ("#Paper Two", Part::Project),
                ("/The Methods", Part::Section),
                ("@Read later", Part::Label),
                ("+Ann Lee", Part::Person),
                ("p1", Part::Priority(4)),
                ("// Both files", Part::Description),
            ]
        );
        assert_eq!(
            entry.sending(&names),
            Some(Sending::Parts(NewTask {
                content: "Send draft to Bo".into(),
                description: "Both files".into(),
                project_id: Some("paper".into()),
                section_id: Some("methods".into()),
                labels: vec!["Read later".into()],
                priority: 4,
                assignee_id: Some("2".into()),
                due: Some("tomorrow 5pm".into()),
            }))
        );
    }

    #[test]
    fn the_longest_name_is_meant_in_any_case_and_only_whole() {
        assert_eq!(parts("Desk #home office today").project_id.as_deref(), Some("office"));
        assert_eq!(parts("Desk #home today").project_id.as_deref(), Some("home"));
        let other = parts("Desk #homely today");
        assert_eq!((other.project_id, other.content.as_str()), (None, "Desk #homely"));
        assert_eq!(parts("Pay #Home/Bills today").section_id.as_deref(), Some("bills"));
        assert_eq!(parts("Pay either/or today").content, "Pay either/or");
    }

    #[test]
    fn a_short_today_is_sent_as_today() {
        assert_eq!(parts("Pay rent 2day #Home").due.as_deref(), Some("today"));
    }

    #[test]
    fn what_only_todoist_can_read_goes_to_quick_add_as_typed() {
        for text in
            ["Buy milk #Home @Review p1", "Call new year's eve", "Pay today {friday}", "Run today 5pm for 30min"]
        {
            assert_eq!(entry(text).sending(&names()), Some(Sending::Words(text.into())), "{text}");
        }
        assert_eq!(parts("Read it #Paper Two").due, None, "a name with a space goes by its id");
    }

    #[test]
    fn a_task_of_nothing_but_its_parts_has_no_name() {
        assert_eq!(entry("#Home today").sending(&names()), None);
        assert_eq!(entry("  ").sending(&names()), None);
    }

    #[test]
    fn a_date_made_plain_words_stays_in_the_name_until_undone() {
        let names = names();
        let mut entry = entry("Write the monthly report");
        entry.toggle_date(&names);
        match entry.sending(&names) {
            Some(Sending::Parts(new)) => {
                assert_eq!((new.content.as_str(), new.due), ("Write the monthly report", None))
            }
            other => panic!("Quick Add would read the date again: {other:?}"),
        }
        entry.toggle_date(&names);
        assert_eq!(entry.reading(&names).date.as_deref(), Some("monthly"));
    }

    #[test]
    fn a_hash_lists_projects_with_their_sections_under_them() {
        assert_eq!(
            rows("Buy #"),
            [
                "#Inbox",
                "#Home",
                "#Home /Bills",
                "#Home /Later",
                "#Paper Two",
                "#Paper Two /The Methods",
                "#Home Office"
            ]
        );
        assert_eq!(rows("Buy #off"), ["#Home Office"]);
        assert_eq!(rows("Buy #meth"), ["#Paper Two /The Methods"]);
        assert!(rows("Buy #nothing").is_empty());
        assert!(rows("Buy a#").is_empty(), "a sign inside a word opens nothing");
    }

    #[test]
    fn a_slash_lists_the_named_projects_sections() {
        assert_eq!(rows("Buy #Home /"), ["/Bills", "/Later"]);
        assert_eq!(rows("Buy #Home/la"), ["/Later"]);
        assert!(rows("Buy /").is_empty(), "the Inbox has none");
    }

    #[test]
    fn a_plus_lists_the_shared_projects_people_or_says_why_not() {
        assert_eq!(rows("Send #Paper Two +"), ["+Ann Lee", "+Zed Moss"]);
        assert_eq!(rows("Send #Paper Two +mo"), ["+Zed Moss"]);
        assert_eq!(rows("Send +"), ["Name a shared project first, with #"]);
        assert_eq!(rows("Send #Home +"), ["Home isn't shared with anyone"]);
        assert!(rows("Send +5").is_empty(), "+5 days is a date");
    }

    #[test]
    fn an_at_sign_lists_labels_and_offers_a_new_one() {
        assert_eq!(rows("Read @"), ["@Review", "@Read later"]);
        assert_eq!(rows("Read @rev"), ["@Review", "@rev"]);
        assert_eq!(rows("Read @review"), ["@Review"]);
        assert_eq!(parts("Read @fun today").labels, ["fun"]);
    }

    #[test]
    fn a_whole_name_is_done_with_a_space_though_a_longer_one_starts_so() {
        assert!(entry("Buy #home").choosing(&names()).unwrap().complete);
        assert!(rows("Buy #home ").is_empty());
        assert_eq!(rows("Buy #home o"), ["#Home Office"]);
        assert!(rows("Buy #home bread").is_empty());
        assert!(rows("Buy // see #").is_empty(), "the description is plain text");
    }

    #[test]
    fn choosing_puts_the_name_in_and_replaces_the_one_before() {
        let names = names();
        let mut entry = entry("Buy #ho");
        let list = entry.choosing(&names).unwrap();
        entry.choose(&list, 2, &names);
        assert_eq!((entry.line.text(), entry.line.cursor()), ("Buy #Home /Later ", 17));
        assert!(entry.choosing(&names).is_none());

        entry.line.replace(17..17, "milk #pap");
        let list = entry.choosing(&names).unwrap();
        entry.choose(&list, 0, &names);
        assert_eq!((entry.line.text(), entry.line.cursor()), ("Buy milk #Paper Two ", 20));
    }

    #[test]
    fn a_list_closed_with_escape_stays_closed_for_its_sign() {
        let names = names();
        let mut entry = entry("Fix #");
        let list = entry.choosing(&names).unwrap();
        entry.close_list(&list);
        entry.changed();
        assert!(entry.choosing(&names).is_none());
        entry.line = Line::new("Fix it #");
        entry.changed();
        assert!(entry.choosing(&names).is_some());
    }
}
