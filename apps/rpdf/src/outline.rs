//! The table of contents: moving between its headings with `]]`, `[[`, `][`
//! and `[]`, which section the window is in, and the panel `t` opens to browse
//! it. Where each heading sits on screen depends on the zoom and the turn, so
//! the window measures that and passes it in as `places`: each heading's
//! distance from the top of the column of pages, or `None` for one that leads
//! nowhere.

use std::ops::Range;

use crate::document::Heading;
use crate::keys::Key;

/// A heading this close to the top of the window, in points, is where the
/// window is: `]]` goes past it and `[[` goes before it.
const NEAR: f32 = 1.0;

/// Rows the panel moves for Ctrl+D and Ctrl+U before it knows its height.
const ROWS_BEFORE_DRAWN: usize = 20;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outline {
    headings: Vec<Heading>,
}

impl Outline {
    pub fn new(headings: Vec<Heading>) -> Self {
        Self { headings }
    }

    pub fn is_empty(&self) -> bool {
        self.headings.is_empty()
    }

    pub fn len(&self) -> usize {
        self.headings.len()
    }

    pub fn heading(&self, index: usize) -> &Heading {
        &self.headings[index]
    }

    /// Headings come in the outline's order, so children follow their parent.
    pub fn has_children(&self, index: usize) -> bool {
        self.headings.get(index + 1).is_some_and(|next| next.parent == Some(index))
    }

    fn is_inside(&self, index: usize, ancestor: usize) -> bool {
        let mut parent = self.headings[index].parent;
        while let Some(index) = parent {
            if index == ancestor {
                return true;
            }
            parent = self.headings[index].parent;
        }
        false
    }

    /// The heading `count` on from the window's top at `top`, or back when
    /// `count` is negative, going by where headings sit rather than the
    /// outline's order, which a careless program may have written out of
    /// order. `from` is the heading last jumped to while the window still
    /// shows it where the jump put it: near the end the window cannot scroll a
    /// heading to its top, and counting from that heading keeps `]]` moving.
    /// A count past the last heading stops at it; `None` when there is no
    /// heading that way at all.
    pub fn step(
        &self,
        places: &[Option<f32>],
        top: f32,
        from: Option<usize>,
        count: i32,
        top_level: bool,
    ) -> Option<usize> {
        let mut order: Vec<usize> = (0..self.headings.len())
            .filter(|&index| places[index].is_some() && (!top_level || self.headings[index].level == 0))
            .collect();
        let place = |index: usize| places[index].unwrap_or_default();
        order.sort_by(|&a, &b| place(a).total_cmp(&place(b)).then(a.cmp(&b)));
        let steps = count.unsigned_abs() as usize;
        if steps == 0 {
            return None;
        }
        let at = from.and_then(|from| order.iter().position(|&index| index == from));
        let target = if count > 0 {
            let first = match at {
                Some(at) => at + 1,
                None => order.partition_point(|&index| place(index) <= top + NEAR),
            };
            (first < order.len()).then(|| (first + steps - 1).min(order.len() - 1))
        } else {
            let first = match at {
                Some(at) => at.checked_sub(1),
                None => order.partition_point(|&index| place(index) < top - NEAR).checked_sub(1),
            };
            first.map(|first| first.saturating_sub(steps - 1))
        };
        target.map(|position| order[position])
    }

    /// The heading whose section the window's top at `top` is in: the last one
    /// at or above it, or `from`, the heading last jumped to while still shown
    /// where the jump put it.
    pub fn current(&self, places: &[Option<f32>], top: f32, from: Option<usize>) -> Option<usize> {
        if let Some(from) = from.filter(|&from| from < self.headings.len()) {
            return Some(from);
        }
        (0..self.headings.len())
            .filter_map(|index| Some((index, places[index]?)))
            .filter(|(_, place)| *place <= top + NEAR)
            .max_by(|(a, place_a), (b, place_b)| place_a.total_cmp(place_b).then(a.cmp(b)))
            .map(|(index, _)| index)
    }

    /// The heading for the status line: its chapter, then itself when it is
    /// deeper, as in "Methods · Samples".
    pub fn trail(&self, index: usize) -> String {
        let mut top = index;
        while let Some(parent) = self.headings[top].parent {
            top = parent;
        }
        let title = &self.headings[index].title;
        if top == index { title.clone() } else { format!("{} · {title}", self.headings[top].title) }
    }
}

/// What a key pressed in the panel asks of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentsAction {
    Jump(usize),
    Close,
}

