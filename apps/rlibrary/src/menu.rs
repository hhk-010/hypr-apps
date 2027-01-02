//! The key menu in the corner, as which-key shows it in LazyVim: Space opens
//! every key, and a key that waits for a letter (`f`, `t`, `o`, `m`, `g`)
//! opens its own letters after a moment. Which keys it lists is pure; the
//! drawing is below it.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{Div, div, px, rgb};
use library::record::{Kind, Status};
use library::shelf::{Shelf, Sort};
use viewer::palette::{ACCENT, BAR, EDGE, MUTED, TEXT};

use crate::footer::counted;

/// How long a waiting key stays alone before its letters show, so keys typed
/// quickly never flash the menu.
pub const DELAY: Duration = Duration::from_millis(300);

const ROW: f32 = 22.0;
const PADDING: f32 = 12.0;
/// From the menu to the edges of the grid.
const MARGIN: f32 = 12.0;
const KEY_GAP: f32 = 12.0;
const COLUMN_GAP: f32 = 24.0;

/// The selected record, as far as the menu needs it.
#[derive(Debug, Clone, Copy)]
pub struct Selected {
    pub kind: Kind,
    pub status: Option<Status>,
    pub plays: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub key: &'static str,
    pub does: String,
    /// What is on now: the status shown, the sort, the record's own status.
    pub on: bool,
}

fn row(key: &'static str, does: impl Into<String>) -> Row {
    Row { key, does: does.into(), on: false }
}

fn title(prefix: Option<char>) -> &'static str {
    match prefix {
        Some('f') => "f  show status",
        Some('t') => "t  show kind",
        Some('o') => "o  sort, again to reverse",
        Some('m') => "m  mark as",
        Some('g') => "g  go to",
        _ => "Keys",
    }
}

const STATUSES: [(&str, Status); 6] = [
    ("c", Status::Current),
    ("p", Status::Planning),
    ("d", Status::Completed),
    ("h", Status::Paused),
    ("x", Status::Dropped),
    ("r", Status::Repeating),
];
const KINDS: [(&str, Kind); 6] = [
    ("a", Kind::Anime),
    ("M", Kind::Manga),
    ("b", Kind::Book),
    ("g", Kind::Game),
    ("m", Kind::Movie),
    ("s", Kind::Series),
];
const SORTS: [(&str, Sort); 4] = [("d", Sort::Date), ("s", Sort::Score), ("t", Sort::Title), ("y", Sort::Year)];

/// The keys that can come next: after `prefix`, or any. Keys that change or
/// open a record are left out when none is selected.
pub fn rows(prefix: Option<char>, selected: Option<Selected>, shelf: &Shelf) -> Vec<Row> {
    let statuses = |now: Option<Status>| {
        STATUSES.map(|(key, status)| Row { key, does: status.name().to_owned(), on: now == Some(status) })
    };
    match prefix {
        Some('f') => {
            let mut rows = vec![Row { key: "f", does: "every status".to_owned(), on: shelf.status.is_none() }];
            rows.extend(statuses(shelf.status));
            rows
        }
        Some('m') => statuses(selected.and_then(|record| record.status)).to_vec(),
        Some('t') => {
            let mut rows = vec![Row { key: "t", does: "everything".to_owned(), on: shelf.kind.is_none() }];
            rows.extend(KINDS.map(|(key, kind)| Row {
                key,
                does: kind.folder().to_lowercase(),
                on: shelf.kind == Some(kind),
            }));
            rows
        }
        Some('o') => {
            SORTS.map(|(key, sort)| Row { key, does: sort.name().to_owned(), on: shelf.sort == sort }).to_vec()
        }
        Some('g') => vec![row("g", "first card")],
        _ => {
            let mut rows = vec![row("f", "+status"), row("t", "+kind"), row("o", "+sort")];
            if let Some(selected) = selected {
                rows.push(row("m", "+mark as"));
                rows.push(row("s", "score"));
                rows.extend(counted(selected.kind).map(|unit| row("+ -", format!("one {unit} more, less"))));
                if selected.plays {
                    rows.push(row("p", "play in Steam"));
                }
                rows.push(row("Enter", "open in Obsidian"));
            }
            rows.extend([
                row("/", "search"),
                row("h j k l", "move"),
                row("g", "+go to"),
                row("G", "last card"),
                row("S", "sync AniList, Steam"),
                row("R", "read the notes again"),
                row(":", "command"),
                row("q", "quit"),
            ]);
            rows
        }
    }
}

