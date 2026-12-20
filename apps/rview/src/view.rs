//! Where a picture sits in the window: its zoom, its turn, and how far it has
//! been moved. A picture smaller than the window stays in its middle; a larger
//! one can be moved until its edge meets the window's.

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};

/// How large the picture is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zoom {
    /// The whole picture in the window, but never larger than its own pixels,
    /// so a small picture stays sharp.
    Fit,
    /// As wide as the window, larger than its own pixels if need be.
    FitWidth,
    /// Screen pixels per picture pixel: 1 shows the picture's own pixels.
    Scale(f32),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    Upright,
    Right,
    Down,
    Left,
}

impl Rotation {
    pub fn turned_clockwise(self) -> Self {
        match self {
            Self::Upright => Self::Right,
            Self::Right => Self::Down,
            Self::Down => Self::Left,
            Self::Left => Self::Upright,
        }
    }

    pub fn degrees(self) -> u32 {
        match self {
            Self::Upright => 0,
            Self::Right => 90,
            Self::Down => 180,
            Self::Left => 270,
        }
    }

    /// The size of something `size` across once turned.
    pub fn turn(self, size: Vec2) -> Vec2 {
        match self {
            Self::Upright | Self::Down => size,
            Self::Right | Self::Left => vec2(size.y, size.x),
        }
    }

    /// The corners of the picture, as texture coordinates, that land on the
    /// window's top-left, top-right, bottom-right and bottom-left.
    pub fn corners(self) -> [Pos2; 4] {
        let [top_left, top_right, bottom_right, bottom_left] =
            [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
        match self {
            Self::Upright => [top_left, top_right, bottom_right, bottom_left],
            Self::Right => [bottom_left, top_left, top_right, bottom_right],
            Self::Down => [bottom_right, bottom_left, top_left, top_right],
            Self::Left => [top_right, bottom_right, bottom_left, top_left],
        }
    }
}

/// The view of one picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub zoom: Zoom,
    pub rotation: Rotation,
    /// The point of the drawn picture at the window's top-left, in points,
    /// along each side where it is larger than the window.
    pub offset: Vec2,
}

impl Default for View {
    fn default() -> Self {
        Self { zoom: Zoom::Fit, rotation: Rotation::Upright, offset: Vec2::ZERO }
    }
}

/// The smallest and largest zoom, in screen pixels per picture pixel.
const SMALLEST: f32 = 0.01;
const LARGEST: f32 = 64.0;

impl View {
    /// Points per picture pixel, for a picture `pixels` in size drawn in
    /// `window` points with `per_point` screen pixels to a point.
    pub fn scale(&self, pixels: Vec2, window: Vec2, per_point: f32) -> f32 {
        let turned = self.rotation.turn(pixels).max(Vec2::splat(1.0));
        let own_pixels = 1.0 / per_point;
        match self.zoom {
            Zoom::Fit => (window.x / turned.x).min(window.y / turned.y).min(own_pixels),
            Zoom::FitWidth => window.x / turned.x,
            Zoom::Scale(scale) => scale * own_pixels,
        }
    }

    /// The size of the drawn picture, in points.
    pub fn size(&self, pixels: Vec2, window: Vec2, per_point: f32) -> Vec2 {
        self.rotation.turn(pixels) * self.scale(pixels, window, per_point)
    }

    /// Where the picture is drawn, from the window's top-left.
    pub fn rect(&self, pixels: Vec2, window: Vec2, per_point: f32) -> Rect {
        let size = self.size(pixels, window, per_point);
        let along = |size: f32, window: f32, offset: f32| {
            if size <= window { (window - size) / 2.0 } else { -offset.clamp(0.0, size - window) }
        };
        let min = pos2(along(size.x, window.x, self.offset.x), along(size.y, window.y, self.offset.y));
        Rect::from_min_size(min, size)
    }

    /// Keeps the offset inside the picture, after a move or a resize.
    pub fn clamp(&mut self, pixels: Vec2, window: Vec2, per_point: f32) {
        let size = self.size(pixels, window, per_point);
        self.offset = self.offset.clamp(Vec2::ZERO, (size - window).max(Vec2::ZERO));
    }

    /// Changes the zoom or turn while keeping the spot under `at` (from the
    /// window's top-left) where it is, as far as the picture's edges allow.
    pub fn change(&mut self, pixels: Vec2, window: Vec2, per_point: f32, at: Vec2, change: impl FnOnce(&mut Self)) {
        let before = self.rect(pixels, window, per_point);
        let spot = (at.to_pos2() - before.min) / before.size().max(Vec2::splat(f32::EPSILON));
        change(self);
        let after = self.size(pixels, window, per_point);
        self.offset = spot * after - at;
        self.clamp(pixels, window, per_point);
    }

