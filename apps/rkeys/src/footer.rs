//! Which key hints the row under the status line shows: the keys that matter
//! for what is on screen now, most useful first. The row itself, and how it
//! drops hints that do not fit, is `viewer::bars`.

use viewer::bars::Hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// Nothing to show: still reading, or nothing could be read.
    Empty,
    Sheet,
    /// A search kept after Enter.
    Results,
    /// Typing after `/`.
    Searching,
}

pub fn hints(context: Context) -> Vec<Hint> {
    let moves = [("j k", "move"), ("/", "search"), ("h l", "section"), ("[ ]", "place"), ("gg G", "first, last")];
    match context {
        Context::Empty => vec![("r", "reload"), ("q", "close")],
        Context::Sheet => {
            let mut hints = moves.to_vec();
            hints.extend([("Ctrl+d u", "half a page"), ("r", "reload"), ("q Esc", "close")]);
            hints
        }
        Context::Results => {
            let mut hints = vec![("Esc", "clear the search")];
            hints.extend(moves);
            hints.extend([("Ctrl+d u", "half a page"), ("r", "reload"), ("q", "close")]);
            hints
        }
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
    fn the_sheet_shows_moving_and_searching_first() {
        assert_eq!(keys(Context::Sheet)[..2], ["j k", "/"]);
    }

    #[test]
    fn kept_results_say_first_how_to_clear_them() {
        assert_eq!(keys(Context::Results)[0], "Esc");
    }

    #[test]
    fn kept_results_hint_every_key_the_sheet_does_but_escs_closing() {
        let results = keys(Context::Results);
        for key in keys(Context::Sheet).into_iter().filter(|key| *key != "q Esc") {
            assert!(results.contains(&key), "{key} missing from {results:?}");
        }
    }

    #[test]
    fn the_search_line_says_how_to_finish_and_leave_it() {
        let keys = keys(Context::Searching);
        assert_eq!(keys.first(), Some(&"Enter"));
        assert!(keys.contains(&"Esc"));
    }
}
