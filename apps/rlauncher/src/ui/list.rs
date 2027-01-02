//! Which row of a list is selected, and the keys that move it.

use eframe::egui::{self, Key, Modifiers};

/// Rows moved by Page Up and Page Down.
const PAGE_ROWS: isize = 6;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Selection {
    pub index: usize,
    /// Set when the selection moved by keyboard, so the list scrolls to it.
    pub scroll_pending: bool,
    /// Set when the list is a new one, so its highlight does not glide there
    /// from a row of the old one.
    pub jumped: bool,
}

impl Selection {
    pub fn reset(&mut self) {
        self.index = 0;
        self.scroll_pending = true;
        self.jumped = true;
    }

    /// Moves by `rows`. One step past either end wraps round to the other;
    /// a page step stops at the end instead.
    pub fn step(&mut self, rows: isize, length: usize) {
        if length == 0 {
            return self.reset();
        }
        let (last, target) = (length as isize - 1, self.index as isize + rows);
        let is_single_step = rows.abs() == 1;
        self.index = match target {
            target if target < 0 && is_single_step => last,
            target if target > last && is_single_step => 0,
            target => target.clamp(0, last),
        } as usize;
        self.scroll_pending = true;
    }

    /// Call once the list is drawn: it has scrolled and its highlight is on
    /// its way.
    pub fn drawn(&mut self) {
        self.scroll_pending = false;
        self.jumped = false;
    }

    /// Keeps the selection on a row after the list shrank.
    pub fn clamp(&mut self, length: usize) {
        self.index = self.index.min(length.saturating_sub(1));
    }
}

/// Reads and uses up the navigation keys pressed this frame: the arrows,
/// Ctrl+N/P and Ctrl+J/K for one row, Page Up and Page Down for several.
/// Returns how many rows to move.
pub fn rows_to_move(ctx: &egui::Context) -> isize {
    let down = [(Modifiers::NONE, Key::ArrowDown), (Modifiers::CTRL, Key::N), (Modifiers::CTRL, Key::J)];
    let up = [(Modifiers::NONE, Key::ArrowUp), (Modifiers::CTRL, Key::P), (Modifiers::CTRL, Key::K)];
    let pressed = |keys: &[(Modifiers, Key)]| {
        let count = |&(modifiers, key)| ctx.input_mut(|input| input.count_and_consume_key(modifiers, key));
        keys.iter().map(count).sum::<usize>() as isize
    };
    let pages = pressed(&[(Modifiers::NONE, Key::PageDown)]) - pressed(&[(Modifiers::NONE, Key::PageUp)]);
    pressed(&down) - pressed(&up) + pages * PAGE_ROWS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(index: usize) -> Selection {
        Selection { index, ..Selection::default() }
    }

    #[test]
    fn single_steps_move_and_wrap_at_both_ends() {
        let mut selection = at(0);
        selection.step(1, 3);
        assert_eq!(selection.index, 1);
        selection.step(-1, 3);
        selection.step(-1, 3);
        assert_eq!(selection.index, 2, "up from the top wraps to the bottom");
        selection.step(1, 3);
        assert_eq!(selection.index, 0, "down from the bottom wraps to the top");
        assert!(selection.scroll_pending);
    }

    #[test]
    fn page_steps_stop_at_the_ends() {
        let mut selection = at(1);
        selection.step(PAGE_ROWS, 4);
        assert_eq!(selection.index, 3);
        selection.step(-PAGE_ROWS, 4);
        assert_eq!(selection.index, 0);
    }

    #[test]
    fn an_empty_list_keeps_the_selection_at_zero() {
        let mut selection = at(5);
        selection.step(1, 0);
        assert_eq!(selection.index, 0);
        selection.step(-1, 0);
        assert_eq!(selection.index, 0);
    }

    #[test]
    fn only_a_new_list_makes_the_highlight_jump() {
        let mut selection = at(0);
        selection.step(1, 3);
        assert!(!selection.jumped);
        selection.reset();
        assert!(selection.jumped && selection.scroll_pending);
        selection.drawn();
        assert!(!selection.jumped && !selection.scroll_pending);
    }

    #[test]
    fn a_single_row_stays_selected() {
        let mut selection = at(0);
        selection.step(1, 1);
        selection.step(-1, 1);
        assert_eq!(selection.index, 0);
    }

    #[test]
    fn clamp_pulls_the_selection_back_onto_the_list() {
        let mut selection = at(9);
        selection.clamp(4);
        assert_eq!(selection.index, 3);
        selection.clamp(0);
        assert_eq!(selection.index, 0);
    }
}
