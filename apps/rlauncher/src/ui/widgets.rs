//! Drawing helpers shared by the two views.

use std::sync::Arc;

use eframe::egui::layers::ShapeIdx;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Color32, Context, FontId, Galley, Id, Pos2, Rangef, Rect, Response, Sense, Shape, TextureHandle, Ui, Vec2,
    pos2, vec2,
};

use super::motion::Glide;
use super::symbols::{self, Symbol};
use super::theme::{
    ANSWER_ROW_HEIGHT, CORNER_RADIUS, ICON_SIZE, KEY_CORNER_RADIUS, KEY_GAP, ROW_HEIGHT, SIDE_PADDING, Theme,
};

/// Space left between a row's highlight and the window edge.
const ROW_INSET: f32 = 8.0;
const TEXT_GAP: f32 = 12.0;
/// The title never gives up more than this share of a row to the subtitle.
const TITLE_SHARE: f32 = 0.62;
/// Space between the calculation and its result in the calculator's row.
const ANSWER_LINE_GAP: f32 = 1.0;
const KEY_PADDING: Vec2 = vec2(6.0, 2.5);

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
    /// Drawn as key caps in the tag's place, when there are any.
    pub keys: &'a [String],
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

/// Whether a row of `height` placed next would be on screen, worked out before
/// it is drawn so that a row scrolled out of sight asks for no icon: the
/// loader serves the newest request first, and those are the lowest rows.
pub fn next_row_is_visible(ui: &Ui, height: f32) -> bool {
    ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height)))
}

/// Draws a full-width list row and reports clicks on it.
pub fn row(ui: &mut Ui, theme: &Theme, row: &Row) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if !row.selected && response.hovered() && mouse_is_in_use(ui) {
        ui.painter().add(highlight(rect, theme.hover));
    }
    let text_left = paint_picture(ui, theme.muted, rect, &row.picture);
    let text_right = paint_tag_or_keys(ui, theme, rect, row);
    paint_texts(ui, theme, Rect::from_x_y_ranges(text_left..=text_right, rect.y_range()), row);
    response
}

/// Draws the calculator's row: the calculation in small text above its
/// result, the way a calculator's display reads.
pub fn answer_row(ui: &mut Ui, theme: &Theme, row: &Row) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ANSWER_ROW_HEIGHT), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if !row.selected && response.hovered() && mouse_is_in_use(ui) {
        ui.painter().add(highlight(rect, theme.hover));
    }
    let text_left = paint_picture(ui, theme.accent, rect, &row.picture);
    let text_right = paint_tag(ui, theme, rect, row.tag);
    paint_answer(ui, theme, Rect::from_x_y_ranges(text_left..=text_right, rect.y_range()), row);
    response
}

/// The window opens around the pointer, so some row lies under it by chance.
/// Highlighting that row would look like a second selection, so rows react
/// to the pointer only once it has moved.
pub fn forget_the_mouse(ctx: &Context) {
    ctx.data_mut(|data| data.insert_temp(mouse_in_use_id(), false));
}

/// Call every frame: notes the first movement of the pointer.
pub fn notice_the_mouse(ctx: &Context) {
    if ctx.input(|input| input.pointer.delta() != Vec2::ZERO) {
        ctx.data_mut(|data| data.insert_temp(mouse_in_use_id(), true));
    }
}

fn mouse_is_in_use(ui: &Ui) -> bool {
    ui.data(|data| data.get_temp(mouse_in_use_id())).unwrap_or(true)
}

fn mouse_in_use_id() -> Id {
    Id::unique("mouse-in-use")
}

fn highlight(row: Rect, fill: Color32) -> Shape {
    Shape::rect_filled(row.shrink2(vec2(ROW_INSET, 1.0)), CORNER_RADIUS, fill)
}

/// The selected row's highlight. It is drawn by the list and not by the row,
/// since on its way from one row to the next it lies across both. Rows only
/// know their places once they are drawn, and it goes under their text, so
/// it takes its turn in the drawing before them and is filled in after.
pub struct SelectedHighlight {
    turn: ShapeIdx,
    /// The top of the list's content, which scrolls: the highlight's place is
    /// counted from there, so that scrolling does not set it gliding.
    top: f32,
}

impl SelectedHighlight {
    /// Call before the first row is drawn.
    pub fn begin(ui: &Ui) -> Self {
        Self { turn: ui.painter().add(Shape::Noop), top: ui.min_rect().top() }
    }