/// The menu, at the lower right of a view `height` high, in more columns when
/// that is too low for one.
pub fn draw(height: f32, prefix: Option<char>, rows: &[Row]) -> Div {
    // The title and the line on how to leave take a row each.
    let in_column = per_column(rows.len(), height - 2.0 * (MARGIN + PADDING) - 2.0 * ROW);
    let leave = if prefix.is_some() { "Esc close   Backspace all keys" } else { "Esc close" };
    let line = || div().h(px(ROW)).flex().items_center().whitespace_nowrap();
    let column = |rows: &[Row]| {
        let keys = rows.iter().map(|row| line().justify_end().text_color(rgb(ACCENT.get())).child(row.key));
        let does = rows.iter().map(|row| {
            let colour = if row.on { ACCENT.get() } else { TEXT.get() };
            line().text_color(rgb(colour)).child(row.does.clone())
        });
        div()
            .flex()
            .flex_row()
            .gap(px(KEY_GAP))
            .child(div().flex().flex_col().children(keys))
            .child(div().flex().flex_col().children(does))
    };
    div()
        .absolute()
        .right(px(MARGIN))
        .bottom(px(MARGIN))
        .p(px(PADDING))
        .rounded(px(8.0))
        .bg(rgb(BAR.get()))
        .border_1()
        .border_color(rgb(EDGE.get()))
        .shadow_lg()
        .text_size(px(13.5))
        .child(line().text_color(rgb(MUTED.get())).child(title(prefix)))
        .child(div().flex().flex_row().gap(px(COLUMN_GAP)).children(rows.chunks(in_column).map(column)))
        .child(line().text_size(px(12.0)).text_color(rgb(MUTED.get())).child(leave))
}

/// How many of `count` rows go in a column `room` points high.
fn per_column(count: usize, room: f32) -> usize {
    ((room / ROW).max(1.0) as usize).min(count).max(1)
}

#[cfg(test)]
mod tests {
    use viewer::keys::Key;

    use super::*;
    use crate::keys::Keys;

    const GAME: Selected = Selected { kind: Kind::Game, status: Some(Status::Paused), plays: true };

    /// Whether `key` after `prefix` does something.
    fn works(prefix: char, key: char) -> bool {
        let mut keys = Keys::default();
        keys.press(Key::Char(prefix));
        keys.press(Key::Char(key)).is_some()
    }

    #[test]
    fn a_group_lists_exactly_the_letters_that_work() {
        for prefix in ['f', 't', 'o', 'm', 'g'] {
            let mut listed: Vec<char> = rows(Some(prefix), Some(GAME), &Shelf::default())
                .iter()
                .map(|row| row.key.chars().next().unwrap())
                .collect();
            listed.sort();
            let working: Vec<char> = ('A'..='z').filter(|&key| works(prefix, key)).collect();
            assert_eq!(listed, working, "after {prefix}");
        }
    }

    #[test]
    fn what_is_on_now_is_marked() {
        let on = |prefix, shelf: &Shelf| -> Vec<String> {
            rows(Some(prefix), Some(GAME), shelf).into_iter().filter(|row| row.on).map(|row| row.does).collect()
        };
        let shelf = Shelf { status: Some(Status::Current), ..Shelf::default() };
        assert_eq!(on('f', &shelf), ["current"]);
        assert_eq!(on('f', &Shelf::default()), ["every status"]);
        assert_eq!(on('t', &shelf), ["everything"]);
        assert_eq!(on('o', &shelf), ["date"]);
        assert_eq!(on('m', &shelf), ["paused"]);
    }

    #[test]
    fn keys_for_a_record_show_only_where_they_work() {
        let keys = |selected| -> Vec<&str> {
            rows(None, selected, &Shelf::default()).into_iter().map(|row| row.key).collect()
        };
        assert!(keys(Some(GAME)).contains(&"p") && !keys(Some(GAME)).contains(&"+ -"));
        let book = Selected { kind: Kind::Book, plays: false, ..GAME };
        assert!(keys(Some(book)).contains(&"+ -") && !keys(Some(book)).contains(&"p"));
        assert!(["m", "s", "Enter"].iter().all(|key| !keys(None).contains(key)));
    }

    #[test]
    fn a_low_window_gets_more_columns() {
        assert_eq!(per_column(16, 1000.0), 16);
        assert_eq!(per_column(16, 8.5 * ROW), 8);
        assert_eq!(per_column(16, -5.0), 1);
    }
}
