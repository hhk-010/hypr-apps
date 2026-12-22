//! Which key hints the row under the status line shows: the keys that matter
//! for what is on screen now, most useful first. The row itself, and how it
//! drops hints that do not fit, is `viewer::bars`.

use viewer::bars::Hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// Nothing to show yet: still loading, or a problem.
    Empty,
    Tasks,
    /// Typing after `/`.
    Searching,
    /// Typing a new task, in the main window or the add window.
    Adding,
    /// The same, with a list open to choose from.
    Choosing,
    /// A task's card, to change it.
    Card,
    /// Typing its name there.
    Changing,
    /// Typing its description.
    Describing,
    /// Choosing its date, priority, project or person.
    ChoosingInCard,
    /// Choosing its labels, of which it can have many.
    Labelling,
    /// Typing Bitwarden's master password.
    Unlocking,
}

pub fn hints(context: Context) -> Vec<Hint> {
    match context {
        Context::Empty => vec![("r", "retry"), ("a", "add a task"), ("q", "quit")],
        Context::Tasks => vec![
            ("j k", "tasks"),
            ("h l", "lists"),
            ("x", "done"),
            ("e", "edit"),
            ("/", "search"),
            ("a", "add"),
            ("t1", "label 1"),
            ("1-9", "list"),
            ("Enter o", "open in Todoist"),
            ("gg G", "first, last"),
            ("r", "refresh"),
            ("q", "quit"),
            // The rarer keys come last, for a wide window: the bar drops what does not fit.
            ("Ctrl+d u", "half a screen"),
            ("Esc", "clear"),
        ],
        Context::Searching => {
            vec![("Enter", "keep the results"), ("Ctrl+j k", "move"), ("Ctrl+u", "clear"), ("Esc", "cancel")]
        }
        Context::Adding => vec![
            ("Enter", "add"),
            ("tomorrow 5pm", "due"),
            ("#", "project"),
            ("/", "section"),
            ("@", "label"),
            ("+", "person"),
            ("p1", "priority"),
            ("Esc", "cancel"),
            ("Ctrl+t", "not a date"),
            ("//", "description"),
        ],
        Context::Choosing => vec![("Enter Tab", "choose"), ("Ctrl+j k", "move"), ("Esc", "close the list")],
        Context::Card => {
            vec![("Enter", "change"), ("j k", "move"), ("o", "open in Todoist"), ("Esc", "back to the list")]
        }
        Context::Changing => vec![("Enter", "save"), ("Esc", "cancel")],
        Context::Describing => vec![("Enter", "save"), ("Shift+Enter", "new line"), ("Esc", "cancel")],
        Context::ChoosingInCard => vec![("Enter", "save"), ("Ctrl+j k", "move"), ("Esc", "cancel")],
        Context::Labelling => vec![("Enter", "add or remove"), ("Ctrl+j k", "move"), ("Esc", "done")],
        Context::Unlocking => vec![("Enter", "unlock Bitwarden"), ("Esc", "cancel")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(context: Context) -> Vec<&'static str> {
        hints(context).into_iter().map(|(key, _)| key).collect()
    }

    #[test]
    fn the_task_list_shows_moving_and_ticking_off_first() {
        assert_eq!(keys(Context::Tasks)[..3], ["j k", "h l", "x"]);
    }

    #[test]
    fn the_task_list_names_quit_before_the_rarer_keys() {
        let keys = keys(Context::Tasks);
        let quit = keys.iter().position(|key| *key == "q").unwrap();
        assert!(["Ctrl+d u", "Esc"].iter().all(|key| keys[quit..].contains(key)));
    }

    #[test]
    fn every_line_being_typed_says_how_to_finish_and_leave_it() {
        for context in [
            Context::Searching,
            Context::Adding,
            Context::Changing,
            Context::Describing,
            Context::ChoosingInCard,
            Context::Labelling,
            Context::Unlocking,
        ] {
            let keys = keys(context);
            assert_eq!(keys.first(), Some(&"Enter"), "{context:?}");
            assert!(keys.contains(&"Esc"), "{context:?}");
        }
    }
}
