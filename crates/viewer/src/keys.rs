//! Vim keys as both viewers read them. A number typed first is a count for the
//! key after it, a few keys (such as `g`) wait for a second one, and some keys
//! open a line at the bottom of the window to type into. What each key does is
//! up to the viewer; this is only how keys are gathered into presses.

#[cfg(feature = "egui")]
use eframe::egui::{self, Event, Modifiers};

/// A key as a viewer sees it: a typed character, a Ctrl+letter, or a named key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Space,
    ShiftSpace,
    Tab,
    ShiftTab,
    Enter,
    Backspace,
    Escape,
    F11,
}

/// The keys of this frame's `event`, outside the typed line. Typed characters
/// arrive as text; named keys and Ctrl+letters as key presses.
#[cfg(feature = "egui")]
pub fn keys_in(event: &Event) -> Vec<Key> {
    match event {
        // Space arrives as a key too, where Shift+Space can be told apart.
        Event::Text(text) => text.chars().filter(|character| *character != ' ').map(Key::Char).collect(),
        Event::Key { key, pressed: true, modifiers, .. } => key_from(*key, *modifiers).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The keys a viewer knows besides typed characters, which arrive as text.
#[cfg(feature = "egui")]
pub fn key_from(key: egui::Key, modifiers: Modifiers) -> Option<Key> {
    use egui::Key as K;
    if modifiers.ctrl && !modifiers.alt {
        let name = key.name();
        let mut letters = name.chars();
        return match (letters.next(), letters.next()) {
            (Some(letter @ 'A'..='Z'), None) => Some(Key::Ctrl(letter.to_ascii_lowercase())),
            _ => None,
        };
    }
    let key = match key {
        K::ArrowUp => Key::Up,
        K::ArrowDown => Key::Down,
        K::ArrowLeft => Key::Left,
        K::ArrowRight => Key::Right,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        K::Home => Key::Home,
        K::End => Key::End,
        K::Space if modifiers.shift => Key::ShiftSpace,
        K::Space => Key::Space,
        K::Enter => Key::Enter,
        K::Backspace => Key::Backspace,
        K::Escape => Key::Escape,
        K::F11 => Key::F11,
        _ => return None,
    };
    Some(key)
}

/// A key with the count typed before it and the key it followed, if that key
/// waits for a second one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Press {
    pub count: Option<usize>,
    pub prefix: Option<char>,
    pub key: Key,
}

impl Press {
    /// How many times to do it: the count, or once.
    pub fn times(&self) -> i32 {
        self.count.unwrap_or(1).min(i32::MAX as usize) as i32
    }
}

/// More digits than this is a typing slip, not a page or file anyone has.
pub const LONGEST_COUNT: usize = 999_999;

/// What has been typed toward the next press.
#[derive(Debug)]
pub struct Pending {
    /// The keys that wait for a second one, such as `g`.
    prefixes: &'static [char],
    count: Option<usize>,
    prefix: Option<char>,
}

impl Pending {
    pub fn new(prefixes: &'static [char]) -> Self {
        Self { prefixes, count: None, prefix: None }
    }

    /// Takes in `key`, and gives the press it completes. After a prefix any
    /// key completes the press, a digit too, so `g5` is `g` then `5`.
    pub fn press(&mut self, key: Key) -> Option<Press> {
        let count = self.count.take();
        if let Some(prefix) = self.prefix.take() {
            return Some(Press { count, prefix: Some(prefix), key });
        }
        match key {
            Key::Char(digit @ '0'..='9') if digit != '0' || count.is_some() => {
                let digit = digit.to_digit(10).unwrap_or(0) as usize;
                self.count = Some((count.unwrap_or(0) * 10 + digit).min(LONGEST_COUNT));
                None
            }
            Key::Char(prefix) if self.prefixes.contains(&prefix) => {
                self.count = count;
                self.prefix = Some(prefix);
                None
            }
            key => Some(Press { count, prefix: None, key }),
        }
    }

    /// What has been typed so far, for the status line, as Vim shows it.
    pub fn shown(&self) -> String {
        let mut shown = self.count.map(|count| count.to_string()).unwrap_or_default();
        shown.extend(self.prefix);
        shown
    }
}

/// The line typed after a key such as `/` or `:`, and which key opened it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedLine<K> {
    pub kind: K,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineOutcome {
    Typing,
    Cancelled,
    Entered,
}

impl<K> TypedLine<K> {
    pub fn new(kind: K) -> Self {
        Self { kind, text: String::new() }
    }

    /// Takes in one of this frame's events.
    #[cfg(feature = "egui")]
    pub fn take(&mut self, event: &Event) -> LineOutcome {
        match event {
            Event::Text(text) => {
                self.type_text(text);
                LineOutcome::Typing
            }
            Event::Paste(text) => {
                self.type_pasted(text);
                LineOutcome::Typing
            }
            Event::Key { key, pressed: true, modifiers, .. } => {
                key_from(*key, *modifiers).map_or(LineOutcome::Typing, |key| self.press(key))
            }
            _ => LineOutcome::Typing,
        }
    }

    pub fn type_text(&mut self, text: &str) {
        self.text.extend(text.chars().filter(|character| !character.is_control()));
    }

    /// Types what was pasted. A line break becomes a space, as the line is
    /// one line: dropped as the control character it is, it would glue the
    /// last word of one line to the first of the next.
    pub fn type_pasted(&mut self, text: &str) {
        self.type_text(&text.replace("\r\n", " ").replace(['\r', '\n'], " "));
    }

    /// The keys that edit or end the line; what is typed, spaces included,
    /// arrives through `type_text`. As in Vim, Backspace on an empty line closes it.
    pub fn press(&mut self, key: Key) -> LineOutcome {
        match key {
            Key::Enter => LineOutcome::Entered,
            Key::Escape => LineOutcome::Cancelled,
            Key::Backspace if self.text.pop().is_none() => LineOutcome::Cancelled,
            Key::Ctrl('u') => {
                self.text.clear();
                LineOutcome::Typing
            }
            _ => LineOutcome::Typing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn presses(prefixes: &'static [char], text: &str) -> Vec<Press> {
        let mut pending = Pending::new(prefixes);
        text.chars().filter_map(|character| pending.press(Key::Char(character))).collect()
    }

    fn press(count: Option<usize>, prefix: Option<char>, key: char) -> Press {
        Press { count, prefix, key: Key::Char(key) }
    }

    #[test]
    fn a_count_goes_with_the_key_after_it() {
        assert_eq!(presses(&[], "12jk"), [press(Some(12), None, 'j'), press(None, None, 'k')]);
        assert_eq!(press(Some(12), None, 'j').times(), 12);
        assert_eq!(press(None, None, 'j').times(), 1);
    }

    #[test]
    fn zero_is_part_of_a_count_but_never_starts_one() {
        assert_eq!(presses(&[], "10j"), [press(Some(10), None, 'j')]);
        assert_eq!(presses(&[], "0j"), [press(None, None, '0'), press(None, None, 'j')]);
    }

    #[test]
    fn a_huge_count_is_capped() {
        assert_eq!(presses(&[], "99999999999999999999G"), [press(Some(LONGEST_COUNT), None, 'G')]);
    }

    #[test]
    fn a_prefix_waits_for_the_next_key_and_keeps_the_count() {
        assert_eq!(presses(&['g'], "gg"), [press(None, Some('g'), 'g')]);
        assert_eq!(presses(&['g'], "7gg"), [press(Some(7), Some('g'), 'g')]);
        assert_eq!(presses(&['g'], "g5j"), [press(None, Some('g'), '5'), press(None, None, 'j')]);
        assert_eq!(presses(&[], "gg"), [press(None, None, 'g'), press(None, None, 'g')]);
    }

    #[test]
    fn shown_is_the_count_and_a_waiting_prefix() {
        let mut pending = Pending::new(&['g']);
        pending.press(Key::Char('1'));
        pending.press(Key::Char('2'));
        assert_eq!(pending.shown(), "12");
        pending.press(Key::Char('g'));
        assert_eq!(pending.shown(), "12g");
        pending.press(Key::Char('g'));
        assert_eq!(pending.shown(), "");
    }

    #[test]
    #[cfg(feature = "egui")]
    fn named_keys_and_ctrl_letters_are_known() {
        assert_eq!(key_from(egui::Key::D, Modifiers::CTRL), Some(Key::Ctrl('d')));
        assert_eq!(key_from(egui::Key::X, Modifiers::CTRL), Some(Key::Ctrl('x')));
        assert_eq!(key_from(egui::Key::F5, Modifiers::CTRL), None);
        assert_eq!(key_from(egui::Key::Space, Modifiers::SHIFT), Some(Key::ShiftSpace));
        assert_eq!(key_from(egui::Key::Space, Modifiers::NONE), Some(Key::Space));
        assert_eq!(key_from(egui::Key::J, Modifiers::NONE), None, "letters arrive as text");
    }

    #[test]
    #[cfg(feature = "egui")]
    fn text_is_read_as_characters_without_its_spaces() {
        assert_eq!(keys_in(&Event::Text("a b".into())), [Key::Char('a'), Key::Char('b')]);
    }

    #[test]
    fn a_typed_line_takes_text_and_ends_on_enter_or_escape() {
        let mut line = TypedLine::new('/');
        line.type_text("needle\u{7}");
        assert_eq!(line.press(Key::Space), LineOutcome::Typing, "the space itself comes as text");
        line.type_text(" x");
        assert_eq!(line.text, "needle x");
        assert_eq!(line.press(Key::Backspace), LineOutcome::Typing);
        assert_eq!(line.text, "needle ");
        assert_eq!(line.press(Key::Enter), LineOutcome::Entered);
        assert_eq!(line.press(Key::Escape), LineOutcome::Cancelled);
    }

    #[test]
    #[cfg(feature = "egui")]
    fn a_typed_line_takes_pasted_text_from_egui() {
        let mut line = TypedLine::new('/');
        assert_eq!(line.take(&Event::Paste("a b".into())), LineOutcome::Typing);
        assert_eq!(line.text, "a b");
    }

    #[test]
    fn a_pasted_line_break_becomes_one_space() {
        let mut line = TypedLine::new('/');
        line.type_pasted("one\ntwo\r\nthree\tfour");
        assert_eq!(line.text, "one two threefour");
    }

    #[test]
    fn backspace_on_an_empty_line_closes_it_and_ctrl_u_clears_it() {
        let mut line = TypedLine::new(':');
        line.type_text("12");
        assert_eq!(line.press(Key::Ctrl('u')), LineOutcome::Typing);
        assert_eq!(line.text, "");
        assert_eq!(line.press(Key::Backspace), LineOutcome::Cancelled);
    }
}
