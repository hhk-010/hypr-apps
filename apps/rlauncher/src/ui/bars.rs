//! The fixed parts of the window: the search bar on top, messages under it,
//! and the footer with the two views and the keys for the selected row.

use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, Align, Color32, Frame, Id, Layout, RichText, Sense, TextEdit, Ui, Vec2, vec2};

use super::symbols::{self, Symbol};
use super::theme::{KEY_CORNER_RADIUS, KEY_GAP, SIDE_PADDING, Theme};
use super::widgets;
use crate::events::Mode;
use crate::item::ItemKind;

/// Lines up the search symbol with the icons of the rows below it.
const BAR_INSET: f32 = SIDE_PADDING + 8.0;
const SEARCH_SYMBOL_SIZE: f32 = 20.0;
const SEARCH_SYMBOL_GAP: f32 = 6.0;
const MESSAGE_PADDING: i8 = 8;
const TAB_GAP: f32 = 16.0;
/// Room around the words of the keyword in use.
const CHIP_PADDING: Vec2 = vec2(8.0, 4.0);
const CHIP_GAP: f32 = 8.0;
/// Between a hint's words and its keys.
const HINT_LABEL_GAP: f32 = 8.0;
/// Between one hint and the next.
const HINT_GAP: f32 = 18.0;

/// A thing the keyboard can do with the selected row, and the keys for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hint {
    pub label: &'static str,
    pub keys: &'static [&'static str],
}

const OPEN: Hint = Hint { label: "Open", keys: &["Enter"] };
const RUN: Hint = Hint { label: "Run", keys: &["Enter"] };
const SHOW_IN_FOLDER: Hint = Hint { label: "Show in folder", keys: &["Ctrl", "Enter"] };
const SEARCH_WEB: Hint = Hint { label: "Search the web", keys: &["Alt", "Enter"] };
const OPEN_IN_BROWSER: Hint = Hint { label: "Open in browser", keys: &["Enter"] };
const USE_KEYWORD: Hint = Hint { label: "Search with it", keys: &["Enter"] };
const COPY_RESULT: Hint = Hint { label: "Copy result", keys: &["Enter"] };
const COPY_PASSWORD: Hint = Hint { label: "Copy password", keys: &["Enter"] };
const COPY_USERNAME: Hint = Hint { label: "Username", keys: &["Ctrl", "Enter"] };
const COPY_CODE: Hint = Hint { label: "Code", keys: &["Shift", "Enter"] };
const TYPE_LOGIN: Hint = Hint { label: "Type it", keys: &["Alt", "Enter"] };
const TICK_OFF: Hint = Hint { label: "Tick off", keys: &["Enter"] };
const OPEN_IN_RTASKS: Hint = Hint { label: "Open in rTasks", keys: &["Ctrl", "Enter"] };
const ADD_TYPED_TASK: Hint = Hint { label: "Add as a task", keys: &["Shift", "Enter"] };
const ADD_TASK: Hint = Hint { label: "Add task", keys: &["Enter"] };
const UNLOCK: Hint = Hint { label: "Unlock", keys: &["Enter"] };

/// While the vault is locked the query is its master password, and Enter
/// sends it.
pub const UNLOCK_HINTS: &[Hint] = &[UNLOCK];
const PASTE: Hint = Hint { label: "Paste", keys: &["Enter"] };
const COPY: Hint = Hint { label: "Copy", keys: &["Ctrl", "Enter"] };
const DELETE: Hint = Hint { label: "Delete", keys: &["Ctrl", "D"] };
const SELECT: Hint = Hint { label: "Select", keys: &["Ctrl", "Space"] };

/// What the keys do with a clipboard entry, or with all the picked ones. Like every list of hints, the
/// main one is last, because it is drawn at the window's right edge.
pub const ENTRY_HINTS: &[Hint] = &[DELETE, SELECT, COPY, PASTE];

/// What the keys do with a launcher row of this kind.
pub fn item_hints(kind: ItemKind) -> &'static [Hint] {
    match kind {
        ItemKind::App => &[SEARCH_WEB, OPEN],
        ItemKind::File | ItemKind::Folder => &[SEARCH_WEB, SHOW_IN_FOLDER, OPEN],
        ItemKind::Command(_) | ItemKind::External => &[SEARCH_WEB, RUN],
        // What was typed is the command's, not a search.
        ItemKind::Hand => &[RUN],
        ItemKind::Login => &[TYPE_LOGIN, COPY_CODE, COPY_USERNAME, COPY_PASSWORD],
        ItemKind::Task => &[ADD_TYPED_TASK, OPEN_IN_RTASKS, TICK_OFF],
        ItemKind::NewTask => &[ADD_TASK],
        ItemKind::Web => &[OPEN_IN_BROWSER],
        ItemKind::Calculation => &[SEARCH_WEB, COPY_RESULT],
        ItemKind::Keyword => &[SEARCH_WEB, USE_KEYWORD],
        // There is nothing to do with it but read it.
        ItemKind::Status => &[],
    }
}

