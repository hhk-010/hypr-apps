//! Small line drawings for rows that have no icon of their own. Drawn rather
//! than taken from an emoji font, so they follow the theme's colours and the
//! large colour-emoji font is never loaded for them.

use std::f32::consts::TAU;

use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, pos2};

const LINE_WIDTH: f32 = 1.6;
const CORNER: f32 = 3.0;
/// Straight pieces an ellipse is drawn with; enough to look round at icon size.
const ELLIPSE_SEGMENTS: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symbol {
    Search,
    App,
    Folder,
    File,
    Command,
    Text,
    Image,
    Web,
    Calculator,
    Power,
    Bin,
    Battery,
    /// A login in the vault.
    Key,
    /// A task, as an empty box to tick.
    Task,
}

/// Draws `symbol` to fill `rect`. Shapes are described in a unit square, so
/// they scale with the rectangle.
pub fn paint(painter: &Painter, symbol: Symbol, rect: Rect, colour: Color32) {
    let pen = Pen { painter, rect, stroke: Stroke::new(LINE_WIDTH, colour) };
    match symbol {
        Symbol::Search => pen.search(),
        Symbol::App => pen.frame(0.18, 0.18, 0.82, 0.82),
        Symbol::Folder => pen.folder(),
        Symbol::File => pen.file(),
        Symbol::Command => pen.path(&[(0.36, 0.26), (0.62, 0.5), (0.36, 0.74)]),
        Symbol::Text => pen.text_lines(),
        Symbol::Image => pen.image(),
        Symbol::Web => pen.globe(),
        Symbol::Calculator => pen.calculator(),
        Symbol::Power => pen.power(),
        Symbol::Bin => pen.bin(),
        Symbol::Battery => pen.battery(),
        Symbol::Key => pen.key(),
        Symbol::Task => pen.task(),
    }
}

struct Pen<'a> {
    painter: &'a Painter,
    rect: Rect,
    stroke: Stroke,
}

