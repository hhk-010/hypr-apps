//! Which key hints the row under the status line shows: the keys that matter
//! for what is on screen now, most useful first. The row itself, and how it
//! drops hints that do not fit, is `viewer::bars`.

use viewer::bars::Hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// Nothing to show: no projects found, or none match the search.
    Empty,
    Projects,
    /// The selected project has a Claude Code session to go to.
    WithSession,
    /// The selection is on a Claude Code session.
    Session,
    /// Typing after `/`.
    Searching,
}

pub fn hints(context: Context) -> Vec<Hint> {
    let projects = |session: bool| {
        let mut hints = vec![("Enter", "open in tmux"), ("j k", "move")];
        if session {
            hints.push(("a", "Claude session"));
        }
        hints.extend([
            ("/", "search"),
            ("w", "next waiting"),
            ("f F", "fetch, all"),
            ("r", "re-read"),
            ("gg G", "first, last"),
            ("q", "close"),
        ]);
        hints
    };
    match context {
        Context::Empty => vec![("r", "look again"), ("/", "search"), ("Esc", "clear"), ("q", "close")],
        Context::Projects => projects(false),
        Context::WithSession => projects(true),
        Context::Session => vec![
            ("Enter", "go to the session"),
            ("j k", "move"),
            ("x", "forget it"),
            ("/", "search"),
            ("w", "next waiting"),
            ("r", "re-read"),
            ("gg G", "first, last"),
            ("q", "close"),
        ],
        Context::Searching => {
            vec![("Enter", "keep the results"), ("Ctrl+j k", "move"), ("Ctrl+u", "clear"), ("Esc", "cancel")]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(context: Context) -> Vec<&'static str> {
        hints(context).into_iter().map(|(key, _)| key).collect()
    }

    #[test]
    fn the_list_shows_opening_and_moving_first() {
        assert_eq!(keys(Context::Projects)[..2], ["Enter", "j k"]);
    }

    #[test]
    fn the_session_key_is_shown_only_where_there_is_a_session() {
        assert!(!keys(Context::Projects).contains(&"a"));
        assert_eq!(keys(Context::WithSession)[2], "a");
        assert!(keys(Context::Session).contains(&"x") && !keys(Context::WithSession).contains(&"x"));
    }

    #[test]
    fn the_search_line_says_how_to_finish_and_leave_it() {
        let keys = keys(Context::Searching);
        assert_eq!(keys.first(), Some(&"Enter"));
        assert!(keys.contains(&"Esc"));
    }
}
