//! What to send so that the terminal shows a picture: only the cells that
//! changed since the last one, shade by shade, as naming a colour takes more
//! bytes than the character in it.

use std::io::Write;

use crate::colours::{NOTE, Shades};
use crate::rain::{Cell, EMPTY};

/// The terminal shows what is between these two at once, never half of it.
const START: &[u8] = b"\x1b[?2026h";
const END: &[u8] = b"\x1b[?2026l";
const CLEAR: &[u8] = b"\x1b[0m\x1b[2J";

#[derive(Default)]
pub struct Screen {
    width: usize,
    shown: Vec<Cell>,
    clear: bool,
    /// The changed cells of each shade, kept to be filled again.
    changed: Vec<Vec<usize>>,
}

impl Screen {
    /// The next picture is drawn whole: its size or the colours are new.
    pub fn start_over(&mut self, width: usize) {
        self.width = width;
        self.shown.clear();
        self.clear = true;
    }

    /// Adds nothing to `out` when nothing changed.
    pub fn draw(&mut self, picture: &[Cell], shades: &Shades, out: &mut Vec<u8>) {
        self.shown.resize(picture.len(), EMPTY);
        self.changed.resize(usize::from(NOTE) + 1, Vec::new());
        let mut any = self.clear;
        for (at, (shown, cell)) in self.shown.iter_mut().zip(picture).enumerate() {
            if shown != cell {
                *shown = *cell;
                self.changed[usize::from(cell.shade)].push(at);
                any = true;
            }
        }
        if !any {
            return;
        }
        out.extend_from_slice(START);
        if std::mem::take(&mut self.clear) {
            out.extend_from_slice(CLEAR);
        }
        for (shade, places) in (0u8..).zip(&mut self.changed) {
            if places.is_empty() {
                continue;
            }
            out.extend_from_slice(shades.of(shade).as_bytes());
            let mut cursor = None;
            for at in places.drain(..) {
                if cursor != Some(at) {
                    // Writing into a Vec cannot fail.
                    let _ = write!(out, "\x1b[{};{}H", at / self.width + 1, at % self.width + 1);
                }
                let _ = write!(out, "{}", picture[at].character);
                // At the end of a row the cursor stays in the last cell.
                cursor = Some(at + 1).filter(|next| next % self.width != 0);
            }
        }
        out.extend_from_slice(END);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colours::{FIRST, Terminal};
    use crate::config::Look;

    fn drawn(screen: &mut Screen, picture: &[Cell]) -> String {
        let mut out = Vec::new();
        screen.draw(picture, &Shades::new(&Terminal::default(), &Look::default()), &mut out);
        String::from_utf8(out).unwrap()
    }

    fn cell(character: char, shade: u8) -> Cell {
        Cell { character, shade }
    }

    #[test]
    fn only_what_changed_is_sent() {
        let mut screen = Screen::default();
        screen.start_over(3);
        let mut picture = vec![EMPTY; 6];
        picture[4] = cell('ｱ', 3);
        assert!(drawn(&mut screen, &picture).contains("\x1b[2J"));
        assert_eq!(drawn(&mut screen, &picture), "");

        picture[4] = EMPTY;
        assert_eq!(drawn(&mut screen, &picture), "\x1b[?2026h\x1b[0m\x1b[2;2H \x1b[?2026l");
    }

    #[test]
    fn a_shade_is_named_once_and_neighbours_need_no_move() {
        let mut screen = Screen::default();
        screen.start_over(3);
        let picture = [cell('a', 2), cell('b', 2), cell('c', FIRST), cell('d', 2), EMPTY, EMPTY];
        let sent = drawn(&mut screen, &picture);
        assert_eq!(sent.matches("38;2").count(), 2);
        assert!(sent.contains("\x1b[1;1Hab\x1b[2;1Hd"), "{sent:?}");
    }

    #[test]
    fn the_cursor_is_moved_at_each_new_row() {
        let mut screen = Screen::default();
        screen.start_over(2);
        let sent = drawn(&mut screen, &[cell('a', 2), cell('b', 2), cell('c', 2), cell('d', 2)]);
        assert!(sent.contains("\x1b[1;1Hab\x1b[2;1Hcd"), "{sent:?}");
    }
}
