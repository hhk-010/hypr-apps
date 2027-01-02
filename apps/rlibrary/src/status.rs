//! The status line: the page that is open (Games, Books, everything) as a
//! block at its left end, the status it is filtered on and the sort as blocks
//! beside it, then the selected record, and at the right the search and the
//! place in the page. A message or a line being typed takes the record's place, so the
//! page stays in view.

use gpui::prelude::*;
use gpui::{Div, HighlightStyle, StyledText, Window, div, px, rgb};
use library::record::{Kind, Record, Status};
use viewer::bars::{PADDING, STATUS_HEIGHT};
use viewer::gpui::{Status as Said, status_line};
use viewer::palette::{ACCENT, BACKGROUND, BAR, Fixed, MUTED, SELECTED, TEXT};

/// Some words in one colour.
pub type Span = (String, u32);

const TEXT_SIZE: f32 = 13.5;
/// Between the words at the right, and between them and the record.
const GAP: f32 = 16.0;
/// The record's least room: the words at the right give way until it has it.
const LEAST_LEFT: f32 = 260.0;
/// Between the filter's block and the sort's, which have the same fill.
const BLOCK_GAP: f32 = 2.0;

pub enum Left {
    Typed(String),
    Said(String, u32),
    Record(Vec<Span>),
}

pub struct StatusLine {
    pub page: Option<Kind>,
    pub filter: Option<Status>,
    /// The sort in words; a narrow window leaves it out.
    pub sort: String,
    pub left: Left,
    /// The least needed first, as a narrow window drops them from the front.
    pub right: Vec<Span>,
}

/// The name of the page that shows `kind`, as the vault names its folder.
pub fn page_name(kind: Option<Kind>) -> &'static str {
    kind.map_or("Everything", Kind::folder)
}

/// The colour a status is written in, so records can be told apart at a glance.
pub fn status_colour(status: Option<Status>) -> u32 {
    let Some(status) = status else { return MUTED.get() };
    Fixed(match status {
        Status::Current => 0x7aa2f7,
        Status::Planning => 0xbb9af7,
        Status::Completed => 0x9ece6a,
        Status::Paused => 0xe0af68,
        Status::Dropped => 0xf7768e,
        Status::Repeating => 0x7dcfff,
    })
    .get()
}

/// The selected record: its title, its status, then what its kind has to say.
/// Its kind and its status are left out where the blocks beside it say them.
pub fn record_spans(record: &Record, page: Option<Kind>, filter: Option<Status>) -> Vec<Span> {
    let mut spans = vec![(record.title.clone(), TEXT.get())];
    if filter.is_none() {
        let status = record.status.map_or("no status", Status::name);
        spans.push((status.to_owned(), status_colour(record.status)));
    }
    let mut about = Vec::new();
    if page.is_none() {
        about.push(record.kind.name().to_owned());
    }
    if let Some(progress) = record.progress {
        let of = record.total.map(|total| format!(" of {total}")).unwrap_or_default();
        about.push(format!("{progress}{of} {}", record.kind.unit()));
    }
    about.extend(record.details.iter().cloned());
    about.extend(record.started.map(|started| format!("started {started}")));
    about.extend(record.finished.map(|finished| format!("finished {finished}")));
    about.extend(record.repeat.map(|repeat| format!("{repeat}× again")));
    spans.extend(about.into_iter().map(|words| (words, MUTED.get())));
    spans
}

/// How many of the words at the right, `widths` wide, to drop from the front
/// so the left has its least room; the last always stays.
fn dropped(widths: &[f32], room: f32) -> usize {
    let most = widths.len().saturating_sub(1);
    (0..most).find(|&from| room - widths[from..].iter().sum::<f32>() >= LEAST_LEFT).unwrap_or(most)
}

/// Words in their own colours on one line, cut with an ellipsis where the room ends.
pub fn coloured(spans: &[Span], between: &str) -> Div {
    let mut text = String::new();
    let mut colours = Vec::new();
    for (index, (words, colour)) in spans.iter().enumerate() {
        if index > 0 {
            text.push_str(between);
        }
        let start = text.len();
        text.push_str(words);
        colours.push((start..text.len(), HighlightStyle { color: Some(rgb(*colour).into()), ..Default::default() }));
    }
    div().min_w_0().truncate().text_color(rgb(MUTED.get())).child(StyledText::new(text).with_highlights(colours))
}

