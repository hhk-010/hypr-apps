//! Where each page sits on screen. Pages stand in one column, each centred,
//! with a small gap above, below and between them, all drawn at one scale.
//! Positions are in screen points from the top-left of the whole column.

use std::ops::Range;

use eframe::egui::{Rect, Vec2, pos2, vec2};

use crate::document::{Area, PageSize};

/// Space around and between pages.
pub const GAP: f32 = 10.0;
pub const MIN_SCALE: f32 = 0.05;
pub const MAX_SCALE: f32 = 12.0;

/// Quarter turns clockwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Rotation {
    #[default]
    Upright,
    Right,
    UpsideDown,
    Left,
}

impl Rotation {
    pub fn turned_clockwise(self) -> Self {
        match self {
            Self::Upright => Self::Right,
            Self::Right => Self::UpsideDown,
            Self::UpsideDown => Self::Left,
            Self::Left => Self::Upright,
        }
    }

    pub fn degrees(self) -> u32 {
        match self {
            Self::Upright => 0,
            Self::Right => 90,
            Self::UpsideDown => 180,
            Self::Left => 270,
        }
    }

    /// A quarter turn makes a page as wide as it was tall.
    fn swaps_sides(self) -> bool {
        matches!(self, Self::Right | Self::Left)
    }

    /// A page's size once turned.
    pub fn turn(self, size: PageSize) -> Vec2 {
        if self.swaps_sides() { vec2(size.height, size.width) } else { vec2(size.width, size.height) }
    }

    /// Where `area`, given as fractions of the upright page from its top-left
    /// corner, ends up once the page is turned.
    pub fn turn_area(self, area: Area) -> Area {
        let Area { left, top, right, bottom } = area;
        match self {
            Self::Upright => area,
            Self::Right => Area { left: 1.0 - bottom, top: left, right: 1.0 - top, bottom: right },
            Self::UpsideDown => Area { left: 1.0 - right, top: 1.0 - bottom, right: 1.0 - left, bottom: 1.0 - top },
            Self::Left => Area { left: top, top: 1.0 - right, right: bottom, bottom: 1.0 - left },
        }
    }
}

/// How big the pages are drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zoom {
    /// The widest page fills the window's width.
    FitWidth,
    /// The largest page fits in the window whole.
    FitPage,
    /// Screen points per PDF point.
    Scale(f32),
}

/// A spot in the document that stays put while the pages are resized: a
/// page, and how far down that page as a share of its height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    pub page: usize,
    pub fraction: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pages: Vec<Rect>,
    pub scale: f32,
    /// The whole column; at least as large as the window.
    pub size: Vec2,
}