/// The panel that lists the table of contents: which heading is selected,
/// which headings are unfolded to show the ones under them, and which rows
/// are scrolled into view.
#[derive(Debug, Clone, PartialEq)]
pub struct Contents {
    selected: usize,
    open: Vec<bool>,
    after_g: bool,
    first_row: usize,
    /// Rows that fit in the panel, as last drawn.
    page_rows: usize,
    /// Whether the rows follow the selection; the mouse wheel lets them go.
    follow: bool,
}

impl Contents {
    /// Opens on `current`, unfolded down to it, so the panel starts where the
    /// reader is.
    pub fn new(outline: &Outline, current: Option<usize>) -> Self {
        let mut open = vec![false; outline.len()];
        let selected = current.unwrap_or(0);
        let mut parent = outline.headings.get(selected).and_then(|heading| heading.parent);
        while let Some(index) = parent {
            open[index] = true;
            parent = outline.headings[index].parent;
        }
        Self { selected, open, after_g: false, first_row: 0, page_rows: ROWS_BEFORE_DRAWN, follow: true }
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn is_open(&self, index: usize) -> bool {
        self.open[index]
    }

    /// The headings shown, in order: those whose every parent is unfolded.
    pub fn rows(&self, outline: &Outline) -> Vec<usize> {
        let mut rows = Vec::new();
        let mut index = 0;
        while index < outline.len() {
            rows.push(index);
            index = if self.open[index] { index + 1 } else { self.past(outline, index) };
        }
        rows
    }

    /// The index after `index` and all the headings under it.
    fn past(&self, outline: &Outline, index: usize) -> usize {
        let level = outline.headings[index].level;
        (index + 1..outline.len()).find(|&next| outline.headings[next].level <= level).unwrap_or(outline.len())
    }

    /// `g` waiting for a second `g`, for the status line.
    pub fn pending(&self) -> &'static str {
        if self.after_g { "g" } else { "" }
    }

    pub fn press(&mut self, outline: &Outline, key: Key) -> Option<ContentsAction> {
        self.follow = true;
        if std::mem::take(&mut self.after_g) {
            if key == Key::Char('g') {
                self.select_row(outline, 0);
            }
            return None;
        }
        let rows = self.rows(outline);
        let row = rows.iter().position(|&index| index == self.selected).unwrap_or(0) as isize;
        let half = (self.page_rows / 2).max(1) as isize;
        let whole = self.page_rows.max(1) as isize;
        match key {
            Key::Char('j') | Key::Down => self.select_row(outline, row + 1),
            Key::Char('k') | Key::Up => self.select_row(outline, row - 1),
            Key::Ctrl('d') => self.select_row(outline, row + half),
            Key::Ctrl('u') => self.select_row(outline, row - half),
            Key::Ctrl('f') | Key::PageDown | Key::Space => self.select_row(outline, row + whole),
            Key::Ctrl('b') | Key::PageUp | Key::ShiftSpace => self.select_row(outline, row - whole),
            Key::Char('g') => self.after_g = true,
            Key::Home => self.select_row(outline, 0),
            Key::Char('G') | Key::End => self.select_row(outline, isize::MAX),
            Key::Char('l') | Key::Right => {
                if !self.open[self.selected] && outline.has_children(self.selected) {
                    self.open[self.selected] = true;
                } else if outline.has_children(self.selected) {
                    self.selected += 1;
                }
            }
            Key::Char('h') | Key::Left => {
                if self.open[self.selected] {
                    self.open[self.selected] = false;
                } else if let Some(parent) = outline.headings[self.selected].parent {
                    self.selected = parent;
                }
            }
            Key::Enter => {
                if outline.headings[self.selected].page.is_some() {
                    return Some(ContentsAction::Jump(self.selected));
                }
                // A heading that leads nowhere can at least show what is under it.
                self.toggle(outline, self.selected);
            }
            Key::Char('t' | 'q') | Key::Escape => return Some(ContentsAction::Close),
            _ => {}
        }
        None
    }

    fn select_row(&mut self, outline: &Outline, row: isize) {
        let rows = self.rows(outline);
        if let Some(last) = rows.len().checked_sub(1) {
            self.selected = rows[row.clamp(0, last as isize) as usize];
        }
    }

    /// Selects a heading, as a click does.
    pub fn select(&mut self, index: usize) {
        self.selected = index;
    }

    /// Folds or unfolds `index`. Folding away the selected heading selects
    /// the one it was folded into.
    pub fn toggle(&mut self, outline: &Outline, index: usize) {
        if !outline.has_children(index) {
            return;
        }
        self.open[index] = !self.open[index];
        if !self.open[index] && outline.is_inside(self.selected, index) {
            self.selected = index;
        }
    }

    /// Scrolls by `rows`, as the mouse wheel does, leaving the selection where it is.
    pub fn scroll(&mut self, rows: isize) {
        self.follow = false;
        self.first_row = self.first_row.saturating_add_signed(rows);
    }

