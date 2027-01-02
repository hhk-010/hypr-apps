//! Which key hints the row under the status line shows: the keys that matter
//! for what is on screen now, most useful first. How the row drops hints that
//! do not fit is `viewer::bars`.

use viewer::bars::Hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// The wallpaper folder's grid.
    Local,
    /// Wallhaven's grid.
    Wallhaven,
    /// The pairs that go together.
    Pairs,
    /// Either of the first two grids, the left half picked already.
    Joining,
    /// Nothing to show: an empty folder, a search still coming, a problem.
    Empty,
    /// The picture large, the crop on it.
    Fitting,
    /// The picture large, to go whole on every monitor.
    Whole,
    /// Two joined into one, large.
    Joined,
    /// Typing after `/`.
    Searching,
    /// Typing a page number after `:`.
    Paging,
}

/// In the preview only for one of Wallhaven's: the window takes it out for a file.
pub const DOWNLOAD: Hint = ("d", "download");

pub fn hints(context: Context) -> Vec<Hint> {
    match context {
        Context::Local => vec![
            ("h j k l", "move"),
            ("Enter", "set, fitted"),
            ("Space", "preview and crop"),
            ("c", "folder"),
            ("m", "join two"),
            ("dd", "delete"),
            ("Tab", "Wallhaven"),
            ("/", "search Wallhaven"),
            ("gg G", "first, last"),
            ("Ctrl+d u", "half a page"),
            ("r", "reload"),
            ("q", "quit"),
        ],
        Context::Wallhaven => vec![
            ("h j k l", "move"),
            ("Enter", "set"),
            ("d", "download"),
            ("Space", "preview and crop"),
            ("/", "search"),
            ("n N", "page"),
            (":", "go to page"),
            ("c", "categories"),
            ("s", "sorting"),
            ("o", "order"),
            ("m", "join two"),
            ("Tab", "next tab"),
            ("gg G", "first, last"),
            ("Ctrl+d u", "half a page"),
            ("r", "reload"),
            ("q", "quit"),
        ],
        Context::Pairs => vec![
            ("h j k l", "move"),
            ("Enter", "join and set"),
            ("Space", "preview"),
            ("c", "folder"),
            ("Tab", "local"),
            ("gg G", "first, last"),
            ("Ctrl+d u", "half a page"),
            ("r", "compare again"),
            ("q", "quit"),
        ],
        Context::Joining => vec![
            ("Enter", "join this as the right half"),
            ("h j k l", "move"),
            ("m", "join, or forget the left half"),
            ("Tab", "next tab"),
            ("Esc", "forget the left half"),
        ],
        Context::Empty => vec![("Tab", "switch"), ("/", "search Wallhaven"), ("r", "reload"), ("q", "quit")],
        Context::Fitting => vec![
            ("Enter", "set on this monitor"),
            DOWNLOAD,
            ("h j k l", "move the crop"),
            ("+ -", "size"),
            ("r", "reset"),
            ("f", "whole picture"),
            ("n N", "next, previous"),
            ("Esc", "back"),
        ],
        Context::Whole => vec![
            ("Enter", "set on every monitor"),
            DOWNLOAD,
            ("f", "crop to this monitor"),
            ("n N", "next, previous"),
            ("Esc", "back"),
        ],
        Context::Joined => {
            vec![("Enter", "save and set"), ("x", "swap the halves"), ("n N", "next, previous"), ("Esc", "back")]
        }
        Context::Searching => vec![("Enter", "search"), ("Ctrl+u", "clear"), ("Esc", "cancel")],
        Context::Paging => vec![("Enter", "go to the page"), ("Esc", "cancel")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(context: Context) -> Vec<&'static str> {
        hints(context).into_iter().map(|(key, _)| key).collect()
    }

    #[test]
    fn the_grids_show_moving_and_setting_first() {
        for context in [Context::Local, Context::Wallhaven, Context::Pairs] {
            assert_eq!(keys(context)[..2], ["h j k l", "Enter"], "{context:?}");
        }
    }

    #[test]
    fn every_large_view_and_line_says_how_to_finish_and_leave_it() {
        for context in
            [Context::Fitting, Context::Whole, Context::Joining, Context::Joined, Context::Searching, Context::Paging]
        {
            let keys = keys(context);
            assert_eq!(keys.first(), Some(&"Enter"), "{context:?}");
            assert!(keys.contains(&"Esc"), "{context:?}");
        }
    }
}