impl Layout {
    pub fn new(sizes: &[PageSize], rotation: Rotation, zoom: Zoom, window: Vec2) -> Self {
        let turned: Vec<Vec2> = sizes.iter().map(|size| rotation.turn(*size)).collect();
        let widest = turned.iter().map(|size| size.x).fold(0.0, f32::max);
        let tallest = turned.iter().map(|size| size.y).fold(0.0, f32::max);
        let scale = scale_for(zoom, vec2(widest, tallest), window);
        let width = window.x.max(widest * scale + 2.0 * GAP);
        let mut top = GAP;
        let pages = turned
            .iter()
            .map(|size| {
                let size = *size * scale;
                let page = Rect::from_min_size(pos2((width - size.x) / 2.0, top), size);
                top += size.y + GAP;
                page
            })
            .collect();
        Self { pages, scale, size: vec2(width, top.max(window.y)) }
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn page(&self, page: usize) -> Rect {
        self.pages[page]
    }

    /// The pages any part of which lies between `top` and `bottom`.
    pub fn pages_between(&self, top: f32, bottom: f32) -> Range<usize> {
        let first = self.pages.partition_point(|page| page.bottom() < top);
        let end = self.pages.partition_point(|page| page.top() <= bottom);
        first..end.max(first)
    }

    /// The page at height `y`; a gap counts as part of the page below it.
    pub fn page_at(&self, y: f32) -> usize {
        self.pages.partition_point(|page| page.top() - GAP <= y).saturating_sub(1)
    }

    /// Where the column must be scrolled to for `page` to start at the top of
    /// the window, its gap just showing above it.
    pub fn top_of(&self, page: usize) -> f32 {
        self.pages.get(page).map_or(0.0, |rect| rect.top() - GAP)
    }

    pub fn anchor_at(&self, y: f32) -> Anchor {
        if self.pages.is_empty() {
            return Anchor { page: 0, fraction: 0.0 };
        }
        let page = self.page_at(y);
        let rect = self.pages[page];
        Anchor { page, fraction: (y - rect.top()) / rect.height().max(f32::EPSILON) }
    }

    pub fn y_of(&self, anchor: Anchor) -> f32 {
        match self.pages.get(anchor.page) {
            Some(rect) => rect.top() + anchor.fraction * rect.height(),
            None => 0.0,
        }
    }

    /// The furthest the column can scroll in a window of size `window`.
    pub fn max_offset(&self, window: Vec2) -> Vec2 {
        (self.size - window).max(Vec2::ZERO)
    }
}

/// The page's own area, `area`, placed on the page drawn at `page`.
pub fn area_on(page: Rect, area: Area) -> Rect {
    let corner = |x: f32, y: f32| page.min + vec2(x * page.width(), y * page.height());
    Rect::from_min_max(corner(area.left, area.top), corner(area.right, area.bottom))
}

fn scale_for(zoom: Zoom, largest: Vec2, window: Vec2) -> f32 {
    let room = (window - Vec2::splat(2.0 * GAP)).max(Vec2::splat(1.0));
    let fit_width = room.x / largest.x.max(1.0);
    let scale = match zoom {
        Zoom::FitWidth => fit_width,
        Zoom::FitPage => fit_width.min(room.y / largest.y.max(1.0)),
        Zoom::Scale(scale) => scale,
    };
    scale.clamp(MIN_SCALE, MAX_SCALE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LETTER: PageSize = PageSize { width: 612.0, height: 792.0 };
    const WIDE: PageSize = PageSize { width: 792.0, height: 612.0 };
    const WINDOW: Vec2 = vec2(632.0, 500.0);

    fn three_letters(zoom: Zoom) -> Layout {
        Layout::new(&[LETTER; 3], Rotation::Upright, zoom, WINDOW)
    }

    #[test]
    fn fit_width_fills_the_window_less_the_gaps() {
        let layout = three_letters(Zoom::FitWidth);
        assert_eq!(layout.scale, 1.0);
        assert_eq!(layout.page(0), Rect::from_min_size(pos2(GAP, GAP), vec2(612.0, 792.0)));
        assert_eq!(layout.page(1).top(), GAP + 792.0 + GAP);
        assert_eq!(layout.size, vec2(632.0, 3.0 * (792.0 + GAP) + GAP));
    }

    #[test]
    fn fit_page_shows_the_tallest_page_whole() {
        let layout = three_letters(Zoom::FitPage);
        assert_eq!(layout.scale, (500.0 - 2.0 * GAP) / 792.0);
        let page = layout.page(0);
        assert!(page.height() <= WINDOW.y - 2.0 * GAP + 0.01);
        assert!((page.center().x - WINDOW.x / 2.0).abs() < 0.01, "pages are centred");
    }

    #[test]
    fn a_zoomed_page_wider_than_the_window_widens_the_column() {
        let layout = three_letters(Zoom::Scale(2.0));
        assert_eq!(layout.size.x, 2.0 * 612.0 + 2.0 * GAP);
        assert_eq!(layout.page(0).left(), GAP);
        assert_eq!(layout.max_offset(WINDOW).x, layout.size.x - WINDOW.x);
    }

    #[test]
    fn scale_stays_within_its_limits() {
        assert_eq!(three_letters(Zoom::Scale(100.0)).scale, MAX_SCALE);
        assert_eq!(three_letters(Zoom::Scale(0.0)).scale, MIN_SCALE);
        let tiny_window = Layout::new(&[LETTER], Rotation::Upright, Zoom::FitWidth, vec2(1.0, 1.0));
        assert_eq!(tiny_window.scale, MIN_SCALE);
    }

    #[test]
    fn mixed_sizes_share_the_widest_pages_scale() {
        let layout = Layout::new(&[LETTER, WIDE], Rotation::Upright, Zoom::FitWidth, WINDOW);
        assert_eq!(layout.page(1).width(), 612.0);
        assert!(layout.page(0).width() < layout.page(1).width());
    }

    #[test]
    fn a_quarter_turn_swaps_width_and_height() {
        let layout = Layout::new(&[LETTER], Rotation::Right, Zoom::Scale(1.0), WINDOW);
        assert_eq!(layout.page(0).size(), vec2(792.0, 612.0));
        let half_turn = Layout::new(&[LETTER], Rotation::UpsideDown, Zoom::Scale(1.0), WINDOW);
        assert_eq!(half_turn.page(0).size(), vec2(612.0, 792.0));
    }

    #[test]
    fn four_quarter_turns_come_back_upright() {
        let mut rotation = Rotation::Upright;
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(rotation.degrees());
            rotation = rotation.turned_clockwise();
        }
        assert_eq!(rotation, Rotation::Upright);
        assert_eq!(seen, [0, 90, 180, 270]);
    }

    #[test]
    fn turned_areas_follow_the_page_clockwise() {
        // A mark in the top-left corner of the upright page.
        let mark = Area { left: 0.1, top: 0.0, right: 0.3, bottom: 0.2 };
        assert_eq!(Rotation::Upright.turn_area(mark), mark);
        let right = Rotation::Right.turn_area(mark);
        assert!(right.left >= 0.8 && right.top < 0.5, "turned right it sits top-right: {right:?}");
        let upside_down = Rotation::UpsideDown.turn_area(mark);
        assert!(upside_down.left > 0.5 && upside_down.top >= 0.8, "bottom-right: {upside_down:?}");
        let left = Rotation::Left.turn_area(mark);
        assert!(left.left < 0.5 && left.top > 0.5, "bottom-left: {left:?}");
        for turned in [right, upside_down, left] {
            assert!(turned.left < turned.right && turned.top < turned.bottom, "{turned:?}");
        }
    }

    #[test]
    fn areas_are_placed_on_the_drawn_page() {
        let page = Rect::from_min_size(pos2(100.0, 50.0), vec2(200.0, 400.0));
        let area = Area { left: 0.5, top: 0.25, right: 1.0, bottom: 0.5 };
        assert_eq!(area_on(page, area), Rect::from_min_max(pos2(200.0, 150.0), pos2(300.0, 250.0)));
    }

    #[test]
    fn pages_between_finds_what_the_window_shows() {
        let layout = three_letters(Zoom::FitWidth);
        assert_eq!(layout.pages_between(0.0, 500.0), 0..1);
        let second_top = layout.page(1).top();
        assert_eq!(layout.pages_between(second_top - 20.0, second_top + 10.0), 0..2);
        assert_eq!(layout.pages_between(second_top + 1.0, second_top + 50.0), 1..2);
        assert_eq!(layout.pages_between(10_000.0, 11_000.0), 3..3);
    }

    #[test]
    fn page_at_counts_a_gap_as_the_page_below() {
        let layout = three_letters(Zoom::FitWidth);
        assert_eq!(layout.page_at(0.0), 0);
        assert_eq!(layout.page_at(layout.page(1).top() - 1.0), 1);
        assert_eq!(layout.page_at(layout.page(0).bottom() - 1.0), 0);
        assert_eq!(layout.page_at(1e9), 2);
        assert_eq!(layout.top_of(1), layout.page(1).top() - GAP);
    }

    #[test]
    fn an_anchor_keeps_its_place_across_a_zoom() {
        let before = three_letters(Zoom::FitWidth);
        let y = before.page(1).top() + 0.25 * before.page(1).height();
        let anchor = before.anchor_at(y);
        assert_eq!(anchor.page, 1);
        assert!((anchor.fraction - 0.25).abs() < 1e-4);
        let after = three_letters(Zoom::Scale(2.5));
        let page = after.page(1);
        assert!((after.y_of(anchor) - (page.top() + 0.25 * page.height())).abs() < 1e-3);
    }

    #[test]
    fn an_empty_document_has_an_empty_column() {
        let layout = Layout::new(&[], Rotation::Upright, Zoom::FitWidth, WINDOW);
        assert_eq!(layout.page_count(), 0);
        assert_eq!(layout.pages_between(0.0, 500.0), 0..0);
        assert_eq!(layout.page_at(100.0), 0);
        assert_eq!(layout.anchor_at(100.0), Anchor { page: 0, fraction: 0.0 });
        assert_eq!(layout.y_of(Anchor { page: 3, fraction: 0.5 }), 0.0);
        assert_eq!(layout.max_offset(WINDOW), Vec2::ZERO);
    }
}
