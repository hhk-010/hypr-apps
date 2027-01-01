//! Which key hints the row under the status line shows, most useful first;
//! `viewer::bars` paints them and drops those that do not fit.

use library::record::Kind;
use viewer::bars::Hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// No records: the vault is missing or empty.
    Empty,
    /// The search or the filters leave no card.
    Nothing,
    /// A record is selected: its kind, whether Steam can start it, and whether
    /// the grid shows one status only.
    Grid {
        kind: Kind,
        plays: bool,
        filtered: bool,
    },
    Searching,
    Scoring,
    Command,
}

pub fn hints(context: Context) -> Vec<Hint> {
    match context {
        Context::Empty => vec![("R", "read again"), ("S", "sync AniList, Steam"), ("q", "quit")],
        Context::Nothing => vec![
            ("Space", "every key"),
            ("Esc", "clear the search"),
            ("ff", "every status"),
            ("tt", "every kind"),
            ("/", "search"),
            ("S", "sync"),
            ("q", "quit"),
        ],
        Context::Grid { kind, plays, filtered } => {
            let mut hints = vec![("h j k l", "move"), ("Space", "every key"), ("/", "search")];
            // Early, so a narrow window keeps the way back from a filter.
            if filtered {
                hints.push(("ff", "every status"));
            }
            hints.extend(counted(kind).map(|unit| ("+ -", unit)));
            if plays {
                hints.push(("p", "play"));
            }
            hints.extend([
                ("8s", "score 8"),
                ("md mc", "done, current"),
                ("ta tM tb tg tm ts", "kind"),
                ("fc fd", "status"),
                ("os od ot", "sort"),
                ("Enter", "Obsidian"),
                ("S", "sync"),
                ("q", "quit"),
                // The rarer keys come last, for a wide window: the bar drops what does not fit.
                ("R", "read again"),
                (":", "command"),
                ("Esc", "clear"),
            ]);
            hints
        }
        Context::Searching => vec![("Enter", "keep the search"), ("Esc", "cancel")],
        Context::Scoring => vec![("Enter", "set the score, 0 for none"), ("Esc", "cancel")],
        Context::Command => vec![("Enter", "run"), ("sync", "AniList, Steam"), ("q", "quit"), ("Esc", "cancel")],
    }
}

/// What `+` and `-` count for a kind; `None` for one with nothing to count.
pub fn counted(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Anime | Kind::Series => Some("episode"),
        Kind::Manga => Some("chapter"),
        Kind::Book => Some("page"),
        Kind::Game | Kind::Movie => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_starts_with_moving_and_names_quit_before_the_rarer_keys() {
        let keys: Vec<&str> = hints(Context::Grid { kind: Kind::Anime, plays: false, filtered: false })
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        let quit = keys.iter().position(|key| *key == "q").unwrap();
        assert_eq!(keys[0], "h j k l");
        assert!(["R", ":", "Esc"].iter().all(|key| keys[quit..].contains(key)));
    }

    #[test]
    fn only_keys_that_do_something_to_the_record_are_shown() {
        for kind in Kind::ALL {
            let hints = hints(Context::Grid { kind, plays: false, filtered: false });
            assert_eq!(hints.iter().any(|(key, _)| *key == "+ -"), kind.total_field().is_some(), "{kind:?}");
            assert!(!hints.iter().any(|(key, _)| *key == "p"), "{kind:?}");
        }
        assert!(hints(Context::Grid { kind: Kind::Game, plays: true, filtered: false }).contains(&("p", "play")));
        assert!(hints(Context::Grid { kind: Kind::Book, plays: false, filtered: false }).contains(&("+ -", "page")));
    }

    #[test]
    fn a_filtered_grid_says_how_to_show_every_status() {
        let back = ("ff", "every status");
        assert!(hints(Context::Grid { kind: Kind::Game, plays: true, filtered: true })[..4].contains(&back));
        assert!(!hints(Context::Grid { kind: Kind::Game, plays: true, filtered: false }).contains(&back));
    }

    #[test]
    fn every_line_says_how_to_leave_it() {
        for context in [Context::Searching, Context::Scoring, Context::Command] {
            assert!(hints(context).iter().any(|(key, _)| *key == "Esc"), "{context:?}");
        }
    }
}
