//! The rain itself: where each drop is and which character stands in each
//! cell. It knows nothing of the terminal; `picture` is what should be seen.

use std::ops::Range;

use fastrand::Rng;

use crate::colours::{FIRST, NOTE, NOTHING, TAIL};

/// A tail's length, as a share of the screen's height.
const TAIL_SHARE: Range<f32> = 0.3..0.9;
const SHORTEST_TAIL: f32 = 4.0;
/// Columns fall at their own pace, this much of the speed.
const PACE: Range<f32> = 0.5..1.5;
/// The share of all characters that turn into another each second.
const TURNING: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub character: char,
    pub shade: u8,
}

pub const EMPTY: Cell = Cell { character: ' ', shade: NOTHING };

#[derive(Debug, Clone, Copy)]
struct Drop {
    /// How many rows it has fallen: its first character is in row `fallen` - 1.
    fallen: f32,
    tail: f32,
}

/// Drops in one column share a pace, so none runs into the one before it.
#[derive(Debug, Clone, Default)]
struct Column {
    drops: Vec<Drop>,
    pace: f32,
    /// Rows until the next drop starts.
    wait: f32,
}

pub struct Rain {
    width: usize,
    height: usize,
    columns: Vec<Column>,
    /// The character in each cell, row by row, lit or not.
    characters: Vec<char>,
    choice: Vec<char>,
    density: u8,
    turning: f32,
    random: Rng,
}

impl Rain {
    /// `choice` is what falls, and must not be empty.
    pub fn new(choice: Vec<char>, density: u8, random: Rng) -> Rain {
        let (columns, characters) = (Vec::new(), Vec::new());
        Rain { width: 0, height: 0, columns, characters, choice, density, turning: 0.0, random }
    }

    /// A column keeps its drops when the window changes, so dragging an edge
    /// does not start the rain over.
    pub fn resize(&mut self, width: usize, height: usize) {
        (self.width, self.height) = (width, height);
        self.columns.truncate(width);
        while self.columns.len() < width {
            // Spread over the first second or two, or all would start in one row.
            let wait = self.random.f32() * height as f32;
            let pace = within(&mut self.random, PACE);
            self.columns.push(Column { drops: Vec::new(), pace, wait });
        }
        self.characters = (0..width * height).map(|_| pick(&mut self.random, &self.choice)).collect();
    }

    /// Everything on screen turns into the new characters at once, so the key
    /// that does it is seen to work.
    pub fn choose(&mut self, choice: Vec<char>) {
        self.choice = choice;
        for character in &mut self.characters {
            *character = pick(&mut self.random, &self.choice);
        }
    }

    /// The waits are drawn again, or a long one would hide the change for
    /// seconds. Drops already falling are left alone.
    pub fn set_density(&mut self, density: u8) {
        self.density = density;
        for column in &mut self.columns {
            let tail = within(&mut self.random, TAIL_SHARE) * self.height as f32;
            let clear = column.drops.last().map_or(0.0, |drop| (drop.tail - drop.fallen).max(0.0));
            column.wait = clear + self.random.f32() * gap(density, tail);
        }
    }

    /// The rain `rows` further on, for a column of middling pace, after
    /// `seconds`.
    pub fn fall(&mut self, rows: f32, seconds: f32) {
        let height = self.height as f32;
        for (at, column) in self.columns.iter_mut().enumerate() {
            let step = rows * column.pace;
            for drop in &mut column.drops {
                let before = drop.fallen as usize;
                drop.fallen += step;
                for row in before..(drop.fallen as usize).min(self.height) {
                    self.characters[row * self.width + at] = pick(&mut self.random, &self.choice);
                }
            }
            column.drops.retain(|drop| drop.fallen - drop.tail < height);
            column.wait -= step;
            if column.wait <= 0.0 {
                if column.drops.is_empty() {
                    column.pace = within(&mut self.random, PACE);
                }
                let tail = (within(&mut self.random, TAIL_SHARE) * height).max(SHORTEST_TAIL);
                column.drops.push(Drop { fallen: 0.0, tail });
                column.wait = tail + gap(self.density, tail) * within(&mut self.random, 0.5..1.5);
            }
        }
        self.turning += self.characters.len() as f32 * TURNING * seconds;
        while self.turning >= 1.0 {
            self.turning -= 1.0;
            let at = self.random.usize(..self.characters.len());
            self.characters[at] = pick(&mut self.random, &self.choice);
        }
    }

    /// What should be on screen, row by row, with `note` over the start of the
    /// last row.
    pub fn picture(&self, note: Option<&str>, picture: &mut Vec<Cell>) {
        picture.clear();
        picture.resize(self.width * self.height, EMPTY);
        for (at, column) in self.columns.iter().enumerate() {
            for drop in &column.drops {
                let end = drop.fallen as usize;
                let start = (drop.fallen - drop.tail).max(0.0).ceil() as usize;
                for row in start..end.min(self.height) {
                    let place = row * self.width + at;
                    let shade = shade((end - 1 - row) as f32, drop.tail);
                    picture[place] = Cell { character: self.characters[place], shade };
                }
            }
        }
        if let (Some(note), Some(last)) = (note, self.height.checked_sub(1)) {
            let row = &mut picture[last * self.width..];
            for (cell, character) in row.iter_mut().zip(format!(" {note} ").chars()) {
                *cell = Cell { character, shade: NOTE };
            }
        }
    }
}