/// The same hints without the web search, for when nothing is typed that
/// could be searched for. It is always the first hint of a list.
pub fn without_web_search(hints: &'static [Hint]) -> &'static [Hint] {
    match hints {
        [first, rest @ ..] if *first == SEARCH_WEB => rest,
        all => all,
    }
}

fn tab_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Launcher => "Apps & Files",
        Mode::Clipboard => "Clipboard",
    }
}

pub fn placeholder(mode: Mode) -> &'static str {
    match mode {
        Mode::Launcher => "Search apps, files and the web, or ? for keywords",
        Mode::Clipboard => "Search what you copied",
    }
}

/// What the search bar shows besides the query.
pub struct SearchBar<'a> {
    /// The title of the keyword in use, before the query.
    pub chip: Option<&'a str>,
    /// The words in the empty query box.
    pub placeholder: &'a str,
    /// The query is a password, drawn as dots.
    pub secret: bool,
}

/// Draws the query box, which always has the keyboard. True when the text
/// was edited this frame.
pub fn search_bar(ui: &mut Ui, theme: &Theme, bar: &SearchBar, query: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal_centered(|ui| {
        ui.add_space(BAR_INSET);
        let (magnifier, _) = ui.allocate_exact_size(Vec2::splat(SEARCH_SYMBOL_SIZE), Sense::hover());
        symbols::paint(ui.painter(), Symbol::Search, magnifier, theme.muted);
        ui.add_space(SEARCH_SYMBOL_GAP);
        if let Some(title) = bar.chip {
            chip(ui, theme, title);
            ui.add_space(CHIP_GAP);
        }
        changed = query_box(ui, theme, bar, query);
    });
    changed
}

/// The keyword in use, set apart from the query like a key cap.
fn chip(ui: &mut Ui, theme: &Theme, title: &str) {
    let text = ui.painter().layout_no_wrap(title.to_owned(), Theme::strong_detail_font(), theme.accent);
    let (rect, _) = ui.allocate_exact_size(text.size() + 2.0 * CHIP_PADDING, Sense::hover());
    ui.painter().rect_filled(rect, KEY_CORNER_RADIUS, theme.surface);
    ui.painter().galley(rect.min + CHIP_PADDING, text, theme.accent);
}

fn query_box(ui: &mut Ui, theme: &Theme, bar: &SearchBar, query: &mut String) -> bool {
    // The hint is set in the query's own font, or it would sit above the line.
    let hint = RichText::new(bar.placeholder).font(Theme::query_font()).color(theme.muted);
    // The master password has a box of its own, so it never enters the
    // query's undo history, where Ctrl+Z would bring it back in plain text.
    let id = if bar.secret { Id::unique("password") } else { Id::unique("query") };
    let edit = TextEdit::singleline(query)
        .password(bar.secret)
        .id(id)
        .hint_text(hint)
        .font(Theme::query_font())
        .text_color(theme.text)
        .frame(Frame::NONE)
        .desired_width(ui.available_width() - BAR_INSET)
        .lock_focus(true);
    let response = ui.add(edit);
    response.request_focus();
    if bar.secret {
        forget_undo_history(ui.ctx(), id);
    }
    response.changed()
}

/// egui keeps a text box's earlier texts for Ctrl+Z even when it draws them
/// as dots, so the password box's are dropped each frame it is drawn.
fn forget_undo_history(ctx: &egui::Context, id: Id) {
    if let Some(mut state) = TextEditState::load(ctx, id) {
        state.clear_undoer();
        state.store(ctx, id);
    }
}

/// Left: the two views, the open one standing out, and the key that swaps
/// them. Right: what the keys do with the selected row.
pub fn footer(ui: &mut Ui, theme: &Theme, mode: Mode, hints: &[Hint]) {
    ui.horizontal_centered(|ui| {
        ui.add_space(BAR_INSET);
        tabs(ui, theme, mode);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(BAR_INSET);
            hints_from_the_right(ui, theme, hints);
        });
    });
}

fn tabs(ui: &mut Ui, theme: &Theme, open: Mode) {
    ui.spacing_mut().item_spacing.x = TAB_GAP;
    for mode in [Mode::Launcher, Mode::Clipboard] {
        let (font, colour) =
            if mode == open { (Theme::strong_detail_font(), theme.text) } else { (Theme::detail_font(), theme.muted) };
        ui.label(RichText::new(tab_name(mode)).font(font).color(colour));
    }
    widgets::key_cap(ui, theme, "Tab");
}

/// Draws the hints right to left, main one first, and stops before one that
/// no longer fits beside the tabs.
fn hints_from_the_right(ui: &mut Ui, theme: &Theme, hints: &[Hint]) {
    ui.spacing_mut().item_spacing.x = KEY_GAP;
    for hint in hints.iter().rev() {
        if hint_width(ui, hint) > ui.available_width() {
            return;
        }
        for key in hint.keys.iter().rev() {
            widgets::key_cap(ui, theme, key);
        }
        ui.add_space(HINT_LABEL_GAP - KEY_GAP);
        ui.label(RichText::new(hint.label).font(Theme::detail_font()).color(theme.muted));
        ui.add_space(HINT_GAP - KEY_GAP);
    }
}

