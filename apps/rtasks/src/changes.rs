//! Ticks and changes to tasks made here that Todoist has not yet shown back
//! in a load. A load already under way when a task was ticked or changed
//! answers with the task as it was, so its tasks must not undo what the window
//! shows: a tick that came back unticked would invite a second tick, which on a
//! repeating task closes the next one too. Pure, so it is tested without a
//! window.

use std::collections::HashMap;

use todoist::{Change, Task};

/// A task while changes to it are on their way.
struct Pending {
    /// What to put back if Todoist refuses.
    before: Task,
    /// Changes sent and not yet answered, in order.
    unanswered: Vec<Change>,
}

#[derive(Default)]
pub struct Changes {
    /// Ticked off here; true once Todoist has closed it, so the next load's
    /// tasks are the first to know.
    ticked: HashMap<String, bool>,
    pending: HashMap<String, Pending>,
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

    /// `change` was sent for `task`; gives the task as it now shows.
    pub fn change(&mut self, task: &Task, change: &Change) -> Task {
        let pending = self
            .pending
            .entry(task.id.clone())
            .or_insert_with(|| Pending { before: task.clone(), unanswered: Vec::new() });
        pending.unanswered.push(change.clone());
        let mut changed = task.clone();
        change.apply(&mut changed);
        changed
    }

    /// Todoist's answer to the oldest change of task `id`. A refusal gives the
    /// task to show instead: as it was, with the other changes still made.
    pub fn answered(&mut self, id: &str, done: bool) -> Option<Task> {
        let pending = self.pending.get_mut(id)?;
        if pending.unanswered.is_empty() {
            return None;
        }
        let change = pending.unanswered.remove(0);
        if done {
            change.apply(&mut pending.before);
        }
        let shown = (!done).then(|| pending.shown());
        if pending.unanswered.is_empty() {
            self.pending.remove(id);
        }
        shown
    }

    /// A load's tasks arrived. Every tick Todoist had answered before them is
    /// in them (the worker does one thing at a time), so those are dropped.
    pub fn tasks_loaded(&mut self) {
        self.ticked.retain(|_, closed| !*closed);
    }

    /// The tasks with changes still on their way, to show over a load's.
    pub fn pending(&self) -> Vec<Task> {
        self.pending.values().map(Pending::shown).collect()
    }

    /// Whether any change still waits for Todoist's answer: a load is only
    /// worth asking for once the last of a run of changes is answered.
    pub fn waiting(&self) -> bool {
        self.ticked.values().any(|closed| !closed) || !self.pending.is_empty()
    }
}

impl Pending {
    fn shown(&self) -> Task {
        let mut task = self.before.clone();
        for change in &self.unanswered {
            change.apply(&mut task);
        }
        task
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(labels: &[&str]) -> Task {
        Task { id: "1".into(), labels: labels.iter().map(|name| (*name).to_owned()).collect(), ..Task::default() }
    }

    fn labels(names: &[&str]) -> Change {
        Change::Labels(task(names).labels)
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
    fn a_change_on_its_way_is_shown_over_a_loads_tasks() {
        let mut changes = Changes::default();
        let once = changes.change(&task(&[]), &labels(&["Review"]));
        let twice = changes.change(&once, &Change::Priority(4));
        assert_eq!((twice.labels.as_slice(), twice.priority), (task(&["Review"]).labels.as_slice(), 4));
        assert_eq!(changes.pending(), std::slice::from_ref(&twice));
        assert_eq!(changes.answered("1", true), None);
        assert!(changes.waiting(), "the second change is still on its way");
        assert_eq!(changes.pending(), [twice]);
        assert_eq!(changes.answered("1", true), None);
        assert!(changes.pending().is_empty());
        assert!(!changes.waiting());
    }

    #[test]
    fn a_refused_change_is_undone_and_the_others_stay() {
        let mut changes = Changes::default();
        let once = changes.change(&task(&["Bills"]), &labels(&["Home"]));
        let twice = changes.change(&once, &Change::Priority(4));
        changes.change(&twice, &Change::Content("New".into()));
        assert_eq!(changes.answered("1", true), None);
        let shown = changes.answered("1", false).unwrap();
        assert_eq!((shown.labels, shown.priority, shown.content.as_str()), (task(&["Home"]).labels, 0, "New"));
        assert_eq!(changes.answered("1", true), None);
        assert_eq!(changes.answered("1", true), None, "an answer too many finds nothing to do");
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
