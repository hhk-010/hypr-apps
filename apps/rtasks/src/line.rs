//! A line being typed with a cursor that moves, for a new task and for the
//! words of one being changed: the viewers' typed line only grows and shrinks
//! at its end, which suits a search but not mending a sentence.

use gpui::Keystroke;
use viewer::gpui::Input;
use viewer::keys::{Key, LineOutcome};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    text: String,
    /// Bytes from the start, always between two characters.
    cursor: usize,
    /// Keeps line breaks, as a description has.
    many_lines: bool,
}

impl Line {
    /// `text` with the cursor at its end.
    pub fn new(text: &str) -> Self {
        Self { text: text.to_owned(), cursor: text.len(), many_lines: false }
    }

    pub fn with_many_lines(text: &str) -> Self {
        Self { many_lines: true, ..Self::new(text) }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Puts `with` in place of the bytes in `range`, and the cursor after it.
    pub fn replace(&mut self, range: std::ops::Range<usize>, with: &str) {
        self.text.replace_range(range.clone(), with);
        self.cursor = range.start + with.len();
    }

    fn insert(&mut self, text: &str) {
        let kept: String =
            text.chars().filter(|character| !character.is_control() || self.many_lines && *character == '\n').collect();
        self.replace(self.cursor..self.cursor, &kept);
    }

    /// The keys that `viewer::gpui::input_of` leaves alone, as no other line
    /// has a use for them. True if it was one.
    pub fn take_stroke(&mut self, stroke: &Keystroke) -> bool {
        let (ctrl, shift) = (stroke.modifiers.control, stroke.modifiers.shift);
        match stroke.key.as_str() {
            "delete" if ctrl => self.replace(self.cursor..self.word_after(), ""),
            "delete" => self.replace(self.cursor..self.after(), ""),
            "backspace" if ctrl => self.replace(self.word_before()..self.cursor, ""),
            "left" if ctrl => self.cursor = self.word_before(),
            "right" if ctrl => self.cursor = self.word_after(),
            "enter" if shift && self.many_lines => self.insert("\n"),
            _ => return false,
        }
        true
    }

    /// One input, as `TypedLine::take_input` takes it.
    pub fn take_input(&mut self, input: Input, paste: impl FnOnce() -> Option<String>) -> LineOutcome {
        match input {
            Input::Text(text) => self.insert(&text),
            Input::Key(Key::Space | Key::ShiftSpace) => self.insert(" "),
            Input::Paste => {
                let text = paste().unwrap_or_default().replace("\r\n", "\n");
                let text = text.trim_matches('\n');
                // Dropped, a break would glue two words together.
                if self.many_lines { self.insert(text) } else { self.insert(&text.replace('\n', " ")) }
            }
            Input::Key(Key::Enter) => return LineOutcome::Entered,
            Input::Key(Key::Escape) => return LineOutcome::Cancelled,
            Input::Key(Key::Backspace) if self.text.is_empty() => return LineOutcome::Cancelled,
            Input::Key(Key::Backspace) => self.replace(self.before()..self.cursor, ""),
            Input::Key(Key::Left) => self.cursor = self.before(),
            Input::Key(Key::Right) => self.cursor = self.after(),
            Input::Key(Key::Home | Key::Ctrl('a')) => self.cursor = 0,
            Input::Key(Key::End | Key::Ctrl('e')) => self.cursor = self.text.len(),
            Input::Key(Key::Ctrl('w')) => self.replace(self.word_before()..self.cursor, ""),
            Input::Key(Key::Ctrl('u')) => self.replace(0..self.cursor, ""),
            Input::Key(_) => {}
        }
        LineOutcome::Typing
    }

    fn before(&self) -> usize {
        self.text[..self.cursor].char_indices().next_back().map_or(0, |(at, _)| at)
    }

    fn after(&self) -> usize {
        self.text[self.cursor..].chars().next().map_or(self.cursor, |next| self.cursor + next.len_utf8())
    }

    fn word_before(&self) -> usize {
        let words = self.text[..self.cursor].trim_end();
        words.char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(at, space)| at + space.len_utf8())
    }

    fn word_after(&self) -> usize {
        let rest = &self.text[self.cursor..];
        let spaces = rest.len() - rest.trim_start().len();
        let word = rest[spaces..].find(char::is_whitespace).unwrap_or(rest.len() - spaces);
        self.cursor + spaces + word
    }
}

#[cfg(test)]
mod tests {
    use gpui::Modifiers;

    use super::*;

    fn press(line: &mut Line, key: Key) -> LineOutcome {
        line.take_input(Input::Key(key), || None)
    }

    fn stroke(line: &mut Line, key: &str, control: bool, shift: bool) -> bool {
        let modifiers = Modifiers { control, shift, ..Modifiers::default() };
        line.take_stroke(&Keystroke { modifiers, key: key.into(), key_char: None })
    }

    #[test]
    fn typing_goes_in_at_the_cursor() {
        let mut line = Line::new("Pay ret");
        press(&mut line, Key::Left);
        line.take_input(Input::Text("n".into()), || None);
        assert_eq!((line.text(), line.cursor()), ("Pay rent", 7));
        press(&mut line, Key::Home);
        line.take_input(Input::Text("→".into()), || None);
        press(&mut line, Key::Backspace);
        assert_eq!((line.text(), line.cursor()), ("Pay rent", 0));
        assert_eq!(press(&mut line, Key::Backspace), LineOutcome::Typing, "only an empty line is left by Backspace");
    }

    #[test]
    fn words_are_passed_and_deleted_whole() {
        let mut line = Line::new("Pay the rent ");
        press(&mut line, Key::Ctrl('w'));
        assert_eq!(line.text(), "Pay the ");
        assert!(stroke(&mut line, "left", true, false));
        assert_eq!(line.cursor(), 4);
        assert!(stroke(&mut line, "delete", true, false));
        assert_eq!(line.text(), "Pay  ");
        press(&mut line, Key::Ctrl('u'));
        assert_eq!(line.text(), " ", "what is after the cursor stays");
        assert!(!stroke(&mut line, "tab", false, false));
    }

    #[test]
    fn only_a_line_for_many_lines_keeps_line_breaks() {
        let mut one = Line::new("a");
        one.take_input(Input::Paste, || Some("b\r\nc\n".into()));
        assert_eq!(one.text(), "ab c");
        assert!(!stroke(&mut one, "enter", false, true));
        let mut many = Line::with_many_lines("a");
        assert!(stroke(&mut many, "enter", false, true));
        many.take_input(Input::Paste, || Some("b\r\nc\n".into()));
        assert_eq!(many.text(), "a\nb\nc");
    }
}