    /// The rows to draw when `page_rows` fit: by positions in `rows()`, moved
    /// to show the selection after a key, and never past the end.
    pub fn view(&mut self, outline: &Outline, page_rows: usize) -> Range<usize> {
        let page_rows = page_rows.max(1);
        self.page_rows = page_rows;
        let rows = self.rows(outline);
        if self.follow
            && let Some(row) = rows.iter().position(|&index| index == self.selected)
        {
            self.first_row = self.first_row.clamp(row.saturating_sub(page_rows - 1), row);
        }
        self.first_row = self.first_row.min(rows.len().saturating_sub(page_rows));
        self.first_row..(self.first_row + page_rows).min(rows.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A book of two chapters, the second with two sections, the first of
    /// those with a part; and a last heading that leads nowhere.
    fn book() -> Outline {
        let heading =
            |title: &str, level, parent, page| Heading { title: title.to_owned(), level, parent, page, top: None };
        Outline::new(vec![
            heading("Introduction", 0, None, Some(0)),
            heading("Methods", 0, None, Some(1)),
            heading("Samples", 1, Some(1), Some(2)),
            heading("Storage", 2, Some(2), Some(3)),
            heading("Analysis", 1, Some(1), Some(4)),
            heading("Website", 0, None, None),
        ])
    }

    /// Where each heading of `book` sits: a hundred points per page.
    fn places() -> Vec<Option<f32>> {
        vec![Some(0.0), Some(100.0), Some(200.0), Some(300.0), Some(400.0), None]
    }

    fn step(top: f32, from: Option<usize>, count: i32, top_level: bool) -> Option<usize> {
        book().step(&places(), top, from, count, top_level)
    }

    #[test]
    fn doubled_brackets_go_between_chapters_and_mixed_ones_between_all_headings() {
        assert_eq!(step(0.0, None, 1, true), Some(1));
        assert_eq!(step(100.0, None, 1, true), None, "Methods is the last chapter that leads somewhere");
        assert_eq!(step(100.0, None, 1, false), Some(2));
        assert_eq!(step(250.0, None, 1, false), Some(3));
    }

    #[test]
    fn going_back_from_inside_a_section_goes_to_its_start_first() {
        assert_eq!(step(250.0, None, -1, true), Some(1));
        assert_eq!(step(250.0, None, -1, false), Some(2));
        assert_eq!(step(200.0, None, -1, false), Some(1), "at Samples itself, back goes before it");
        assert_eq!(step(0.0, None, -1, false), None);
    }

    #[test]
    fn a_count_moves_that_many_headings_and_stops_at_the_last() {
        assert_eq!(step(0.0, None, 3, false), Some(3));
        assert_eq!(step(0.0, None, 99, false), Some(4));
        assert_eq!(step(400.0, None, -2, false), Some(2));
        assert_eq!(step(400.0, None, -99, false), Some(0));
    }

    #[test]
    fn a_heading_the_window_cannot_scroll_to_the_top_still_counts_as_passed() {
        // The window is stuck at 350, short of Analysis at 400, after jumping there.
        assert_eq!(step(350.0, Some(4), 1, false), None);
        assert_eq!(step(350.0, Some(4), -1, false), Some(3));
        assert_eq!(step(350.0, None, 1, false), Some(4), "without the jump, Analysis is still ahead");
    }

    #[test]
    fn a_jump_to_a_section_then_a_chapter_key_goes_by_place() {
        assert_eq!(step(200.0, Some(2), 1, true), None);
        assert_eq!(step(200.0, Some(2), -1, true), Some(1));
    }

    #[test]
    fn headings_written_out_of_order_are_visited_by_place() {
        let outline = book();
        let places = vec![Some(300.0), Some(0.0), Some(200.0), Some(100.0), Some(400.0), None];
        assert_eq!(outline.step(&places, 0.0, None, 1, false), Some(3));
        assert_eq!(outline.step(&places, 0.0, None, 1, true), Some(0));
    }

    #[test]
    fn the_current_section_is_the_last_heading_at_or_above_the_top() {
        let outline = book();
        assert_eq!(outline.current(&places(), 250.0, None), Some(2));
        assert_eq!(outline.current(&places(), 99.5, None), Some(1), "within a point counts as there");
        assert_eq!(outline.current(&places(), 350.0, Some(4)), Some(4), "the heading just jumped to");
        let below = vec![Some(50.0), None, None, None, None, None];
        assert_eq!(outline.current(&below, 0.0, None), None, "above the first heading there is none");
    }

    #[test]
    fn a_jump_into_an_older_longer_outline_is_not_the_current_heading() {
        assert_eq!(book().current(&places(), 250.0, Some(40)), Some(2));
    }

    #[test]
    fn the_trail_names_the_chapter_and_the_heading() {
        let outline = book();
        assert_eq!(outline.trail(1), "Methods");
        assert_eq!(outline.trail(3), "Methods · Storage");
    }

    fn press(contents: &mut Contents, keys: &str) -> Option<ContentsAction> {
        keys.chars().map(|key| contents.press(&book(), Key::Char(key))).last().flatten()
    }

    #[test]
    fn the_panel_opens_unfolded_down_to_the_current_heading() {
        let contents = Contents::new(&book(), Some(3));
        assert_eq!(contents.selected(), 3);
        assert_eq!(contents.rows(&book()), [0, 1, 2, 3, 4, 5]);
        let contents = Contents::new(&book(), None);
        assert_eq!(contents.selected(), 0);
        assert_eq!(contents.rows(&book()), [0, 1, 5], "only chapters until one is unfolded");
    }

    #[test]
    fn j_and_k_move_through_the_rows_shown_and_stop_at_the_ends() {
        let mut contents = Contents::new(&book(), None);
        press(&mut contents, "jj");
        assert_eq!(contents.selected(), 5, "the folded sections are skipped");
        press(&mut contents, "j");
        assert_eq!(contents.selected(), 5);
        press(&mut contents, "kkkk");
        assert_eq!(contents.selected(), 0);
        press(&mut contents, "G");
        assert_eq!(contents.selected(), 5);
        press(&mut contents, "gg");
        assert_eq!(contents.selected(), 0);
    }

    #[test]
    fn l_unfolds_then_goes_in_and_h_folds_then_goes_out() {
        let mut contents = Contents::new(&book(), None);
        press(&mut contents, "jl");
        assert_eq!((contents.selected(), contents.is_open(1)), (1, true));
        press(&mut contents, "l");
        assert_eq!(contents.selected(), 2);
        press(&mut contents, "l");
        assert_eq!((contents.selected(), contents.is_open(2)), (2, true));
        press(&mut contents, "h");
        assert_eq!((contents.selected(), contents.is_open(2)), (2, false));
        press(&mut contents, "h");
        assert_eq!(contents.selected(), 1);
        press(&mut contents, "h");
        assert_eq!(contents.rows(&book()), [0, 1, 5]);
        press(&mut contents, "kl");
        assert_eq!(contents.selected(), 0, "a heading with nothing under it stays as it is");
    }

    #[test]
    fn enter_jumps_and_t_q_and_escape_close() {
        let mut contents = Contents::new(&book(), Some(3));
        assert_eq!(contents.press(&book(), Key::Enter), Some(ContentsAction::Jump(3)));
        assert_eq!(press(&mut contents, "t"), Some(ContentsAction::Close));
        assert_eq!(press(&mut contents, "q"), Some(ContentsAction::Close));
        assert_eq!(contents.press(&book(), Key::Escape), Some(ContentsAction::Close));
    }

    #[test]
    fn enter_on_a_heading_that_leads_nowhere_does_not_jump() {
        let mut contents = Contents::new(&book(), Some(5));
        assert_eq!(contents.press(&book(), Key::Enter), None);
    }

    #[test]
    fn folding_away_the_selection_selects_the_folded_heading() {
        let mut contents = Contents::new(&book(), Some(3));
        contents.toggle(&book(), 1);
        assert_eq!(contents.selected(), 1);
        assert_eq!(contents.rows(&book()), [0, 1, 5]);
        contents.toggle(&book(), 0);
        assert_eq!(contents.rows(&book()), [0, 1, 5], "a heading with nothing under it does not fold");
    }

    #[test]
    fn the_view_follows_the_selection_until_the_wheel_moves_it() {
        let mut contents = Contents::new(&book(), Some(3));
        assert_eq!(contents.view(&book(), 2), 2..4, "row 3 is the last of two shown");
        press(&mut contents, "gg");
        assert_eq!(contents.view(&book(), 2), 0..2);
        contents.scroll(10);
        assert_eq!(contents.view(&book(), 2), 4..6, "the wheel stops at the end");
        press(&mut contents, "j");
        assert_eq!(contents.view(&book(), 2), 1..3, "a key brings the selection back");
    }

    #[test]
    fn half_and_whole_pages_of_rows_use_the_drawn_height() {
        let mut contents = Contents::new(&book(), Some(3));
        contents.view(&book(), 4);
        press(&mut contents, "gg");
        contents.press(&book(), Key::Ctrl('d'));
        assert_eq!(contents.selected(), 2);
        contents.press(&book(), Key::PageDown);
        assert_eq!(contents.selected(), 5);
        contents.press(&book(), Key::Ctrl('u'));
        assert_eq!(contents.selected(), 3);
    }
}