    /// Zooms by `factor` around `at`.
    pub fn zoom_by(&mut self, factor: f32, pixels: Vec2, window: Vec2, per_point: f32, at: Vec2) {
        let scale = self.scale(pixels, window, per_point) * per_point * factor;
        self.change(pixels, window, per_point, at, |view| view.zoom = Zoom::Scale(scale.clamp(SMALLEST, LARGEST)));
    }

    /// The zoom as a percentage of the picture's own pixels.
    pub fn percent(&self, pixels: Vec2, window: Vec2, per_point: f32) -> f32 {
        self.scale(pixels, window, per_point) * per_point * 100.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Vec2 = vec2(800.0, 600.0);

    #[test]
    fn fit_shrinks_a_large_picture_to_the_window() {
        let view = View::default();
        assert_eq!(view.scale(vec2(1600.0, 600.0), WINDOW, 1.0), 0.5);
        assert_eq!(
            view.rect(vec2(1600.0, 600.0), WINDOW, 1.0),
            Rect::from_min_size(pos2(0.0, 150.0), vec2(800.0, 300.0))
        );
    }

    #[test]
    fn fit_never_enlarges_a_small_picture_past_its_own_pixels() {
        let view = View::default();
        assert_eq!(view.scale(vec2(100.0, 50.0), WINDOW, 1.0), 1.0);
        assert_eq!(view.scale(vec2(100.0, 50.0), WINDOW, 2.0), 0.5, "one picture pixel to one screen pixel");
        assert_eq!(view.rect(vec2(100.0, 50.0), WINDOW, 1.0).center(), pos2(400.0, 300.0));
    }

    #[test]
    fn fit_width_fills_the_width_even_past_the_pictures_pixels() {
        let view = View { zoom: Zoom::FitWidth, ..View::default() };
        assert_eq!(view.scale(vec2(100.0, 50.0), WINDOW, 1.0), 8.0);
    }

    #[test]
    fn a_turned_picture_fits_by_its_turned_size() {
        let view = View { rotation: Rotation::Right, ..View::default() };
        assert_eq!(view.size(vec2(1200.0, 400.0), WINDOW, 1.0), vec2(200.0, 600.0));
    }

    #[test]
    fn a_picture_larger_than_the_window_moves_only_as_far_as_its_edges() {
        let pixels = vec2(2000.0, 1000.0);
        let mut view = View { zoom: Zoom::Scale(1.0), offset: vec2(5000.0, -20.0), ..View::default() };
        view.clamp(pixels, WINDOW, 1.0);
        assert_eq!(view.offset, vec2(1200.0, 0.0));
        assert_eq!(view.rect(pixels, WINDOW, 1.0).min, pos2(-1200.0, 0.0));
    }

    #[test]
    fn zooming_keeps_the_spot_under_the_pointer() {
        let pixels = vec2(2000.0, 2000.0);
        let mut view = View { zoom: Zoom::Scale(1.0), offset: vec2(100.0, 100.0), ..View::default() };
        let at = vec2(200.0, 150.0);
        let spot = |view: &View| (at.to_pos2() - view.rect(pixels, WINDOW, 1.0).min) / view.size(pixels, WINDOW, 1.0);
        let before = spot(&view);
        view.zoom_by(2.0, pixels, WINDOW, 1.0, at);
        assert_eq!(view.zoom, Zoom::Scale(2.0));
        assert!((spot(&view) - before).length() < 1e-6);
    }

    #[test]
    fn zoom_has_limits() {
        let mut view = View { zoom: Zoom::Scale(60.0), ..View::default() };
        view.zoom_by(2.0, vec2(10.0, 10.0), WINDOW, 1.0, Vec2::ZERO);
        assert_eq!(view.zoom, Zoom::Scale(LARGEST));
    }

    #[test]
    fn percent_counts_screen_pixels_per_picture_pixel() {
        let view = View { zoom: Zoom::Scale(1.0), ..View::default() };
        assert_eq!(view.percent(vec2(10.0, 10.0), WINDOW, 1.5), 100.0);
    }

    #[test]
    fn four_turns_come_back_upright() {
        let mut rotation = Rotation::Upright;
        let mut degrees = Vec::new();
        for _ in 0..4 {
            rotation = rotation.turned_clockwise();
            degrees.push(rotation.degrees());
        }
        assert_eq!(degrees, [90, 180, 270, 0]);
    }

    #[test]
    fn a_quarter_turn_puts_the_left_edge_on_top() {
        // The picture's bottom-left lands on the window's top-left, its top-left on the top-right.
        let [top_left, top_right, ..] = Rotation::Right.corners();
        assert_eq!((top_left, top_right), (pos2(0.0, 1.0), pos2(0.0, 0.0)));
        let [top_left, ..] = Rotation::Left.corners();
        assert_eq!(top_left, pos2(1.0, 0.0));
    }
}
