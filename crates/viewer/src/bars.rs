//! The bottom of a viewer's window: a status line, and under it a thin row of
//! key hints. The hints show the keys that matter for what is on screen now,
//! most useful first, and drop from the end when the window is too narrow for
//! them all. The colours here are the viewers' palette.

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{Align2, Color32, FontId, Rect, Stroke, Ui, pos2, vec2};

pub const BACKGROUND: Color32 = Color32::from_rgb(0x1a, 0x1b, 0x26);
pub const BAR: Color32 = Color32::from_rgb(0x16, 0x16, 0x1e);
pub const TEXT: Color32 = Color32::from_rgb(0xc0, 0xca, 0xf5);
pub const MUTED: Color32 = Color32::from_rgb(0x73, 0x7a, 0xa2);
pub const PROBLEM: Color32 = Color32::from_rgb(0xf7, 0x76, 0x8e);
pub const SELECTED: Color32 = Color32::from_rgb(0x29, 0x2e, 0x42);
pub const EDGE: Color32 = Color32::from_rgb(0x29, 0x2e, 0x42);
pub const ACCENT: Color32 = Color32::from_rgb(0x7a, 0xa2, 0xf7);

const STATUS_HEIGHT: f32 = 26.0;
const PADDING: f32 = 10.0;
const FOOTER_HEIGHT: f32 = 20.0;
const FOOTER_GAP: f32 = 18.0;

/// A key and what it does.
pub type Hint = (&'static str, &'static str);

/// The window split into the view above, the status line and the hints row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Areas {
    pub view: Rect,
    pub status: Rect,
    pub footer: Rect,
}

impl Areas {
    pub fn of(whole: Rect) -> Self {
        let footer_top = (whole.bottom() - FOOTER_HEIGHT).max(whole.top());
        let status_top = (footer_top - STATUS_HEIGHT).max(whole.top());
        Self {
            view: Rect::from_min_max(whole.min, pos2(whole.right(), status_top)),
            status: Rect::from_min_max(pos2(whole.left(), status_top), pos2(whole.right(), footer_top)),
            footer: Rect::from_min_max(pos2(whole.left(), footer_top), whole.max),
        }
    }
}

/// What the status line shows: on the left a message, the file or the line
/// being typed, and on the right the counts and settings.
pub struct Status {
    pub left: String,
    pub colour: Color32,
    /// Draws a cursor after the left text, while a line is being typed.
    pub typing: bool,
    pub right: String,
}

pub fn paint_status(ui: &Ui, bar: Rect, status: Status) {
    let painter = ui.painter().with_clip_rect(bar);
    painter.rect_filled(bar, 0.0, BAR);
    let font = FontId::proportional(13.5);
    let left = bar.left_center() + vec2(PADDING, 0.0);
    let written = painter.text(left, Align2::LEFT_CENTER, status.left, font.clone(), status.colour);
    if status.typing {
        let x = written.right() + 1.0;
        painter.line_segment([pos2(x, written.top()), pos2(x, written.bottom())], Stroke::new(1.0, TEXT));
    }
    painter.text(bar.right_center() - vec2(PADDING, 0.0), Align2::RIGHT_CENTER, status.right, font, MUTED);
}

/// The key hints, each key bright and what it does dimmer, as many as fit.
pub fn paint_hints(ui: &Ui, bar: Rect, hints: &[Hint]) {
    let painter = ui.painter().with_clip_rect(bar);
    painter.rect_filled(bar, 0.0, BACKGROUND);
    let font = FontId::proportional(12.0);
    let galleys: Vec<_> = hints
        .iter()
        .map(|(key, does)| {
            let mut job = LayoutJob::default();
            job.append(key, 0.0, TextFormat::simple(font.clone(), TEXT));
            job.append(does, 6.0, TextFormat::simple(font.clone(), MUTED));
            painter.layout_job(job)
        })
        .collect();
    let widths: Vec<f32> = galleys.iter().map(|galley| galley.size().x).collect();
    let shown = fitting(&widths, FOOTER_GAP, bar.width() - 2.0 * PADDING);
    let mut x = bar.left() + PADDING;
    for galley in galleys.into_iter().take(shown) {
        let width = galley.size().x;
        painter.galley(pos2(x, bar.center().y - galley.size().y / 2.0), galley, MUTED);
        x += width + FOOTER_GAP;
    }
}

/// How many hints, from the first, fit in `room` points when they are
/// `widths` wide with `gap` between them.
pub fn fitting(widths: &[f32], gap: f32, room: f32) -> usize {
    let mut used = 0.0;
    for (count, width) in widths.iter().enumerate() {
        used += width + if count > 0 { gap } else { 0.0 };
        if used > room {
            return count;
        }
    }
    widths.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_that_do_not_fit_are_dropped_from_the_end() {
        assert_eq!(fitting(&[10.0, 10.0, 10.0], 5.0, 40.0), 3);
        assert_eq!(fitting(&[10.0, 10.0, 10.0], 5.0, 39.0), 2);
        assert_eq!(fitting(&[10.0, 10.0], 5.0, 9.0), 0);
        assert_eq!(fitting(&[], 5.0, 100.0), 0);
    }

    #[test]
    fn the_bars_take_the_bottom_and_the_view_the_rest() {
        let areas = Areas::of(Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 200.0)));
        assert_eq!(areas.footer, Rect::from_min_max(pos2(0.0, 180.0), pos2(100.0, 200.0)));
        assert_eq!(areas.status, Rect::from_min_max(pos2(0.0, 154.0), pos2(100.0, 180.0)));
        assert_eq!(areas.view, Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 154.0)));
    }

    #[test]
    fn a_tiny_window_gives_the_view_nothing_rather_than_less() {
        let areas = Areas::of(Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 10.0)));
        assert_eq!(areas.view.height(), 0.0);
        assert_eq!(areas.footer.bottom(), 10.0);
    }
}
