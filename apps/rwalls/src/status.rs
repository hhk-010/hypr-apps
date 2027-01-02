//! The status line, in rLibrary's look: the open tab as a block at its left
//! end, what the tab is narrowed to and its sorting as blocks beside it, then
//! the picture under the cursor with its labels, and at the right the search
//! and the place in the grid. A message or a line being typed takes the
//! picture's place, so the blocks stay in view.
//!
//! Each label has a colour of its own, the same on a tile as down here.

use gpui::prelude::*;
use gpui::{Div, div, px, rgb};
use viewer::bars::{PADDING, STATUS_HEIGHT};
use viewer::gpui::{Status, status_line};
use viewer::palette::{ACCENT, BACKGROUND, BAR, Fixed, MUTED, PROBLEM, SELECTED, TEXT};

/// Some words in one colour.
pub type Span = (String, u32);

/// A window narrower than this leaves out every block but the tab's, so the
/// picture keeps some room.
const ROOM_FOR_BLOCKS: f32 = 640.0;

/// What a tile's badge and the status line say about a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    LeftHalf,
    OnScreen,
    Saving,
    Saved,
}

impl Label {
    pub fn words(self) -> &'static str {
        match self {
            Label::LeftHalf => "left half",
            Label::OnScreen => "on screen",
            Label::Saving => "saving…",
            Label::Saved => "saved",
        }
    }

    pub fn colour(self) -> u32 {
        match self {
            Label::LeftHalf => yellow(),
            Label::OnScreen => ACCENT.get(),
            Label::Saving => cyan(),
            Label::Saved => green(),
        }
    }
}

pub fn green() -> u32 {
    Fixed(0x9ece6a).get()
}

pub fn yellow() -> u32 {
    Fixed(0xe0af68).get()
}

pub fn cyan() -> u32 {
    Fixed(0x7dcfff).get()
}

pub fn purple() -> u32 {
    Fixed(0xbb9af7).get()
}

fn blue() -> u32 {
    Fixed(0x7aa2f7).get()
}

/// Wallhaven's general, anime and people, each told apart; several together are one more.
pub fn categories_colour(categories: [bool; 3]) -> u32 {
    match categories {
        [true, false, false] => blue(),
        [false, true, false] => purple(),
        [false, false, true] => yellow(),
        _ => cyan(),
    }
}

/// Wallhaven's word for how safe a picture is, when it is not plain sfw.
pub fn purity_colour(purity: &str) -> u32 {
    if purity == "sketchy" { yellow() } else { PROBLEM.get() }
}

pub enum Left {
    Typed(String),
    Said(String, u32),
    /// The first words give way when there is no room for them all.
    About(Vec<Span>),
}

pub struct StatusLine {
    pub tab: &'static str,
    pub blocks: Vec<Span>,
    pub left: Left,
    pub right: Vec<Span>,
}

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

fn about(spans: Vec<Span>) -> Div {
    let mut row = div().flex_1().min_w_0().flex().flex_row().items_center().px(px(PADDING)).overflow_hidden();
    for (index, (words, colour)) in spans.into_iter().enumerate() {
        if index > 0 {
            row = row.child(div().flex_none().px(px(8.0)).text_color(rgb(MUTED.get())).child("·"));
        }
        let words = div().whitespace_nowrap().text_color(rgb(colour)).child(words);
        row = row.child(if index == 0 { words.min_w_0().truncate() } else { words.flex_none() });
    }
    row
}

/// The status line of a window `width` wide.
pub fn draw(line: StatusLine, width: f32) -> Div {
    let blocks = if width < ROOM_FOR_BLOCKS { Vec::new() } else { line.blocks };
    let said =
        |left, colour, typing| status_line(Status { left, colour, typing, right: String::new() }).flex_1().min_w_0();
    div()
        .flex_none()
        .h(px(STATUS_HEIGHT))
        .flex()
        .flex_row()
        .items_center()
        .bg(rgb(BAR.get()))
        .text_size(px(13.5))
        .child(block(line.tab.to_owned(), BACKGROUND.get(), ACCENT.get()))
        .child(
            // A hair between the blocks, which have the same fill.
            div()
                .flex_none()
                .h_full()
                .flex()
                .flex_row()
                .gap(px(2.0))
                .children(blocks.into_iter().map(|(text, colour)| block(text, colour, SELECTED.get()))),
        )
        .child(match line.left {
            Left::Typed(text) => said(text, TEXT.get(), true),
            Left::Said(text, colour) => said(text, colour, false),
            Left::About(spans) => about(spans),
        })
        .child(
            div().flex_none().flex().flex_row().gap(px(12.0)).pr(px(PADDING)).children(
                line.right
                    .into_iter()
                    .map(|(words, colour)| div().whitespace_nowrap().text_color(rgb(colour)).child(words)),
            ),
        )
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_label_and_every_category_has_a_colour_of_its_own() {
        let labels = [Label::LeftHalf, Label::OnScreen, Label::Saving, Label::Saved];
        assert_eq!(labels.map(Label::colour).into_iter().collect::<HashSet<_>>().len(), labels.len());
        let sets = [[true, false, false], [false, true, false], [false, false, true], [true, true, true]];
        assert_eq!(sets.map(categories_colour).into_iter().collect::<HashSet<_>>().len(), sets.len());
        assert_ne!(purity_colour("sketchy"), purity_colour("nsfw"));
    }
}