    /// Call after the last row, with the selected one's place.
    pub fn finish(self, ui: &Ui, theme: &Theme, glide: &mut Glide, row: Rect, jump: bool) {
        let (now, seconds) = (ui.input(|input| input.time), ui.style().animation_time);
        // Whole points, as rows are: scrolling leaves tiny differences that
        // would each look like a new target.
        let target = Rangef::new((row.top() - self.top).round(), (row.bottom() - self.top).round());
        let place = glide.towards(target, jump, ui.clip_rect().height(), now, seconds);
        if place != target {
            ui.ctx().request_repaint();
        }
        let rect = Rect::from_x_y_ranges(row.x_range(), self.top + place.min..=self.top + place.max);
        ui.painter().set(self.turn, highlight(rect, theme.surface));
    }
}

/// Returns the x where the text may start.
fn paint_picture(ui: &Ui, symbol_colour: Color32, rect: Rect, picture: &Picture) -> f32 {
    let centre = pos2(rect.left() + ROW_INSET + SIDE_PADDING + ICON_SIZE / 2.0, rect.center().y);
    let area = Rect::from_center_size(centre, Vec2::splat(ICON_SIZE));
    match picture {
        Picture::Icon(texture) => paint_icon(ui, texture, area),
        Picture::Symbol(symbol) => symbols::paint(ui.painter(), *symbol, area, symbol_colour),
    }
    area.right() + TEXT_GAP
}

pub fn paint_icon(ui: &Ui, texture: &TextureHandle, rect: Rect) {
    let whole_texture = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, whole_texture, Color32::WHITE);
}

/// The row's keys at the right edge, or its tag when it has none. Returns
/// the x where the text must end.
fn paint_tag_or_keys(ui: &Ui, theme: &Theme, rect: Rect, row: &Row) -> f32 {
    if row.keys.is_empty() { paint_tag(ui, theme, rect, row.tag) } else { paint_keys(ui, theme, rect, row) }
}

/// Caps laid from the right edge inwards. The selected row's highlight is
/// the caps' usual colour, so there they take the window's background.
fn paint_keys(ui: &Ui, theme: &Theme, rect: Rect, row: &Row) -> f32 {
    let fill = if row.selected { theme.background } else { theme.surface };
    let mut right = rect.right() - ROW_INSET - SIDE_PADDING;
    for key in row.keys.iter().rev() {
        let size = key_cap_size(ui, key);
        let cap = Rect::from_min_size(pos2(right - size.x, rect.center().y - size.y / 2.0), size);
        paint_key_cap(ui, cap, key, fill, theme.text);
        right = cap.left() - KEY_GAP;
    }
    right + KEY_GAP - TEXT_GAP
}

