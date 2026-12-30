//! The bottom of a viewer's window: a status line, and under it a thin row of
//! key hints. The hints show the keys that matter for what is on screen now,
//! most useful first, and drop from the end when the window is too narrow for
//! them all. The colours here are the viewers' palette.

#[cfg(feature = "egui")]
pub use painted::*;

/// The status line's height, in points.
pub const STATUS_HEIGHT: f32 = 26.0;
/// Room at either end of the status line and the hints.
pub const PADDING: f32 = 10.0;
/// The hints row's height, in points.
pub const FOOTER_HEIGHT: f32 = 20.0;
/// Room between two hints.
pub const FOOTER_GAP: f32 = 18.0;

/// A key and what it does.
pub type Hint = (&'static str, &'static str);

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

#[cfg(feature = "egui")]
mod painted {
    use eframe::egui::text::{LayoutJob, TextFormat};
    use eframe::egui::{Align2, Color32, FontId, Rect, Stroke, Ui, pos2, vec2};

    use super::{FOOTER_GAP, FOOTER_HEIGHT, Hint, PADDING, STATUS_HEIGHT, fitting};
    use crate::palette;

    /// One of the palette's colours for egui, asked for each time it is drawn.
    pub struct Tint(&'static palette::Colour);

    impl Tint {
        pub fn get(&self) -> Color32 {
            let [_, red, green, blue] = self.0.get().to_be_bytes();
            Color32::from_rgb(red, green, blue)
        }
    }

    pub static BACKGROUND: Tint = Tint(&palette::BACKGROUND);
    pub static BAR: Tint = Tint(&palette::BAR);
    pub static TEXT: Tint = Tint(&palette::TEXT);
    pub static MUTED: Tint = Tint(&palette::MUTED);
    pub static PROBLEM: Tint = Tint(&palette::PROBLEM);
    pub static SELECTED: Tint = Tint(&palette::SELECTED);
    pub static EDGE: Tint = Tint(&palette::EDGE);
    pub static ACCENT: Tint = Tint(&palette::ACCENT);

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

    /// Room between the left text and the right, as in the GPUI status line.
    const STATUS_GAP: f32 = 12.0;

    /// The right text keeps its place and the left is shortened to the room
    /// beside it, as the GPUI status line does, so a long name never runs
    /// under the counts.
    pub fn paint_status(ui: &Ui, bar: Rect, status: Status) {
        let painter = ui.painter().with_clip_rect(bar);
        painter.rect_filled(bar, 0.0, BAR.get());
        let font = FontId::proportional(13.5);
        let right_edge = bar.right() - PADDING;
        let right_end = if status.right.is_empty() {
            right_edge
        } else {
            let right = pos2(right_edge, bar.center().y);
            painter.text(right, Align2::RIGHT_CENTER, status.right, font.clone(), MUTED.get()).left() - STATUS_GAP
        };
        let left = bar.left_center() + vec2(PADDING, 0.0);
        let cursor_room = if status.typing { 2.0 } else { 0.0 };
        let width = |text: &str| painter.layout_no_wrap(text.to_owned(), font.clone(), status.colour).size().x;
        // While typing, the end of a long line is what matters.
        let shown = shortened(&status.left, right_end - left.x - cursor_room, status.typing, width);
        let written = painter.text(left, Align2::LEFT_CENTER, shown, font.clone(), status.colour);
        if status.typing {
            let x = written.right() + 1.0;
            painter.line_segment([pos2(x, written.top()), pos2(x, written.bottom())], Stroke::new(1.0, TEXT.get()));
        }
    }

    /// `text` cut to fit `room` as `width` measures it, with an ellipsis where
    /// it was cut: at the end, or at the start when `keep_end`.
    pub(super) fn shortened(text: &str, room: f32, keep_end: bool, width: impl Fn(&str) -> f32) -> String {
        // Nothing to cut, however little room: a status line squeezed under
        // its counts must not panic on an empty left text.
        if text.is_empty() || width(text) <= room {
            return text.to_owned();
        }
        let cuts: Vec<usize> = text.char_indices().map(|(at, _)| at).chain([text.len()]).collect();
        let characters = cuts.len() - 1;
        let keeping = |kept: usize| {
            if keep_end {
                format!("…{}", &text[cuts[characters - kept]..])
            } else {
                format!("{}…", &text[..cuts[kept]])
            }
        };
        // The most characters that fit; all of them do not.
        let (mut low, mut high) = (0, characters - 1);
        while low < high {
            let middle = (low + high).div_ceil(2);
            if width(&keeping(middle)) <= room {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        keeping(low)
    }

    /// The key hints, each key bright and what it does dimmer, as many as fit.
    pub fn paint_hints(ui: &Ui, bar: Rect, hints: &[Hint]) {
        let painter = ui.painter().with_clip_rect(bar);
        painter.rect_filled(bar, 0.0, BACKGROUND.get());
        let font = FontId::proportional(12.0);
        let galleys: Vec<_> = hints
            .iter()
            .map(|(key, does)| {
                let mut job = LayoutJob::default();
                job.append(key, 0.0, TextFormat::simple(font.clone(), TEXT.get()));
                job.append(does, 6.0, TextFormat::simple(font.clone(), MUTED.get()));
                painter.layout_job(job)
            })
            .collect();
        let widths: Vec<f32> = galleys.iter().map(|galley| galley.size().x).collect();
        let shown = fitting(&widths, FOOTER_GAP, bar.width() - 2.0 * PADDING);
        let mut x = bar.left() + PADDING;
        for galley in galleys.into_iter().take(shown) {
            let width = galley.size().x;
            painter.galley(pos2(x, bar.center().y - galley.size().y / 2.0), galley, MUTED.get());
            x += width + FOOTER_GAP;
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "egui")]
    use eframe::egui::{Rect, pos2};

    use super::*;

    #[test]
    fn hints_that_do_not_fit_are_dropped_from_the_end() {
        assert_eq!(fitting(&[10.0, 10.0, 10.0], 5.0, 40.0), 3);
        assert_eq!(fitting(&[10.0, 10.0, 10.0], 5.0, 39.0), 2);
        assert_eq!(fitting(&[10.0, 10.0], 5.0, 9.0), 0);
        assert_eq!(fitting(&[], 5.0, 100.0), 0);
    }

    #[test]
    #[cfg(feature = "egui")]
    fn the_palette_is_the_same_in_both_forms() {
        assert_eq!(TEXT.get(), eframe::egui::Color32::from_rgb(0xc0, 0xca, 0xf5));
    }

    #[test]
    #[cfg(feature = "egui")]
    fn the_bars_take_the_bottom_and_the_view_the_rest() {
        let areas = Areas::of(Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 200.0)));
        assert_eq!(areas.footer, Rect::from_min_max(pos2(0.0, 180.0), pos2(100.0, 200.0)));
        assert_eq!(areas.status, Rect::from_min_max(pos2(0.0, 154.0), pos2(100.0, 180.0)));
        assert_eq!(areas.view, Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 154.0)));
    }

    #[test]
    #[cfg(feature = "egui")]
    fn a_long_status_is_cut_at_the_end_or_while_typing_at_the_start() {
        let width = |text: &str| text.chars().count() as f32;
        assert_eq!(painted::shortened("short", 5.0, false, width), "short");
        assert_eq!(painted::shortened("paper.pdf · Methods", 8.0, false, width), "paper.p…");
        assert_eq!(painted::shortened("/a long search", 8.0, true, width), "… search");
        assert_eq!(painted::shortened("äöü", 2.0, false, width), "ä…");
        assert_eq!(painted::shortened("abc", 0.0, false, width), "…");
        let wide_empty = |_: &str| 1.0;
        assert_eq!(painted::shortened("", -40.0, true, wide_empty), "");
    }

    #[test]
    #[cfg(feature = "egui")]
    fn a_tiny_window_gives_the_view_nothing_rather_than_less() {
        let areas = Areas::of(Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 10.0)));
        assert_eq!(areas.view.height(), 0.0);
        assert_eq!(areas.footer.bottom(), 10.0);
    }
}
