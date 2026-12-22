//! Ticks and label changes made here that Todoist has not yet shown back in a
//! load. A load already under way when a task was ticked or labelled answers
//! with the task as it was, so its tasks must not undo what the window shows:
//! a tick that came back unticked would invite a second tick, which on a
//! repeating task closes the next one too. Pure, so it is tested without a
//! window.

use std::collections::HashMap;

/// A task's labels while a change to them is on its way.
struct Labelling {
    /// What to put back if Todoist refuses.
    before: Vec<String>,
    /// What the window shows meanwhile.
    wanted: Vec<String>,
    /// Changes sent and not yet answered.
    unanswered: usize,
}

#[derive(Default)]
pub struct Changes {
    /// Ticked off here; true once Todoist has closed it, so the next load's
    /// tasks are the first to know.
    ticked: HashMap<String, bool>,
    labels: HashMap<String, Labelling>,
}

impl Changes {
    /// Ticks task `id` off; false if it already was, so it is not closed twice.
    pub fn tick(&mut self, id: &str) -> bool {
        if self.ticked.contains_key(id) {
            return false;
        }
        self.ticked.insert(id.to_owned(), false);
        true
    }

    pub fn is_ticked(&self, id: &str) -> bool {
        self.ticked.contains_key(id)
    }

    /// Todoist's answer to a tick. A refusal unticks it at once.
    pub fn closed(&mut self, id: &str, done: bool) {
        if done {
            self.ticked.insert(id.to_owned(), true);
        } else {
            self.ticked.remove(id);
        }
    }

    /// Task `id` is to have `wanted`, and had `before`.
    pub fn label(&mut self, id: &str, before: &[String], wanted: &[String]) {
        let labelling = self.labels.entry(id.to_owned()).or_insert_with(|| Labelling {
            before: before.to_vec(),
            wanted: Vec::new(),
            unanswered: 0,
        });
        labelling.wanted = wanted.to_vec();
        labelling.unanswered += 1;
    }

    /// Todoist's answer to a label change; on a refusal, the labels to put back.
    pub fn labelled(&mut self, id: &str, done: bool) -> Option<Vec<String>> {
        let labelling = self.labels.get_mut(id)?;
        labelling.unanswered = labelling.unanswered.saturating_sub(1);
        if !done {
            return self.labels.remove(id).map(|labelling| labelling.before);
        }
        if labelling.unanswered == 0 {
            self.labels.remove(id);
        }
        None
    }

    /// A load's tasks arrived. Every tick Todoist had answered before them is
    /// in them (the worker does one thing at a time), so those are dropped;
    /// the label changes still on their way are what to show over them.
    pub fn tasks_loaded(&mut self) -> Vec<(String, Vec<String>)> {
        self.ticked.retain(|_, closed| !*closed);
        self.pending_labels()
    }

    /// The label changes still on their way, to show over a filter's tasks.
    pub fn pending_labels(&self) -> Vec<(String, Vec<String>)> {
        self.labels.iter().map(|(id, labelling)| (id.clone(), labelling.wanted.clone())).collect()
    }

    /// Whether any change still waits for Todoist's answer: a load is only
    /// worth asking for once the last of a run of changes is answered.
    pub fn waiting(&self) -> bool {
        self.ticked.values().any(|closed| !closed) || !self.labels.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn a_load_that_was_under_way_when_a_task_was_ticked_leaves_it_ticked() {
        let mut changes = Changes::default();
        assert!(changes.tick("pills"));
        changes.tasks_loaded();
        assert!(changes.is_ticked("pills"));
        assert!(!changes.tick("pills"), "a second tick would close the next repeat");
        changes.closed("pills", true);
        changes.tasks_loaded();
        assert!(!changes.is_ticked("pills"), "the load after Todoist's answer has the truth");
    }

    #[test]
    fn a_refused_tick_is_undone_at_once() {
        let mut changes = Changes::default();
        changes.tick("1");
        changes.closed("1", false);
        assert!(!changes.is_ticked("1"));
        assert!(!changes.waiting());
    }

    #[test]
    fn a_label_change_on_its_way_is_shown_over_a_loads_tasks() {
        let mut changes = Changes::default();
        changes.label("1", &[], &labels(&["Review"]));
        changes.label("1", &labels(&["Review"]), &labels(&["Review", "Home"]));
        assert_eq!(changes.tasks_loaded(), [("1".to_owned(), labels(&["Review", "Home"]))]);
        assert_eq!(changes.labelled("1", true), None);
        assert!(changes.waiting(), "the second change is still on its way");
        assert_eq!(changes.labelled("1", true), None);
        assert!(changes.tasks_loaded().is_empty());
        assert!(!changes.waiting());
    }

    #[test]
    fn a_refused_label_change_gives_back_the_labels_from_before_the_first() {
        let mut changes = Changes::default();
        changes.label("1", &labels(&["Bills"]), &labels(&["Bills", "Home"]));
        changes.label("1", &labels(&["Bills", "Home"]), &labels(&["Home"]));
        assert_eq!(changes.labelled("1", false), Some(labels(&["Bills"])));
        assert!(changes.pending_labels().is_empty());
        assert_eq!(changes.labelled("1", true), None, "the other answer finds nothing to do");
    }

    #[test]
    fn a_run_of_ticks_waits_for_its_last_answer() {
        let mut changes = Changes::default();
        changes.tick("1");
        changes.tick("2");
        changes.closed("1", true);
        assert!(changes.waiting());
        changes.closed("2", true);
        assert!(!changes.waiting());
    }
}