impl Pen<'_> {
    /// Maps a point of the unit square onto the rectangle.
    fn at(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.rect.left() + x * self.rect.width(), self.rect.top() + y * self.rect.height())
    }

    fn path(&self, points: &[(f32, f32)]) {
        let points = points.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.painter.line(points, self.stroke);
    }

    fn frame(&self, left: f32, top: f32, right: f32, bottom: f32) {
        let frame = Rect::from_min_max(self.at(left, top), self.at(right, bottom));
        self.painter.rect_stroke(frame, CORNER, self.stroke, StrokeKind::Middle);
    }

    fn search(&self) {
        self.painter.circle_stroke(self.at(0.44, 0.44), 0.26 * self.rect.width(), self.stroke);
        self.path(&[(0.63, 0.63), (0.86, 0.86)]);
    }

    fn folder(&self) {
        self.frame(0.12, 0.3, 0.88, 0.8);
        self.path(&[(0.14, 0.3), (0.14, 0.2), (0.42, 0.2), (0.5, 0.3)]);
    }

    fn file(&self) {
        self.frame(0.24, 0.12, 0.76, 0.88);
        self.path(&[(0.36, 0.4), (0.64, 0.4)]);
        self.path(&[(0.36, 0.58), (0.64, 0.58)]);
    }

    fn text_lines(&self) {
        for (y, right) in [(0.3, 0.84), (0.5, 0.84), (0.7, 0.56)] {
            self.path(&[(0.16, y), (right, y)]);
        }
    }

    fn image(&self) {
        self.frame(0.12, 0.2, 0.88, 0.8);
        self.painter.circle_stroke(self.at(0.34, 0.4), 0.06 * self.rect.width(), self.stroke);
        self.path(&[(0.2, 0.74), (0.46, 0.52), (0.6, 0.64), (0.7, 0.54), (0.82, 0.68)]);
    }

    /// Part of an ellipse around (0.5, `centre_y`), between two angles given
    /// in turns, clockwise from the right since the screen's y axis points down.
    fn arc(&self, centre_y: f32, radius: (f32, f32), turns: (f32, f32)) {
        let point = |step: usize| {
            let turn = turns.0 + (turns.1 - turns.0) * step as f32 / ELLIPSE_SEGMENTS as f32;
            let angle = TAU * turn;
            (0.5 + radius.0 * angle.cos(), centre_y + radius.1 * angle.sin())
        };
        let outline: Vec<_> = (0..=ELLIPSE_SEGMENTS).map(point).collect();
        self.path(&outline);
    }

    /// An ellipse centred in the square, as a closed line.
    fn ellipse(&self, radius_x: f32, radius_y: f32) {
        self.arc(0.5, (radius_x, radius_y), (0.0, 1.0));
    }

    fn globe(&self) {
        self.ellipse(0.36, 0.36);
        self.ellipse(0.15, 0.36);
        self.path(&[(0.14, 0.5), (0.86, 0.5)]);
    }

    fn calculator(&self) {
        self.frame(0.2, 0.12, 0.8, 0.88);
        self.path(&[(0.35, 0.32), (0.65, 0.32)]);
        for (x, y) in [(0.38, 0.54), (0.62, 0.54), (0.38, 0.72), (0.62, 0.72)] {
            self.painter.circle_filled(self.at(x, y), 0.045 * self.rect.width(), self.stroke.color);
        }
    }

    /// The power button's mark: a ring open at the top, a line through the gap.
    fn power(&self) {
        self.arc(0.54, (0.32, 0.32), (-0.14, 0.64));
        self.path(&[(0.5, 0.14), (0.5, 0.5)]);
    }

    fn battery(&self) {
        self.frame(0.12, 0.3, 0.8, 0.7);
        self.path(&[(0.88, 0.42), (0.88, 0.58)]);
        self.path(&[(0.26, 0.42), (0.26, 0.58)]);
        self.path(&[(0.38, 0.42), (0.38, 0.58)]);
    }

    /// A ring with a shaft and two teeth.
    fn key(&self) {
        self.painter.circle_stroke(self.at(0.32, 0.5), 0.16 * self.rect.width(), self.stroke);
        self.path(&[(0.48, 0.5), (0.86, 0.5)]);
        self.path(&[(0.72, 0.5), (0.72, 0.64)]);
        self.path(&[(0.84, 0.5), (0.84, 0.66)]);
    }

    /// A round box to tick, as Todoist draws one.
    fn task(&self) {
        self.painter.circle_stroke(self.at(0.5, 0.5), 0.3 * self.rect.width(), self.stroke);
    }

    fn bin(&self) {
        self.path(&[(0.16, 0.26), (0.84, 0.26)]);
        self.path(&[(0.4, 0.26), (0.4, 0.15), (0.6, 0.15), (0.6, 0.26)]);
        self.path(&[(0.24, 0.26), (0.3, 0.86), (0.7, 0.86), (0.76, 0.26)]);
        self.path(&[(0.43, 0.42), (0.43, 0.7)]);
        self.path(&[(0.57, 0.42), (0.57, 0.7)]);
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{self, CentralPanel, vec2};

    use super::*;

    /// Draws every symbol in a headless pass and returns how many shapes
    /// each one produced.
    fn shape_counts() -> Vec<usize> {
        let symbols = [
            Symbol::Search,
            Symbol::App,
            Symbol::Folder,
            Symbol::File,
            Symbol::Command,
            Symbol::Text,
            Symbol::Image,
            Symbol::Web,
            Symbol::Calculator,
            Symbol::Power,
            Symbol::Bin,
            Symbol::Battery,
            Symbol::Key,
            Symbol::Task,
        ];
        let mut counts = Vec::new();
        let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
            CentralPanel::default().show(ui, |ui| {
                for symbol in symbols {
                    let (rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), egui::Sense::hover());
                    let before = ui.painter().add(egui::Shape::Noop).0;
                    paint(ui.painter(), symbol, rect, Color32::WHITE);
                    counts.push(ui.painter().add(egui::Shape::Noop).0 - before - 1);
                }
            });
        });
        // Nothing is rendered here, so the font texture is never uploaded.
        output.textures_delta.clear();
        counts
    }

    #[test]
    fn every_symbol_draws_something() {
        let counts = shape_counts();
        assert_eq!(counts.len(), 14);
        assert!(counts.iter().all(|count| *count >= 1), "{counts:?}");
    }

    #[test]
    fn unit_square_corners_land_on_the_rectangle_corners() {
        let rect = Rect::from_min_max(pos2(10.0, 20.0), pos2(30.0, 60.0));
        let ctx = egui::Context::default();
        let painter = ctx.layer_painter(egui::LayerId::background());
        let pen = Pen { painter: &painter, rect, stroke: Stroke::NONE };
        assert_eq!(pen.at(0.0, 0.0), rect.min);
        assert_eq!(pen.at(1.0, 1.0), rect.max);
        assert_eq!(pen.at(0.5, 0.5), rect.center());
    }
}
