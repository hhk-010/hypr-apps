//! The grid's arithmetic: how many tiles fit across, where a key moves the
//! cursor, and which thumbnails to fetch first.

use std::ops::Range;

/// A tile is never narrower than this, so a thumbnail can still be made out.
pub const LEAST_TILE: f32 = 220.0;
pub const GAP: f32 = 12.0;
/// Room left and right of the grid.
pub const MARGIN: f32 = 14.0;

/// Tiles across a grid `width` wide.
pub fn columns(width: f32) -> usize {
    let room = (width - 2.0 * MARGIN + GAP).max(0.0);
    ((room / (LEAST_TILE + GAP)).floor() as usize).max(1)
}

/// A tile's width when `columns` share `width`.
pub fn tile_width(width: f32, columns: usize) -> f32 {
    let columns = columns.max(1) as f32;
    ((width - 2.0 * MARGIN - GAP * (columns - 1.0)) / columns).max(1.0)
}

/// The cursor moved by `delta` tiles, stopping at the first and the last, as
/// the plugin's keys did: `j` on the last row but one goes to the last tile.
pub fn step(cursor: usize, delta: isize, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    cursor.saturating_add_signed(delta).min(count - 1)
}

/// The tiles whose thumbnails are wanted, in order: those in the rows on
/// screen, then the rows just below, then those just above, and then, for a
/// short list such as a page of Wallhaven's, the rest.
pub fn wanted(rows: Range<usize>, columns: usize, count: usize, short: bool) -> Vec<usize> {
    let columns = columns.max(1);
    let tiles = |rows: Range<usize>| (rows.start * columns).min(count)..(rows.end * columns).min(count);
    let shown = rows.end.saturating_sub(rows.start).max(1);
    let mut order: Vec<usize> = tiles(rows.clone()).collect();
    order.extend(tiles(rows.end..rows.end + shown));
    order.extend(tiles(rows.start.saturating_sub(2)..rows.start).rev());
    if short {
        order.extend((0..count).filter(|tile| !order.contains(tile)).collect::<Vec<_>>());
    }
    order
}

/// The tiles whose thumbnails are worth keeping while `rows` are on screen:
/// those, and up to `around` tiles before and after them.
pub fn kept(rows: Range<usize>, columns: usize, count: usize, around: usize) -> Range<usize> {
    let columns = columns.max(1);
    let start = (rows.start * columns).saturating_sub(around).min(count);
    let end = (rows.end * columns).saturating_add(around).min(count);
    start..end.max(start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_across_follow_the_width() {
        assert_eq!(columns(100.0), 1);
        assert_eq!(columns(1100.0), 4);
        assert_eq!(columns(1800.0), 7);
        let width = tile_width(1100.0, 4);
        assert!((width * 4.0 + GAP * 3.0 + 2.0 * MARGIN - 1100.0).abs() < 0.01);
    }

    #[test]
    fn moves_stop_at_the_ends() {
        assert_eq!(step(0, -1, 10), 0);
        assert_eq!(step(5, 4, 10), 9);
        assert_eq!(step(9, 1, 10), 9);
        assert_eq!(step(7, -4, 10), 3);
        assert_eq!(step(3, isize::MIN, 10), 0);
        assert_eq!(step(3, isize::MAX, 10), 9);
        assert_eq!(step(3, 1, 0), 0);
    }

    #[test]
    fn the_tiles_on_screen_come_first_then_below_then_above() {
        // Rows 2 and 3 of 4 tiles on screen, of 30 tiles.
        assert_eq!(
            wanted(2..4, 4, 30, false),
            [8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 7, 6, 5, 4, 3, 2, 1, 0]
        );
        assert_eq!(wanted(0..2, 3, 7, true), [0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(wanted(0..1, 3, 8, true), [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn thumbnails_are_kept_only_near_the_rows_on_screen() {
        // Rows 50 to 52 of 4 tiles, of 800: tiles 200 to 211, and 96 either side.
        assert_eq!(kept(50..53, 4, 800, 96), 104..308);
        assert_eq!(kept(0..3, 4, 800, 96), 0..108);
        assert_eq!(kept(198..200, 4, 800, 96), 696..800);
        assert_eq!(kept(0..3, 4, 0, 96), 0..0);
    }
}