fn hint_width(ui: &Ui, hint: &Hint) -> f32 {
    // Measuring needs a colour, but the width does not depend on it.
    let label = ui.painter().layout_no_wrap(hint.label.to_owned(), Theme::detail_font(), Color32::PLACEHOLDER);
    let keys: f32 = hint.keys.iter().map(|key| widgets::key_cap_size(ui, key).x + KEY_GAP).sum();
    label.size().x + HINT_LABEL_GAP + keys + HINT_GAP
}

/// Problems the user should know about: a broken config, a taken hotkey, a
/// file that would not open.
/// How a message under the search bar reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Something went wrong or needs an answer.
    Warning,
    /// What came of something that worked, such as a command's reply.
    Calm,
}

pub fn messages(ui: &mut Ui, theme: &Theme, lines: &[(String, Tone)]) {
    Frame::new().inner_margin(MESSAGE_PADDING).show(ui, |ui| {
        for (line, tone) in lines {
            let colour = match tone {
                Tone::Warning => theme.warning,
                Tone::Calm => theme.muted,
            };
            ui.horizontal(|ui| {
                ui.add_space(BAR_INSET - f32::from(MESSAGE_PADDING));
                ui.label(RichText::new(line).font(Theme::detail_font()).color(colour));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Command;

    /// Every kind of row that Enter does something with: all but a status.
    const EVERY_KIND: [ItemKind; 12] = [
        ItemKind::App,
        ItemKind::Folder,
        ItemKind::File,
        ItemKind::Command(Command::Quit),
        ItemKind::External,
        ItemKind::Web,
        ItemKind::Calculation,
        ItemKind::Keyword,
        ItemKind::Hand,
        ItemKind::Login,
        ItemKind::Task,
        ItemKind::NewTask,
    ];

    #[test]
    fn each_view_has_its_own_name_and_placeholder() {
        assert_ne!(tab_name(Mode::Launcher), tab_name(Mode::Clipboard));
        assert_ne!(placeholder(Mode::Launcher), placeholder(Mode::Clipboard));
    }

    #[test]
    fn the_last_hint_is_always_what_enter_alone_does() {
        let lists = EVERY_KIND.iter().map(|kind| item_hints(*kind)).chain([ENTRY_HINTS]);
        for hints in lists {
            assert_eq!(hints.last().unwrap().keys, ["Enter"], "{hints:?}");
        }
    }

    #[test]
    fn the_web_search_hint_can_be_left_out_of_every_list() {
        for kind in EVERY_KIND {
            let hints = without_web_search(item_hints(kind));
            assert!(!hints.contains(&SEARCH_WEB) && !hints.is_empty(), "{kind:?}");
        }
        assert_eq!(without_web_search(ENTRY_HINTS), ENTRY_HINTS);
    }

    #[test]
    fn only_things_on_disk_can_be_shown_in_a_folder() {
        for kind in EVERY_KIND {
            let on_disk = matches!(kind, ItemKind::File | ItemKind::Folder);
            assert_eq!(item_hints(kind).contains(&SHOW_IN_FOLDER), on_disk, "{kind:?}");
        }
    }

    #[test]
    fn a_status_row_offers_no_keys() {
        assert!(item_hints(ItemKind::Status).is_empty());
    }

    /// Draws the search bar holding `text` at `time` seconds, as a frame would.
    fn draw_bar_at(ctx: &egui::Context, time: f64, secret: bool, text: &str) {
        let theme = Theme::from(&crate::config::ThemeConfig::default().colours());
        let bar = SearchBar { chip: None, placeholder: "", secret };
        let mut query = text.to_owned();
        let input = egui::RawInput { time: Some(time), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            search_bar(ui, &theme, &bar, &mut query);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn ctrl_z_cannot_bring_back_a_typed_master_password() {
        let ctx = egui::Context::default();
        draw_bar_at(&ctx, 0.0, true, "");
        for second in 1..5 {
            draw_bar_at(&ctx, f64::from(second), true, "hunter2");
        }
        draw_bar_at(&ctx, 5.0, false, "");
        for id in [Id::unique("password"), Id::unique("query")] {
            let Some(state) = TextEditState::load(&ctx, id) else { continue };
            let mut undoer = state.undoer();
            let earlier = undoer.undo(&(Default::default(), String::new())).map(|(_, text)| text.clone());
            assert_ne!(earlier.as_deref(), Some("hunter2"), "{id:?}");
        }
    }

    #[test]
    fn no_two_hints_in_a_list_share_their_keys() {
        for kind in EVERY_KIND {
            let hints = item_hints(kind);
            for (index, hint) in hints.iter().enumerate() {
                assert!(hints[index + 1..].iter().all(|other| other.keys != hint.keys), "{kind:?}");
            }
        }
    }
}
