//! What a line being typed looks like: its words with what was understood in
//! them coloured, the cursor, and the list to choose from under or over it.

use std::ops::Range;

use gpui::prelude::*;
use gpui::{ClickEvent, Context, Div, SharedString, Window, div, px, rgb};
use viewer::gpui::faded;
use viewer::palette::{ACCENT, BAR, EDGE, Fixed, MUTED, SELECTED, TEXT};

use crate::app::{TaskWindow, colour_of, priority_colour};
use crate::entry::Part;

/// The most rows of a list shown at once.
const MOST_ROWS: usize = 9;
const ROW: f32 = 26.0;

/// One row of a list, whichever list it is.
pub struct Row {
    pub name: String,
    pub detail: String,
    pub colour: Option<[u8; 3]>,
    pub indented: bool,
    /// The task has it now.
    pub has: bool,
    /// It can be chosen, rather than only read.
    pub takes: bool,
}

pub fn part_colour(part: Part) -> u32 {
    match part {
        Part::Date => Fixed(0x7ecc49).get(),
        Part::Project | Part::Section => ACCENT.get(),
        Part::Label => Fixed(0xff9933).get(),
        Part::Person => Fixed(0xeb96eb).get(),
        Part::Priority(priority) => priority_colour(priority),
        Part::Description => MUTED.get(),
    }
}

/// The text with its parts coloured and the cursor in it, moved along so the
/// cursor stays inside `room`. A line break shows as a mark, this being one line.
pub fn typed_line(
    text: &str,
    cursor: usize,
    parts: &[(Range<usize>, Part)],
    size: f32,
    room: f32,
    window: &mut Window,
) -> Div {
    let shown = |text: &str| SharedString::from(text.replace('\n', "↵"));
    let before = shown(&text[..cursor]);
    let style = viewer::gpui::text_style(window);
    let run = style.to_run(before.len());
    let width = window.text_system().shape_line(before, px(size), &[run], None).width.as_f32();
    let past = (width + 12.0 - room).max(0.0);

    let mut cuts: Vec<usize> = parts.iter().flat_map(|(range, _)| [range.start, range.end]).collect();
    cuts.extend([0, cursor, text.len()]);
    cuts.sort_unstable();
    cuts.dedup();
    let mut line = div().flex().flex_row().items_center().ml(px(-past));
    for (at, from) in cuts.iter().enumerate() {
        if *from == cursor {
            line = line.child(div().flex_none().w(px(1.0)).h(px(17.0)).bg(rgb(TEXT.get())));
        }
        let Some(to) = cuts.get(at + 1) else { break };
        let part = parts.iter().find(|(range, _)| range.contains(from)).map(|(_, part)| part_colour(*part));
        line = line.child(
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_color(rgb(part.unwrap_or(TEXT.get())))
                .when_some(part, |word, colour| word.bg(faded(colour, 0.16)))
                .child(shown(&text[*from..*to])),
        );
    }
    div().flex_1().min_w_0().overflow_hidden().text_size(px(size)).child(line)
}

/// The rows around the chosen one, each of which a click chooses.
pub fn list(
    rows: Vec<Row>,
    chosen: usize,
    choose: fn(&mut TaskWindow, usize, &mut Window, &mut Context<TaskWindow>),
    cx: &mut Context<TaskWindow>,
) -> Div {
    let from = (chosen + 1).saturating_sub(MOST_ROWS).min(rows.len().saturating_sub(MOST_ROWS));
    let more = rows.len().saturating_sub(from + MOST_ROWS);
    let shown = rows.into_iter().enumerate().skip(from).take(MOST_ROWS).map(|(at, row)| {
        let mark = row.colour.map(|colour| div().size(px(8.0)).rounded_full().bg(colour_of(colour)));
        div()
            .id(("choice", at))
            .flex_none()
            .h(px(ROW))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .pl(px(if row.indented { 28.0 } else { 8.0 }))
            .pr(px(8.0))
            .rounded(px(5.0))
            .when(at == chosen && row.takes, |line| line.bg(rgb(SELECTED.get())))
            .when(at != chosen && row.takes, |line| line.hover(|style| style.bg(faded(SELECTED.get(), 0.5))))
            .children(mark)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(if row.takes { TEXT.get() } else { MUTED.get() }))
                    .child(SharedString::from(row.name)),
            )
            .child(
                div().flex_1().min_w_0().truncate().text_color(rgb(MUTED.get())).child(SharedString::from(row.detail)),
            )
            .when(row.has, |line| line.child(div().flex_none().text_color(rgb(ACCENT.get())).child("✓")))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                choose(this, at, window, cx);
                cx.notify();
            }))
    });
    div()
        .flex()
        .flex_col()
        .p(px(4.0))
        .rounded(px(8.0))
        .bg(rgb(BAR.get()))
        .border_1()
        .border_color(rgb(EDGE.get()))
        .text_size(px(13.0))
        .children(shown)
        .when(more > 0, |list| {
            list.child(div().pl(px(8.0)).text_size(px(11.0)).text_color(rgb(MUTED.get())).child(format!("{more} more")))
        })
}