/// The shade of the character `behind` rows after the first of its drop.
fn shade(behind: f32, tail: f32) -> u8 {
    if behind < 1.0 {
        return FIRST;
    }
    let left = 1.0 - behind / tail;
    1 + (left.clamp(0.0, 1.0) * f32::from(TAIL - 1)).round() as u8
}

/// How many empty rows follow a tail, on average, for the density to be the
/// share of the screen that is lit: a tenth less at each step.
fn gap(density: u8, tail: f32) -> f32 {
    let lit = f32::from(density) * 0.09;
    tail * (1.0 / lit - 1.0)
}

fn within(random: &mut Rng, range: Range<f32>) -> f32 {
    range.start + random.f32() * (range.end - range.start)
}

fn pick(random: &mut Rng, choice: &[char]) -> char {
    choice[random.usize(..choice.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rain(width: usize, height: usize, density: u8) -> Rain {
        let mut rain = Rain::new(vec!['a', 'b'], density, Rng::with_seed(7));
        rain.resize(width, height);
        rain
    }

    fn picture(rain: &Rain, note: Option<&str>) -> Vec<Cell> {
        let mut picture = Vec::new();
        rain.picture(note, &mut picture);
        picture
    }

    /// The share of the screen that is lit, once the first drops are through.
    fn lit(density: u8) -> f32 {
        let mut rain = rain(100, 40, density);
        let (mut lit, mut all) = (0, 0);
        for step in 0..3000 {
            rain.fall(0.5, 0.03);
            if step > 1000 && step % 20 == 0 {
                let picture = picture(&rain, None);
                lit += picture.iter().filter(|cell| cell.shade != NOTHING).count();
                all += picture.len();
            }
        }
        lit as f32 / all as f32
    }

    #[test]
    fn the_density_is_the_share_of_the_screen_that_is_lit() {
        for (density, share) in [(1, 0.09), (5, 0.45), (10, 0.9)] {
            assert!((lit(density) - share).abs() < 0.07, "{density}: {}", lit(density));
        }
    }

    #[test]
    fn a_drop_is_bright_at_the_bottom_and_fades_upwards() {
        let mut rain = rain(1, 30, 1);
        rain.columns[0] = Column { drops: vec![Drop { fallen: 20.0, tail: 10.0 }], pace: 1.0, wait: 1000.0 };
        let shades: Vec<u8> = picture(&rain, None).iter().map(|cell| cell.shade).collect();
        assert_eq!(shades[19], FIRST);
        assert!(shades[10..20].is_sorted_by(|above, below| above < below), "{shades:?}");
        assert!(shades[..10].iter().chain(&shades[20..]).all(|shade| *shade == NOTHING), "{shades:?}");
    }

    #[test]
    fn drops_in_a_column_never_meet() {
        let mut rain = rain(60, 30, 10);
        for _ in 0..3000 {
            rain.fall(0.7, 0.03);
            for column in &rain.columns {
                let apart = |pair: &[Drop]| pair[0].fallen - pair[1].fallen >= pair[1].tail.min(pair[0].tail);
                assert!(column.drops.windows(2).all(apart), "{column:?}");
            }
        }
    }

    #[test]
    fn a_character_stays_where_it_is_while_its_drop_moves_on() {
        let mut rain = rain(1, 30, 1);
        rain.columns[0] = Column { drops: vec![Drop { fallen: 5.0, tail: 20.0 }], pace: 1.0, wait: 1000.0 };
        let before = picture(&rain, None);
        // No time passes, so none turns into another.
        rain.fall(3.0, 0.0);
        let after = picture(&rain, None);
        assert!((0..5).all(|row| before[row].character == after[row].character));
        assert_eq!(after[7].shade, FIRST);
    }

    #[test]
    fn new_characters_replace_every_old_one() {
        let mut rain = rain(20, 20, 10);
        rain.fall(15.0, 1.0);
        rain.choose(vec!['1']);
        assert!(picture(&rain, None).iter().all(|cell| matches!(cell.character, '1' | ' ')));
    }

    #[test]
    fn a_note_covers_the_start_of_the_last_row_and_is_cut_at_its_end() {
        let rain = rain(8, 3, 5);
        let row: String = picture(&rain, Some("speed 5"))[16..].iter().map(|cell| cell.character).collect();
        assert_eq!(row, " speed 5");
    }

    #[test]
    fn a_window_of_any_size_can_be_drawn() {
        let mut rain = rain(0, 0, 5);
        for (width, height) in [(0, 0), (1, 1), (0, 5), (5, 0), (200, 2), (3, 90), (2, 2)] {
            rain.resize(width, height);
            for _ in 0..50 {
                rain.fall(1.3, 0.1);
            }
            rain.set_density(9);
            assert_eq!(picture(&rain, Some("note")).len(), width * height);
        }
    }
}
