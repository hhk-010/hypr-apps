//! What a task can be given by name: the projects and their sections, the
//! labels, and the people each shared project has.

use std::collections::HashMap;

use todoist::Resources;

use crate::board::colour_of;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub inbox: bool,
    pub shared: bool,
    pub colour: Option<[u8; 3]>,
    pub sections: Vec<Section>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub name: String,
    pub colour: Option<[u8; 3]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct Names {
    /// In Todoist's order, the Inbox first, hidden ones too.
    pub projects: Vec<Project>,
    pub labels: Vec<Label>,
    people: HashMap<String, Person>,
    /// The ids of the people in each project.
    members: HashMap<String, Vec<String>>,
}

impl Names {
    pub fn of(resources: &Resources) -> Self {
        let mut projects: Vec<_> = resources.projects.iter().filter(|p| !p.is_deleted && !p.is_archived).collect();
        projects.sort_by(|a, b| b.inbox_project.cmp(&a.inbox_project).then_with(|| a.order.compare(&b.order)));
        let sections = |project: &str| {
            let mut sections: Vec<_> = resources
                .sections
                .iter()
                .filter(|section| section.project_id == project && !section.is_deleted && !section.is_archived)
                .collect();
            sections.sort_by_key(|section| section.section_order);
            sections.into_iter().map(|s| Section { id: s.id.clone(), name: s.name.clone() }).collect()
        };
        let mut labels: Vec<_> = resources.labels.iter().filter(|label| !label.is_deleted).collect();
        labels.sort_by(|a, b| a.order.compare(&b.order));
        let mut members: HashMap<String, Vec<String>> = HashMap::new();
        for member in resources.collaborator_states.iter().filter(|m| !m.is_deleted && m.state != "invited") {
            members.entry(member.project_id.clone()).or_default().push(member.user_id.clone());
        }
        Self {
            projects: projects
                .into_iter()
                .map(|project| Project {
                    id: project.id.clone(),
                    name: project.name.clone(),
                    inbox: project.inbox_project,
                    shared: project.is_shared,
                    colour: colour_of(&project.color),
                    sections: sections(&project.id),
                })
                .collect(),
            labels: labels
                .into_iter()
                .map(|label| Label { name: label.name.clone(), colour: colour_of(&label.color) })
                .collect(),
            people: resources
                .collaborators
                .iter()
                .filter(|person| !person.is_deleted)
                .map(|person| {
                    let name = if person.full_name.trim().is_empty() { &person.email } else { &person.full_name };
                    (person.id.clone(), Person { id: person.id.clone(), name: name.trim().to_owned() })
                })
                .collect(),
            members,
        }
    }

    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    /// Whom a task in `project` can be assigned to, by name; nobody unless it
    /// is shared.
    pub fn members(&self, project: &str) -> Vec<&Person> {
        let ids = self.members.get(project).filter(|_| self.project(project).is_some_and(|project| project.shared));
        let mut people: Vec<&Person> = ids.into_iter().flatten().filter_map(|id| self.people.get(id)).collect();
        people.sort_by_key(|person| person.name.to_lowercase());
        people
    }

    pub fn person(&self, id: &str) -> Option<&Person> {
        self.people.get(id)
    }
}

/// How well `name` answers what is typed: 0 when it starts with it, 1 when a
/// later word does, 2 when it is somewhere inside; `None` when it is not.
pub fn fits(name: &str, typed: &str) -> Option<usize> {
    let (name, typed) = (name.to_lowercase(), typed.to_lowercase());
    if name.starts_with(&typed) {
        return Some(0);
    }
    let starts_a_word = |at: usize| name[..at].ends_with(|c: char| !c.is_alphanumeric());
    let mut inside = name.match_indices(&typed).map(|(at, _)| at).peekable();
    inside.peek()?;
    Some(if inside.any(starts_a_word) { 1 } else { 2 })
}

#[cfg(test)]
pub mod tests {
    use todoist::{Membership, Order};

    use super::*;

    /// Two people share "Paper Two"; "Home" is this account's alone.
    pub fn resources() -> Resources {
        let project = |id: &str, name: &str, place, shared| todoist::Project {
            id: id.into(),
            name: name.into(),
            is_shared: shared,
            inbox_project: id == "in",
            order: Order { child_order: Some(place), ..Order::default() },
            ..Default::default()
        };
        let section = |id: &str, name: &str, project: &str, place| todoist::Section {
            id: id.into(),
            name: name.into(),
            project_id: project.into(),
            section_order: place,
            ..Default::default()
        };
        let label = |name: &str| todoist::Label { id: name.into(), name: name.into(), ..Default::default() };
        let person = |id: &str, name: &str| todoist::Person {
            id: id.into(),
            full_name: name.into(),
            email: format!("{id}@example.com"),
            ..Default::default()
        };
        let member = |user: &str, state: &str| Membership {
            project_id: "paper".into(),
            user_id: user.into(),
            state: state.into(),
            is_deleted: false,
        };
        Resources {
            projects: vec![
                project("home", "Home", 1, false),
                project("paper", "Paper Two", 2, true),
                project("office", "Home Office", 3, false),
                project("in", "Inbox", 9, false),
            ],
            sections: vec![
                section("later", "Later", "home", 2),
                section("bills", "Bills", "home", 1),
                section("methods", "The Methods", "paper", 1),
            ],
            labels: vec![label("Review"), label("Read later")],
            collaborators: vec![person("1", "Zed Moss"), person("2", "Ann Lee"), person("3", "Bo Invited")],
            collaborator_states: vec![member("1", "active"), member("2", "active"), member("3", "invited")],
            ..Default::default()
        }
    }

    #[test]
    fn projects_hold_their_own_sections_with_the_inbox_first() {
        let names = Names::of(&resources());
        let projects: Vec<_> = names.projects.iter().map(|project| project.name.as_str()).collect();
        assert_eq!(projects, ["Inbox", "Home", "Paper Two", "Home Office"]);
        let sections: Vec<_> = names.projects[1].sections.iter().map(|section| section.name.as_str()).collect();
        assert_eq!(sections, ["Bills", "Later"]);
    }

    #[test]
    fn only_a_shared_project_has_people_who_have_joined_it() {
        let names = Names::of(&resources());
        let members: Vec<_> = names.members("paper").iter().map(|person| person.name.as_str()).collect();
        assert_eq!(members, ["Ann Lee", "Zed Moss"]);
        assert!(names.members("home").is_empty());
    }

    #[test]
    fn a_name_fits_best_from_its_start_then_from_a_word() {
        assert_eq!(fits("Home Office", "home o"), Some(0));
        assert_eq!(fits("Home Office", "off"), Some(1));
        assert_eq!(fits("Home Office", "fic"), Some(2));
        assert_eq!(fits("Home Office", "work"), None);
        assert_eq!(fits("Home", ""), Some(0));
    }
}
