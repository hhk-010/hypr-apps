//! Which key hints the row under the status line shows, most useful first;
//! `viewer::bars` paints them and drops those that do not fit.

use viewer::bars::Hint;

pub fn hints(empty: bool) -> Vec<Hint> {
    if empty {
        return vec![("q", "close")];
    }
    vec![
        ("j k", "move"),
        ("gg G", "first, last"),
        ("Enter", "go to its tmux window"),
        ("x", "forget a session that is gone"),
        ("q", "close"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_starts_with_moving_and_ends_with_close() {
        let keys: Vec<&str> = hints(false).into_iter().map(|(key, _)| key).collect();
        assert_eq!((keys[0], keys.last().copied()), ("j k", Some("q")));
        assert_eq!(keys[1], "gg G");
        assert_eq!(hints(true), [("q", "close")]);
    }
}