/// Returns the x where the text must end.
fn paint_tag(ui: &Ui, theme: &Theme, rect: Rect, tag: &str) -> f32 {
    let right = rect.right() - ROW_INSET - SIDE_PADDING;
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

/// The subtitle holds the calculation and the title its result.
fn paint_answer(ui: &Ui, theme: &Theme, area: Rect, row: &Row) {
    let calculation = elided(ui, row.subtitle, Theme::detail_font(), theme.muted, area.width());
    let result = elided(ui, row.title, Theme::answer_font(), theme.text, area.width());
    let top = area.center().y - (calculation.size().y + ANSWER_LINE_GAP + result.size().y) / 2.0;
    let result_top = top + calculation.size().y + ANSWER_LINE_GAP;
    ui.painter().galley(pos2(area.left(), top), calculation, theme.muted);
    ui.painter().galley(pos2(area.left(), result_top), result, theme.text);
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

/// The size a key cap takes for `key`; never narrower than it is tall, so a
/// single letter does not get a sliver of a cap.
pub fn key_cap_size(ui: &Ui, key: &str) -> Vec2 {
    let text = ui.painter().layout_no_wrap(key.to_owned(), Theme::key_font(), Color32::PLACEHOLDER).size();
    let height = text.y + 2.0 * KEY_PADDING.y;
    vec2((text.x + 2.0 * KEY_PADDING.x).max(height), height)
}

/// Draws the name of a key the way it looks on a keyboard.
pub fn key_cap(ui: &mut Ui, theme: &Theme, key: &str) {
    let (rect, _) = ui.allocate_exact_size(key_cap_size(ui, key), Sense::hover());
    paint_key_cap(ui, rect, key, theme.surface, theme.text);
}

fn paint_key_cap(ui: &Ui, rect: Rect, key: &str, fill: Color32, colour: Color32) {
    let text = ui.painter().layout_no_wrap(key.to_owned(), Theme::key_font(), colour);
    ui.painter().rect_filled(rect, KEY_CORNER_RADIUS, fill);
    ui.painter().galley(rect.center() - text.size() / 2.0, text, colour);
}

#[cfg(test)]
mod tests {
    use eframe::egui::{CentralPanel, RawInput};

    use super::*;

    /// Runs `draw` in a headless pass, without rendering anything.
    fn in_a_pass<R>(draw: impl FnOnce(&mut Ui) -> R) -> R {
        // The pass may call its closure more than once; `draw` runs in the first.
        let (mut draw, mut result) = (Some(draw), None);
        let mut output = Context::default().run_ui(RawInput::default(), |ui| {
            CentralPanel::default().show(ui, |ui| result = draw.take().map(|draw| draw(ui)).or(result.take()));
        });
        output.textures_delta.clear();
        result.unwrap()
    }

    #[test]
    fn key_caps_share_a_height_and_are_never_narrower_than_tall() {
        let (thin, word) = in_a_pass(|ui| (key_cap_size(ui, "i"), key_cap_size(ui, "Enter")));
        assert_eq!(thin.x, thin.y);
        assert!(word.x > word.y);
        assert_eq!(thin.y, word.y);
    }

    #[test]
    fn rows_take_the_height_their_kind_is_given() {
        let theme = Theme::from(&crate::config::ThemeConfig::default().colours());
        let row = Row {
            picture: Picture::Symbol(Symbol::Calculator),
            title: "4",
            subtitle: "2 + 2",
            tag: "",
            keys: &[],
            selected: true,
        };
        let (plain, answer) = in_a_pass(|ui| (super::row(ui, &theme, &row).rect, answer_row(ui, &theme, &row).rect));
        assert_eq!(plain.height(), ROW_HEIGHT);
        assert_eq!(answer.height(), ANSWER_ROW_HEIGHT);
    }

    fn command_row(keys: &[String]) -> Row<'_> {
        Row {
            picture: Picture::Symbol(Symbol::Command),
            title: "Personal",
            subtitle: "",
            tag: "Command",
            keys,
            selected: false,
        }
    }

    #[test]
    fn keys_take_the_tags_place_and_leave_the_text_room_for_every_cap() {
        let theme = Theme::from(&crate::config::ThemeConfig::default().colours());
        let keys = ["w".to_owned(), "s".to_owned(), "Space".to_owned()];
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, ROW_HEIGHT));
        let (tagged, keyed, caps) = in_a_pass(|ui| {
            let caps: f32 = keys.iter().map(|key| key_cap_size(ui, key).x).sum();
            (
                paint_tag_or_keys(ui, &theme, rect, &command_row(&[])),
                paint_tag_or_keys(ui, &theme, rect, &command_row(&keys)),
                caps,
            )
        });
        let right = rect.right() - ROW_INSET - SIDE_PADDING;
        assert_eq!(keyed, right - caps - 2.0 * KEY_GAP - TEXT_GAP);
        assert!(tagged > keyed, "three caps are wider than the tag");
    }

    #[test]
    fn rows_ignore_the_pointer_from_opening_until_it_moves() {
        let ctx = Context::default();
        let in_use = |ctx: &Context| ctx.data(|data| data.get_temp(mouse_in_use_id())).unwrap_or(true);
        assert!(in_use(&ctx), "nothing was forgotten yet");
        forget_the_mouse(&ctx);
        notice_the_mouse(&ctx);
        assert!(!in_use(&ctx), "the pointer has not moved");
    }

    #[test]
    fn a_row_far_below_the_screen_is_known_to_be_out_of_sight_before_it_is_drawn() {
        let (top, far_below) = in_a_pass(|ui| {
            let top = next_row_is_visible(ui, ROW_HEIGHT);
            ui.add_space(100_000.0);
            (top, next_row_is_visible(ui, ROW_HEIGHT))
        });
        assert!(top && !far_below);
    }

    #[test]
    fn long_text_is_cut_to_the_width_it_is_given() {
        let width =
            in_a_pass(|ui| elided(ui, &"wide ".repeat(200), Theme::title_font(), Color32::WHITE, 120.0).size().x);
        assert!(width <= 120.0, "{width}");
    }
}
