//! Which key hints the row under the status line shows: the keys that matter
//! for what is on screen now, most useful first. The row itself, and how it
//! drops hints that do not fit, is `viewer::bars`.

use viewer::bars::Hint;

use crate::keys::Line;

/// What the reader is doing, which decides the hints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// No document is open yet.
    Empty,
    Reading {
        /// The document has a table of contents.
        outline: bool,
        /// A search has matches to step through.
        found: bool,
    },
    /// The table of contents panel is open.
    Contents,
    /// Typing after `/`, `?` or `:`.
    Typing(Line),
}

/// The hints for `context`, most useful first.
pub fn hints(context: Context) -> Vec<Hint> {
    match context {
        Context::Empty => vec![("o", "open a PDF"), ("q", "quit")],
        Context::Reading { outline, found } => {
            let mut hints = vec![("j k", "scroll"), ("J K", "page")];
            if found {
                hints.push(("n N", "next match"));
            }
            if outline {
                hints.extend([("]] [[", "chapter"), ("t", "contents")]);
            }
            hints.extend([
                ("/", "search"),
                ("gg G", "first, last"),
                (":12", "page 12"),
                ("+ -", "zoom"),
                ("s a", "fit width, page"),
                ("i", "dark"),
                ("r", "turn"),
                ("R", "reload"),
                ("o", "open"),
                ("q", "quit"),
            ]);
            hints
        }
        Context::Contents => vec![
            ("j k", "move"),
            ("Enter", "go there"),
            ("l h", "unfold, fold"),
            ("gg G", "first, last"),
            ("t", "close"),
        ],
        Context::Typing(Line::Search | Line::SearchBackwards) => {
            vec![("Enter", "search"), ("Esc", "cancel"), ("Ctrl+u", "clear")]
        }
        Context::Typing(Line::Command) => vec![("Enter", "go to the page"), ("q", "quit"), ("Esc", "cancel")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(context: Context) -> Vec<&'static str> {
        hints(context).into_iter().map(|(key, _)| key).collect()
    }

    #[test]
    fn reading_starts_with_moving_and_ends_with_quitting() {
        let keys = keys(Context::Reading { outline: false, found: false });
        assert_eq!(keys[..2], ["j k", "J K"]);
        assert_eq!(keys.last(), Some(&"q"));
    }

    #[test]
    fn heading_keys_show_only_for_a_document_with_a_table_of_contents() {
        assert!(!keys(Context::Reading { outline: false, found: false }).contains(&"t"));
        let keys = keys(Context::Reading { outline: true, found: false });
        assert_eq!(keys[2..4], ["]] [[", "t"]);
    }

    #[test]
    fn match_keys_show_while_a_search_has_matches() {
        assert!(!keys(Context::Reading { outline: true, found: false }).contains(&"n N"));
        assert_eq!(keys(Context::Reading { outline: true, found: true })[2], "n N");
    }

    #[test]
    fn the_panel_and_the_typed_line_have_their_own_hints() {
        assert_eq!(keys(Context::Contents)[..2], ["j k", "Enter"]);
        assert_eq!(keys(Context::Typing(Line::Search)), ["Enter", "Esc", "Ctrl+u"]);
        assert_eq!(keys(Context::Typing(Line::Command))[0], "Enter");
        assert_eq!(keys(Context::Empty), ["o", "q"]);
    }
}
