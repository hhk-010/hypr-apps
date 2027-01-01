//! The status line: the page that is open (Games, Books, everything) as a
//! block at its left end, the status it is filtered on and the sort as blocks
//! beside it, then the selected record, and at the right the search and the
//! place in the page. A message or a line being typed takes the record's place, so the
//! page stays in view.

use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{Color32, FontId, Painter, Rect, Ui, pos2, vec2};
use library::record::{Kind, Record, Status};
use viewer::bars::{self, ACCENT, BACKGROUND, BAR, MUTED, PADDING, SELECTED, TEXT};
use viewer::palette::Fixed;

/// Some words in one colour.
pub type Span = (String, Color32);

/// Room between the record and what is at the right.
const GAP: f32 = 16.0;
/// The record's least room: the words at the right give way until it has it.
const LEAST_LEFT: f32 = 260.0;
/// Between the filter's block and the sort's, which have the same fill.
const BLOCK_GAP: f32 = 2.0;

pub enum Left {
    Typed(String),
    Said(String, Color32),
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
pub fn status_colour(status: Option<Status>) -> Color32 {
    let Some(status) = status else { return MUTED.get() };
    let fixed = Fixed(match status {
        Status::Current => 0x7aa2f7,
        Status::Planning => 0xbb9af7,
        Status::Completed => 0x9ece6a,
        Status::Paused => 0xe0af68,
        Status::Dropped => 0xf7768e,
        Status::Repeating => 0x7dcfff,
    });
    let [_, red, green, blue] = fixed.get().to_be_bytes();
    Color32::from_rgb(red, green, blue)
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

fn joined(spans: &[Span], between: &str, font: &FontId, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (index, (words, colour)) in spans.iter().enumerate() {
        if index > 0 {
            job.append(between, 0.0, TextFormat::simple(font.clone(), MUTED.get()));
        }
        job.append(words, 0.0, TextFormat::simple(font.clone(), *colour));
    }
    job.wrap =
        TextWrapping { max_width: width.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    job
}

/// How wide `paint_block` draws `text`.
fn block_width(painter: &Painter, text: &str) -> f32 {
    painter.layout_no_wrap(text.to_owned(), FontId::proportional(13.5), TEXT.get()).size().x + 2.0 * PADDING
}

/// A filled block from `left`, as high as the bar; where it ends.
fn paint_block(painter: &Painter, bar: Rect, left: f32, text: &str, colour: Color32, fill: Color32) -> f32 {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(13.5), colour);
    let block = Rect::from_min_size(pos2(left, bar.top()), vec2(galley.size().x + 2.0 * PADDING, bar.height()));
    painter.rect_filled(block, 0.0, fill);
    painter.galley(block.center() - galley.size() / 2.0, galley, colour);
    block.right()
}

pub fn paint(ui: &Ui, bar: Rect, line: &StatusLine) {
    let painter = ui.painter().with_clip_rect(bar);
    painter.rect_filled(bar, 0.0, BAR.get());
    let mut left = paint_block(&painter, bar, bar.left(), page_name(line.page), BACKGROUND.get(), ACCENT.get());
    if let Some(filter) = line.filter {
        left = paint_block(&painter, bar, left, filter.name(), status_colour(Some(filter)), SELECTED.get());
    }

    let font = FontId::proportional(13.5);
    let right_edge = bar.right() - PADDING;
    let between = "   ";
    let lay_out = |spans: &[Span], between: &str, width: f32| painter.layout_job(joined(spans, between, &font, width));
    let widths: Vec<f32> =
        line.right.iter().map(|span| lay_out(std::slice::from_ref(span), "", f32::INFINITY).size().x + GAP).collect();
    let place = widths.last().copied().unwrap_or_default();
    let after_sort = left + BLOCK_GAP + block_width(&painter, &line.sort);
    if right_edge - after_sort - PADDING - place >= LEAST_LEFT {
        left = paint_block(&painter, bar, left + BLOCK_GAP, &line.sort, TEXT.get(), SELECTED.get());
    }
    let right = &line.right[dropped(&widths, right_edge - left - PADDING)..];
    let right = lay_out(right, between, f32::INFINITY);
    let right_start = right_edge - right.size().x;
    painter.galley(pos2(right_start, bar.center().y - right.size().y / 2.0), right, MUTED.get());

    let (text, colour, typing) = match &line.left {
        Left::Record(spans) => {
            let galley = lay_out(spans, "  ·  ", right_start - GAP - left - PADDING);
            painter.galley(pos2(left + PADDING, bar.center().y - galley.size().y / 2.0), galley, MUTED.get());
            return;
        }
        Left::Typed(text) => (text, TEXT.get(), true),
        Left::Said(text, colour) => (text, *colour, false),
    };
    // The viewers' own line keeps the end of a long typed line in view, and draws the cursor.
    let rest = Rect::from_min_max(pos2(left, bar.top()), pos2((right_start - GAP + PADDING).max(left), bar.bottom()));
    bars::paint_status(ui, rest, bars::Status { left: text.clone(), colour, typing, right: String::new() });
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
