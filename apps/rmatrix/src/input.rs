//! What comes in from the terminal: typed keys, and its answers about its
//! colours, which arrive in between as escape sequences.

use crate::colours::{Rgb, Slot};

/// Asks for green, the text's colour and the background's, and last for what
/// the terminal can do. Every terminal answers that one, and in order, so its
/// answer says that no more are coming.
pub const QUESTION: &[u8] = b"\x1b]4;2;?\x1b\\\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b[c";

/// Longer than any answer. What does not end by then is not one.
const LONGEST: usize = 256;

const ESCAPE: u8 = 0x1b;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Key(Key),
    Colour(Slot, Rgb),
    /// The whole `QUESTION` has been answered.
    Answered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Character(char),
    Escape,
    CtrlC,
    Up,
    Down,
    Left,
    Right,
}

/// Bytes on their way to being an `Input`: a sequence may come in two parts.
#[derive(Default)]
pub struct Reader(Vec<u8>);

impl Reader {
    pub fn read(&mut self, bytes: &[u8]) -> Vec<Input> {
        self.0.extend_from_slice(bytes);
        let mut found = Vec::new();
        let mut rest = self.0.as_slice();
        while let Some((input, length)) = first(rest) {
            found.extend(input);
            rest = &rest[length..];
        }
        let done = self.0.len() - rest.len();
        self.0.drain(..done);
        found
    }

    /// Whether an unfinished sequence waits for the rest of it.
    pub fn is_waiting(&self) -> bool {
        !self.0.is_empty()
    }

    /// Nothing followed for a while, so a lone escape was the key itself, and
    /// anything longer is dropped.
    pub fn give_up(&mut self) -> Option<Input> {
        let waiting = std::mem::take(&mut self.0);
        (waiting == [ESCAPE]).then_some(Input::Key(Key::Escape))
    }
}

/// The first thing in `bytes`, if it means anything here, and its length;
/// `None` when it is not all there yet.
fn first(bytes: &[u8]) -> Option<(Option<Input>, usize)> {
    match bytes {
        [] => None,
        [ESCAPE, b']', body @ ..] => {
            let end = body.iter().position(|byte| matches!(*byte, 0x07 | ESCAPE));
            match end {
                Some(end) if body[end] == ESCAPE && body.len() == end + 1 => None,
                Some(end) => Some((colour(&body[..end]), 2 + end + if body[end] == ESCAPE { 2 } else { 1 })),
                None => unfinished(bytes),
            }
        }
        [ESCAPE, b'[', body @ ..] => match body.iter().position(|byte| (0x40..=0x7e).contains(byte)) {
            Some(end) => {
                let input = if body[end] == b'c' { Some(Input::Answered) } else { arrow(body[end]) };
                Some((input, 3 + end))
            }
            None => unfinished(bytes),
        },
        [ESCAPE, b'O', last, ..] => Some((arrow(*last), 3)),
        [ESCAPE] | [ESCAPE, b'O'] => None,
        // The second may start a sequence of its own.
        [ESCAPE, ESCAPE, ..] => Some((Some(Input::Key(Key::Escape)), 1)),
        // Alt with a key, which means nothing here.
        [ESCAPE, _, ..] => Some((None, 2)),
        [0x03, ..] => Some((Some(Input::Key(Key::CtrlC)), 1)),
        [byte @ 0x20..=0x7e, ..] => Some((Some(Input::Key(Key::Character(char::from(*byte)))), 1)),
        _ => Some((None, 1)),
    }
}

fn unfinished(bytes: &[u8]) -> Option<(Option<Input>, usize)> {
    (bytes.len() > LONGEST).then_some((None, bytes.len()))
}

fn arrow(last: u8) -> Option<Input> {
    Some(Input::Key(match last {
        b'A' => Key::Up,
        b'B' => Key::Down,
        b'C' => Key::Right,
        b'D' => Key::Left,
        _ => return None,
    }))
}

/// `4;2;rgb:…`, `10;rgb:…` or `11;rgb:…`.
fn colour(body: &[u8]) -> Option<Input> {
    let body = std::str::from_utf8(body).ok()?;
    let (slot, answer) = [("4;2;", Slot::Green), ("10;", Slot::Text), ("11;", Slot::Background)]
        .into_iter()
        .find_map(|(start, slot)| Some((slot, body.strip_prefix(start)?)))?;
    Some(Input::Colour(slot, Rgb::from_answer(answer)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWERS: &[u8] =
        b"\x1b]4;2;rgb:f8f8/baba/8989\x1b\\\x1b]10;rgb:e2e2/e2e2/e2e2\x07\x1b]11;rgb:1313/1313/1313\x1b\\\x1b[?62;22c";

    fn answers() -> Vec<Input> {
        vec![
            Input::Colour(Slot::Green, Rgb(0xf8, 0xba, 0x89)),
            Input::Colour(Slot::Text, Rgb(0xe2, 0xe2, 0xe2)),
            Input::Colour(Slot::Background, Rgb(0x13, 0x13, 0x13)),
            Input::Answered,
        ]
    }

    #[test]
    fn answers_are_read_wherever_they_are_cut() {
        for cut in 0..=ANSWERS.len() {
            let mut reader = Reader::default();
            let mut found = reader.read(&ANSWERS[..cut]);
            found.extend(reader.read(&ANSWERS[cut..]));
            assert_eq!(found, answers(), "cut at {cut}");
            assert!(!reader.is_waiting());
        }
    }

    #[test]
    fn keys_typed_between_answers_are_still_keys() {
        let mut reader = Reader::default();
        let found = reader.read(b"j\x1b]11;rgb:00/00/00\x07k\x1b[A\x1bOB\x03");
        let keys: Vec<Input> = found.into_iter().filter(|input| matches!(input, Input::Key(_))).collect();
        let expected = [Key::Character('j'), Key::Character('k'), Key::Up, Key::Down, Key::CtrlC];
        assert_eq!(keys, expected.map(Input::Key));
    }

    #[test]
    fn a_lone_escape_is_the_key_once_nothing_follows() {
        let mut reader = Reader::default();
        assert_eq!(reader.read(b"\x1b"), []);
        assert!(reader.is_waiting());
        assert_eq!(reader.give_up(), Some(Input::Key(Key::Escape)));
        assert!(!reader.is_waiting());
    }

    #[test]
    fn what_means_nothing_here_is_passed_over() {
        let mut reader = Reader::default();
        // Alt + q, F5, an answer to someone else's question, and é.
        assert_eq!(reader.read("\x1bq\x1b[15~\x1b]52;c;aGk=\x07é".as_bytes()), []);
        assert!(!reader.is_waiting());
    }

    #[test]
    fn a_sequence_that_never_ends_does_not_swallow_the_keys_for_good() {
        let mut reader = Reader::default();
        reader.read(b"\x1b]11;");
        reader.read(&[b'x'; LONGEST]);
        assert_eq!(reader.read(b"q"), [Input::Key(Key::Character('q'))]);
    }
}
