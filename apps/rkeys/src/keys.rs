//! What each key does in rKeys: Vim's moves, gathered by the viewers' key
//! reader, so `5j`, `gg` and `G` work as in rPDF and rTasks. `h` and `l` (or
//! `{` and `}`) go by sections, `[` and `]` by places.
//!
//! GPUI hands the window one `Keystroke` per key pressed, typed characters
//! included, so `input_of` sorts them into keys and text first.

pub use viewer::gpui::{Input, input_of};
use viewer::keys::{Key, Motion, Pending};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Binds down, or up when negative.
    Move(i32),
    /// Half the rows on screen, down or up.
    HalfPage(i32),
    First,
    Last,
    /// The bind with this number, counted from one (`12G`).
    GoTo(usize),
    /// The next section's first bind, or back when false.
    Section(bool),
    /// The next place's first bind, or back when false.
    Place(bool),
    /// `/`: the search line.
    Search,
    Reload,
    Quit,
    /// Escape: clears a kept search, or closes the window when there is none.
    Escape,
}

#[derive(Debug)]
pub struct Keys(Pending);

impl Default for Keys {
    fn default() -> Self {
        Self(Pending::new(&['g']))
    }
}

impl Keys {
    pub fn press(&mut self, key: Key) -> Option<Action> {
        let press = self.0.press(key)?;
        if let Some(motion) = press.list_motion() {
            return Some(match motion {
                Motion::Move(binds) => Action::Move(binds),
                Motion::HalfPage(times) => Action::HalfPage(times),
                Motion::First => Action::First,
                Motion::Last => Action::Last,
                Motion::GoTo(bind) => Action::GoTo(bind),
            });
        }
        if press.prefix.is_some() {
            return None;
        }
        let action = match press.key {
            Key::Char('l' | '}') | Key::Right => Action::Section(true),
            Key::Char('h' | '{') | Key::Left => Action::Section(false),
            Key::Char(']') => Action::Place(true),
            Key::Char('[') => Action::Place(false),
            Key::Char('/') => Action::Search,
            Key::Char('r') => Action::Reload,
            Key::Char('q') => Action::Quit,
            Key::Escape => Action::Escape,
            _ => return None,
        };
        Some(action)
    }

    /// What has been typed toward the next action, for the status line.
    pub fn waiting(&self) -> String {
        self.0.shown()
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    fn actions(text: &str) -> Vec<Action> {
        let mut keys = Keys::default();
        text.chars().filter_map(|character| keys.press(Key::Char(character))).collect()
    }

    #[test]
    fn j_and_k_move_with_a_count_and_gg_and_g_go_to_the_ends() {
        assert_eq!(actions("j5kggG"), [Action::Move(1), Action::Move(-5), Action::First, Action::Last]);
        assert_eq!(actions("12G3gg"), [Action::GoTo(12), Action::GoTo(3)]);
    }

    #[test]
    fn escape_after_a_count_only_drops_it() {
        let mut keys = Keys::default();
        keys.press(Key::Char('3'));
        assert_eq!(keys.press(Key::Escape), None);
        assert_eq!(keys.press(Key::Escape), Some(Action::Escape));
    }

    #[test]
    fn sections_and_places_have_keys_of_their_own() {
        assert_eq!(
            actions("lh}{]["),
            [
                Action::Section(true),
                Action::Section(false),
                Action::Section(true),
                Action::Section(false),
                Action::Place(true),
                Action::Place(false),
            ]
        );
    }

    #[test]
    fn the_sheets_other_keys() {
        assert_eq!(actions("/rq"), [Action::Search, Action::Reload, Action::Quit]);
        let mut keys = Keys::default();
        assert_eq!(keys.press(Key::Ctrl('d')), Some(Action::HalfPage(1)));
        assert_eq!(keys.press(Key::Ctrl('u')), Some(Action::HalfPage(-1)));
        assert_eq!(keys.press(Key::Escape), Some(Action::Escape));
        assert_eq!(keys.press(Key::Enter), None, "Enter runs nothing: the sheet only shows the keys");
    }

    #[test]
    fn a_waiting_g_is_shown_until_its_second_key() {
        let mut keys = Keys::default();
        keys.press(Key::Char('g'));
        assert_eq!(keys.waiting(), "g");
        assert_eq!(keys.press(Key::Char('j')), None, "g then j is nothing");
        assert_eq!(keys.waiting(), "");
    }
}
