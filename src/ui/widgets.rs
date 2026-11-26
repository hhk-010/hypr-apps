//! Drawing helpers shared by the two views.

use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{self, Color32, FontId, Galley, Pos2, Rect, Response, Sense, TextureHandle, Ui, pos2, vec2};

use super::symbols::{self, Symbol};
use super::theme::{CORNER_RADIUS, ICON_SIZE, ROW_HEIGHT, SIDE_PADDING, Theme};

/// Space left between a row's highlight and the window edge.
const ROW_INSET: f32 = 8.0;
const TEXT_GAP: f32 = 12.0;
/// The title never gives up more than this share of a row to the subtitle.
const TITLE_SHARE: f32 = 0.62;

/// What a row shows where its icon goes.
pub enum Picture<'a> {
    Icon(&'a TextureHandle),
    /// Shown for items without an icon, or until the icon has loaded.
    Symbol(Symbol),
}

pub struct Row<'a> {
    pub picture: Picture<'a>,
    pub title: &'a str,
    pub subtitle: &'a str,
    /// Small text at the right edge.
    pub tag: &'a str,
    pub selected: bool,
}

/// One line of text cut to `max_width`, ending in an ellipsis when cut.
pub fn elided(ui: &Ui, text: &str, font: FontId, colour: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, colour);
    job.wrap = TextWrapping {
        max_width: max_width.max(0.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.painter().layout_job(job)
}

/// Draws a full-width list row and reports clicks on it.
pub fn row(ui: &mut Ui, theme: &Theme, row: &Row) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    paint_highlight(ui, theme, rect, row.selected, response.hovered());
    let text_left = paint_picture(ui, theme, rect, &row.picture);
    let text_right = paint_tag(ui, theme, rect, row.tag);
    paint_texts(ui, theme, Rect::from_x_y_ranges(text_left..=text_right, rect.y_range()), row);
    response
}

fn paint_highlight(ui: &Ui, theme: &Theme, rect: Rect, selected: bool, hovered: bool) {
    let fill = match (selected, hovered) {
        (true, _) => theme.surface,
        (false, true) => theme.hover,
        (false, false) => return,
    };
    ui.painter().rect_filled(rect.shrink2(vec2(ROW_INSET, 1.0)), CORNER_RADIUS, fill);
}

/// Returns the x where the text may start.
fn paint_picture(ui: &Ui, theme: &Theme, rect: Rect, picture: &Picture) -> f32 {
    let centre = pos2(rect.left() + SIDE_PADDING + ICON_SIZE / 2.0, rect.center().y);
    match picture {
        Picture::Icon(texture) => paint_icon(ui, texture, Rect::from_center_size(centre, vec2(ICON_SIZE, ICON_SIZE))),
        Picture::Symbol(symbol) => symbols::paint(
            ui.painter(),
            *symbol,
            Rect::from_center_size(centre, vec2(ICON_SIZE, ICON_SIZE)),
            theme.muted,
        ),
    }
    centre.x + ICON_SIZE / 2.0 + TEXT_GAP
}

pub fn paint_icon(ui: &Ui, texture: &TextureHandle, rect: Rect) {
    let whole_texture = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, whole_texture, Color32::WHITE);
}

/// Returns the x where the text must end.
fn paint_tag(ui: &Ui, theme: &Theme, rect: Rect, tag: &str) -> f32 {
    let right = rect.right() - SIDE_PADDING;
    if tag.is_empty() {
        return right;
    }
    let galley = ui.painter().layout_no_wrap(tag.to_owned(), Theme::detail_font(), theme.muted);
    let left = right - galley.size().x;
    ui.painter().galley(left_centred(left, rect, &galley), galley, theme.muted);
    left - TEXT_GAP
}

/// Title first, then the subtitle in whatever width is left.
fn paint_texts(ui: &Ui, theme: &Theme, area: Rect, row: &Row) {
    let title_room = if row.subtitle.is_empty() { area.width() } else { area.width() * TITLE_SHARE };
    let title = elided(ui, row.title, Theme::title_font(), theme.text, title_room);
    let subtitle_left = area.left() + title.size().x + TEXT_GAP;
    ui.painter().galley(left_centred(area.left(), area, &title), title, theme.text);
    if row.subtitle.is_empty() || subtitle_left >= area.right() {
        return;
    }
    let subtitle = elided(ui, row.subtitle, Theme::detail_font(), theme.muted, area.right() - subtitle_left);
    ui.painter().galley(left_centred(subtitle_left, area, &subtitle), subtitle, theme.muted);
}

/// Where to put a galley so it starts at `left` and sits mid-height.
fn left_centred(left: f32, area: Rect, galley: &Galley) -> Pos2 {
    pos2(left, area.center().y - galley.size().y / 2.0)
}

/// A line of muted text centred in the remaining space, for empty lists.
pub fn empty_note(ui: &mut Ui, theme: &Theme, note: &str) {
    ui.centered_and_justified(|ui| {
        ui.label(egui::RichText::new(note).color(theme.muted).font(Theme::title_font()));
    });
}
