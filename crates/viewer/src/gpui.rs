//! The status line, the key hints and the key reader for the apps drawn with
//! GPUI (rTasks, rServers, rProjects, rWalls, rLibrary), so their windows
//! look and answer keys alike, as `bars` does for the egui viewers.
//!
//! GPUI hands the window one `Keystroke` per key pressed, typed characters
//! included, so `input_of` sorts them into keys, text and paste first.

use ::gpui::prelude::*;
use ::gpui::{
    AbsoluteLength, AnyElement, Div, EdgesRefinement, Keystroke, Rgba, SharedString, TextStyle, Window, div, px, rgb,
};

use crate::bars::{FOOTER_GAP, FOOTER_HEIGHT, Hint, PADDING, STATUS_HEIGHT, fitting};
use crate::font;
use crate::keys::{Key, LineOutcome, TypedLine};
use crate::palette::{BAR, MUTED, TEXT};

/// One key press on the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// A named key or Ctrl+letter.
    Key(Key),
    /// What the key types, which goes into an open line; outside one each
    /// character is a `Key::Char`.
    Text(String),
    /// Ctrl+V or Shift+Insert: the clipboard, into an open line.
    Paste,
}

/// What `keystroke` is, or `None` for a key the apps leave alone, such as one
/// held with Super, which belongs to the desktop.
pub fn input_of(keystroke: &Keystroke) -> Option<Input> {
    let modifiers = &keystroke.modifiers;
    if modifiers.platform {
        return None;
    }
    let key = keystroke.key.as_str();
    if modifiers.control && !modifiers.alt {
        let mut letters = key.chars();
        return match (letters.next(), letters.next()) {
            (Some('v'), None) => Some(Input::Paste),
            (Some(letter @ 'a'..='z'), None) => Some(Input::Key(Key::Ctrl(letter))),
            _ => None,
        };
    }
    let named = match key {
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "home" => Key::Home,
        "end" => Key::End,
        "space" if modifiers.shift => Key::ShiftSpace,
        "space" => Key::Space,
        "tab" if modifiers.shift => Key::ShiftTab,
        "tab" => Key::Tab,
        "enter" => Key::Enter,
        "backspace" => Key::Backspace,
        "escape" => Key::Escape,
        "f11" => Key::F11,
        "insert" if modifiers.shift => return Some(Input::Paste),
        _ => {
            let text = keystroke.key_char.as_deref().filter(|text| !text.is_empty())?;
            return Some(Input::Text(text.to_owned()));
        }
    };
    Some(Input::Key(named))
}

impl<K> TypedLine<K> {
    /// Takes in one input while the line is open. `input_of` gives a space as
    /// `Key::Space`, which a line types rather than presses; `paste` reads the
    /// clipboard, asked only for a paste.
    pub fn take_input(&mut self, input: Input, paste: impl FnOnce() -> Option<String>) -> LineOutcome {
        match input {
            Input::Text(text) => self.type_text(&text),
            Input::Key(Key::Space | Key::ShiftSpace) => self.type_text(" "),
            Input::Paste => self.type_pasted(&paste().unwrap_or_default()),
            Input::Key(key) => return self.press(key),
        }
        LineOutcome::Typing
    }
}

/// What the status line shows: on the left a message or the line being typed,
/// and on the right where the cursor is.
pub struct Status {
    pub left: String,
    pub colour: u32,
    /// Draws a cursor after the left text, while a line is being typed.
    pub typing: bool,
    pub right: String,
}

/// The status line above the key hints.
pub fn status_line(status: Status) -> Div {
    let left = div().min_w_0().whitespace_nowrap().overflow_hidden().text_color(rgb(status.colour));
    // While typing, the end of a long line is what matters.
    let left = if status.typing { left.text_ellipsis_start() } else { left.text_ellipsis() };
    div()
        .flex_none()
        .h(px(STATUS_HEIGHT))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .px(px(PADDING))
        .bg(rgb(BAR.get()))
        .text_size(px(13.5))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .child(left.child(status.left))
                .when(status.typing, |line| {
                    line.child(div().flex_none().w(px(1.0)).h(px(16.0)).ml(px(1.0)).bg(rgb(TEXT.get())))
                }),
        )
        .child(div().flex_none().text_color(rgb(MUTED.get())).child(status.right))
}

/// The desktop's font, for a window's outermost element, or GPUI's own choice
/// without fontconfig.
pub fn font_family() -> SharedString {
    font::text_family().map_or_else(|| ".SystemUIFont".into(), SharedString::from)
}

/// The style to measure text in while a window is being built: its elements
/// only take on the window's font once they are laid out.
pub fn text_style(window: &Window) -> TextStyle {
    TextStyle { font_family: font_family(), ..window.text_style() }
}

