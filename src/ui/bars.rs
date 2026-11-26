//! The fixed parts of the window: the search bar on top, messages under it,
//! and the key hints at the bottom.

use eframe::egui::{Align, Frame, Id, Layout, RichText, Sense, TextEdit, Ui, Vec2};

use super::symbols::{self, Symbol};
use super::theme::{SIDE_PADDING, Theme};
use crate::events::Mode;

const SEARCH_SYMBOL_SIZE: f32 = 22.0;
const MESSAGE_PADDING: i8 = 8;

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Launcher => "Apps & Files",
        Mode::Clipboard => "Clipboard",
    }
}

fn placeholder(mode: Mode) -> &'static str {
    match mode {
        Mode::Launcher => "Search apps, files and folders",
        Mode::Clipboard => "Search what you copied",
    }
}

/// The keys that act on the selected row, shown so they need no memorising.
pub fn hints(mode: Mode) -> &'static str {
    match mode {
        Mode::Launcher => "Enter  Open      Ctrl+Enter  Show in folder      Tab  Clipboard      Esc  Close",
        Mode::Clipboard => "Enter  Paste      Ctrl+Enter  Copy      Ctrl+D  Delete      Tab  Apps      Esc  Close",
    }
}

/// Draws the query box, which always has the keyboard. True when the text
/// was edited this frame.
pub fn search_bar(ui: &mut Ui, theme: &Theme, mode: Mode, query: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal_centered(|ui| {
        ui.add_space(SIDE_PADDING);
        let (magnifier, _) = ui.allocate_exact_size(Vec2::splat(SEARCH_SYMBOL_SIZE), Sense::hover());
        symbols::paint(ui.painter(), Symbol::Search, magnifier, theme.muted);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(SIDE_PADDING);
            ui.label(RichText::new(mode_name(mode)).font(Theme::detail_font()).color(theme.accent));
            changed = query_box(ui, theme, mode, query);
        });
    });
    changed
}

fn query_box(ui: &mut Ui, theme: &Theme, mode: Mode, query: &mut String) -> bool {
    let hint = RichText::new(placeholder(mode)).color(theme.muted);
    let edit = TextEdit::singleline(query)
        .id(Id::unique("query"))
        .hint_text(hint)
        .font(Theme::query_font())
        .text_color(theme.text)
        .frame(Frame::NONE)
        .desired_width(ui.available_width())
        .lock_focus(true);
    let response = ui.add(edit);
    response.request_focus();
    response.changed()
}

pub fn hint_bar(ui: &mut Ui, theme: &Theme, mode: Mode) {
    ui.horizontal_centered(|ui| {
        ui.add_space(SIDE_PADDING);
        ui.label(RichText::new(hints(mode)).font(Theme::detail_font()).color(theme.muted));
    });
}

/// Problems the user should know about: a broken config, a taken hotkey, a
/// file that would not open.
pub fn messages(ui: &mut Ui, theme: &Theme, lines: &[String]) {
    Frame::new().inner_margin(MESSAGE_PADDING).show(ui, |ui| {
        for line in lines {
            ui.horizontal(|ui| {
                ui.add_space(SIDE_PADDING - f32::from(MESSAGE_PADDING));
                ui.label(RichText::new(line).font(Theme::detail_font()).color(theme.warning));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_names_itself_and_points_to_the_other() {
        assert!(hints(Mode::Launcher).contains("Tab  Clipboard"));
        assert!(hints(Mode::Clipboard).contains("Tab  Apps"));
        assert_ne!(mode_name(Mode::Launcher), mode_name(Mode::Clipboard));
        assert_ne!(placeholder(Mode::Launcher), placeholder(Mode::Clipboard));
    }
}