/// A filled block as high as the bar.
fn block(text: String, colour: u32, fill: u32) -> Div {
    div()
        .flex_none()
        .h_full()
        .flex()
        .items_center()
        .px(px(PADDING))
        .bg(rgb(fill))
        .text_color(rgb(colour))
        .whitespace_nowrap()
        .child(text)
}

/// The status line of a window `width` wide.
pub fn draw(line: StatusLine, width: f32, window: &mut Window) -> Div {
    let style = viewer::gpui::text_style(window);
    let wide = |text: &str| {
        let run = style.to_run(text.len());
        window.text_system().shape_line(text.to_owned().into(), px(TEXT_SIZE), &[run], None).width.as_f32()
    };
    let page = page_name(line.page);
    let mut blocks = wide(page) + 2.0 * PADDING;
    if let Some(filter) = line.filter {
        blocks += wide(filter.name()) + 2.0 * PADDING;
    }
    let widths: Vec<f32> = line.right.iter().map(|(words, _)| wide(words) + GAP).collect();
    let place = widths.last().copied().unwrap_or_default();
    let with_sort = blocks + BLOCK_GAP + wide(&line.sort) + 2.0 * PADDING;
    let sorted = width - with_sort - 2.0 * PADDING - place >= LEAST_LEFT;
    if sorted {
        blocks = with_sort;
    }
    let from = dropped(&widths, width - blocks - 2.0 * PADDING);

    // The viewers' own line keeps the end of a long typed line in view, and draws the cursor.
    let said = |left, colour, typing| status_line(Said { left, colour, typing, right: String::new() }).px_0();
    let left = match line.left {
        Left::Typed(text) => said(text, TEXT.get(), true),
        Left::Said(text, colour) => said(text, colour, false),
        Left::Record(spans) => coloured(&spans, "  ·  "),
    };
    div()
        .flex_none()
        .h(px(STATUS_HEIGHT))
        .flex()
        .flex_row()
        .items_center()
        .bg(rgb(BAR.get()))
        .text_size(px(TEXT_SIZE))
        .child(block(page.to_owned(), BACKGROUND.get(), ACCENT.get()))
        .children(
            line.filter.map(|filter| block(filter.name().to_owned(), status_colour(Some(filter)), SELECTED.get())),
        )
        .when(sorted, |bar| bar.child(block(line.sort, TEXT.get(), SELECTED.get()).ml(px(BLOCK_GAP))))
        .child(left.flex_1().min_w_0().ml(px(PADDING)))
        .child(
            div().flex_none().flex().flex_row().gap(px(GAP)).pl(px(GAP)).pr(px(PADDING)).children(
                line.right
                    .into_iter()
                    .skip(from)
                    .map(|(words, colour)| div().whitespace_nowrap().text_color(rgb(colour)).child(words)),
            ),
        )
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use library::testing::BOOK;

    use super::*;

    fn words(record: &Record, page: Option<Kind>) -> Vec<String> {
        record_spans(record, page, None).into_iter().map(|(words, _)| words).collect()
    }

    #[test]
    fn a_record_says_what_its_kind_has_and_its_kind_only_among_others() {
        let book = Record::parse(Path::new("/v/Dune.md"), BOOK).unwrap();
        assert_eq!(words(&book, Some(Kind::Book))[..4], ["Dune", "current", "120 of 412 pages", "Frank Herbert"]);
        assert_eq!(words(&book, None)[2], "book");
        let game = "---\ntype: game\nplatform:\n  - PC\nhours: 26.5\n---\n";
        let game = Record::parse(Path::new("/v/Sifu.md"), game).unwrap();
        assert_eq!(words(&game, Some(Kind::Game)), ["Sifu", "no status", "PC", "26.5 h"]);
        let filtered = record_spans(&book, Some(Kind::Book), Some(Status::Current));
        assert_eq!(filtered[1].0, "120 of 412 pages");
    }

    #[test]
    fn every_status_has_a_colour_of_its_own() {
        let colours: HashSet<_> = Status::ALL.into_iter().map(|status| status_colour(Some(status))).collect();
        assert_eq!(colours.len(), Status::ALL.len());
    }

    #[test]
    fn a_narrow_window_drops_the_right_from_the_front_but_keeps_the_place() {
        assert_eq!(dropped(&[100.0, 50.0, 40.0], 500.0), 0);
        assert_eq!(dropped(&[100.0, 50.0, 40.0], 400.0), 1);
        assert_eq!(dropped(&[100.0, 50.0, 40.0], 100.0), 2);
        assert_eq!(dropped(&[], 100.0), 0);
    }
}