/// The key hints, each key bright and what it does dimmer, as many as fit.
pub fn hint_row(hints: &[Hint], window: &mut Window) -> Div {
    let size = px(12.0);
    let style = text_style(window);
    let width = |text: &'static str| {
        window.text_system().shape_line(text.into(), size, &[style.to_run(text.len())], None).width.as_f32()
    };
    let widths: Vec<f32> = hints.iter().map(|(key, does)| width(key) + 6.0 + width(does)).collect();
    let shown = fitting(&widths, FOOTER_GAP, window.viewport_size().width.as_f32() - 2.0 * PADDING);
    div()
        .flex_none()
        .h(px(FOOTER_HEIGHT))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(FOOTER_GAP))
        .px(px(PADDING))
        .overflow_hidden()
        .text_size(size)
        .children(hints.iter().take(shown).map(|(key, does)| {
            div()
                .flex_none()
                .flex()
                .flex_row()
                .gap(px(6.0))
                .child(div().text_color(rgb(TEXT.get())).child(*key))
                .child(div().text_color(rgb(MUTED.get())).child(*does))
        }))
}

/// Text in the middle of an area, for when there are no rows to show.
pub fn note(text: impl Into<SharedString>, colour: u32) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .px(px(20.0))
        .child(div().text_center().text_size(px(14.0)).text_color(rgb(colour)).child(text.into()))
        .into_any_element()
}

/// A circle's or a box's edge, thinner than GPUI's two-pixel border and
/// thicker than its one.
pub fn ring<E: Styled>(mut element: E, colour: Rgba) -> E {
    let width = AbsoluteLength::from(px(1.5));
    element.style().border_widths =
        EdgesRefinement { top: Some(width), right: Some(width), bottom: Some(width), left: Some(width) };
    element.border_color(colour)
}

/// A palette colour seen through to the background by `opacity`.
pub fn faded(colour: u32, opacity: f32) -> Rgba {
    Rgba { a: opacity, ..rgb(colour) }
}

#[cfg(test)]
mod tests {
    use ::gpui::Modifiers;

    use super::*;

    fn stroke(key: &str, key_char: Option<&str>, modifiers: Modifiers) -> Keystroke {
        Keystroke { modifiers, key: key.to_owned(), key_char: key_char.map(str::to_owned) }
    }

    fn plain() -> Modifiers {
        Modifiers::default()
    }

    fn ctrl() -> Modifiers {
        Modifiers { control: true, ..Modifiers::default() }
    }

    fn shift() -> Modifiers {
        Modifiers { shift: true, ..Modifiers::default() }
    }

    #[test]
    fn a_line_types_text_spaces_and_pastes_and_ends_on_its_keys() {
        let mut line = TypedLine::new('/');
        let nothing = || panic!("the clipboard is read only for a paste");
        assert_eq!(line.take_input(Input::Text("a".into()), nothing), LineOutcome::Typing);
        assert_eq!(line.take_input(Input::Key(Key::ShiftSpace), nothing), LineOutcome::Typing);
        assert_eq!(line.take_input(Input::Paste, || Some("b\nc".into())), LineOutcome::Typing);
        assert_eq!(line.text, "a b c");
        assert_eq!(line.take_input(Input::Key(Key::Tab), nothing), LineOutcome::Typing);
        assert_eq!(line.take_input(Input::Key(Key::Enter), nothing), LineOutcome::Entered);
    }

    #[test]
    fn a_typed_character_is_text_and_shift_gives_its_capital() {
        assert_eq!(input_of(&stroke("j", Some("j"), plain())), Some(Input::Text("j".into())));
        assert_eq!(input_of(&stroke("g", Some("G"), shift())), Some(Input::Text("G".into())));
        assert_eq!(input_of(&stroke("/", Some("/"), plain())), Some(Input::Text("/".into())));
    }

    #[test]
    fn named_keys_and_ctrl_letters_are_keys() {
        assert_eq!(input_of(&stroke("d", None, ctrl())), Some(Input::Key(Key::Ctrl('d'))));
        assert_eq!(input_of(&stroke("pagedown", None, plain())), Some(Input::Key(Key::PageDown)));
        assert_eq!(input_of(&stroke("enter", None, plain())), Some(Input::Key(Key::Enter)));
        assert_eq!(input_of(&stroke("space", Some(" "), plain())), Some(Input::Key(Key::Space)));
        assert_eq!(input_of(&stroke("space", Some(" "), shift())), Some(Input::Key(Key::ShiftSpace)));
        assert_eq!(input_of(&stroke("f5", None, ctrl())), None);
    }

    #[test]
    fn tab_is_a_key_and_shift_tab_goes_back() {
        assert_eq!(input_of(&stroke("tab", None, plain())), Some(Input::Key(Key::Tab)));
        assert_eq!(input_of(&stroke("tab", None, shift())), Some(Input::Key(Key::ShiftTab)));
    }

    #[test]
    fn ctrl_v_and_shift_insert_paste() {
        assert_eq!(input_of(&stroke("v", None, ctrl())), Some(Input::Paste));
        assert_eq!(input_of(&stroke("insert", None, shift())), Some(Input::Paste));
    }

    #[test]
    fn super_keys_and_keys_that_type_nothing_are_left_alone() {
        let super_key = Modifiers { platform: true, ..Modifiers::default() };
        assert_eq!(input_of(&stroke("t", Some("t"), super_key)), None);
        assert_eq!(input_of(&stroke("f2", None, plain())), None);
    }
}
