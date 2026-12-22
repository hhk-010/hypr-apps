//! Which key hints the row under the status line shows, most useful first;
//! `viewer::bars` paints them and drops those that do not fit.

use viewer::bars::Hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// No records: the vault is missing or empty.
    Empty,
    Grid,
    Searching,
    Scoring,
    Command,
    Password,
}

pub fn hints(context: Context) -> Vec<Hint> {
    match context {
        Context::Empty => vec![("R", "read again"), ("S", "sync AniList"), ("q", "quit")],
        Context::Grid => vec![
            ("h j k l", "move"),
            ("/", "search"),
            ("+ -", "one more, less"),
            ("8s", "score 8"),
            ("md mc", "done, current"),
            ("ta tb tg tm", "kind"),
            ("fc fd", "status"),
            ("os od ot", "sort"),
            ("Enter", "Obsidian"),
            ("S", "sync AniList"),
            ("q", "quit"),
            // The rarer keys come last, for a wide window: the bar drops what does not fit.
            ("R", "read again"),
            (":", "command"),
            ("Esc", "clear"),
        ],
        Context::Searching => vec![("Enter", "keep the search"), ("Esc", "cancel")],
        Context::Scoring => vec![("Enter", "set the score, 0 for none"), ("Esc", "cancel")],
        Context::Command => vec![("Enter", "run"), ("sync", "AniList"), ("q", "quit"), ("Esc", "cancel")],
        Context::Password => vec![("Enter", "unlock Bitwarden"), ("Esc", "cancel")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_starts_with_moving_and_names_quit_before_the_rarer_keys() {
        let keys: Vec<&str> = hints(Context::Grid).into_iter().map(|(key, _)| key).collect();
        let quit = keys.iter().position(|key| *key == "q").unwrap();
        assert_eq!(keys[0], "h j k l");
        assert!(["R", ":", "Esc"].iter().all(|key| keys[quit..].contains(key)));
    }

    #[test]
    fn every_line_says_how_to_leave_it() {
        for context in [Context::Searching, Context::Scoring, Context::Command, Context::Password] {
            assert!(hints(context).iter().any(|(key, _)| *key == "Esc"), "{context:?}");
        }
    }
}
