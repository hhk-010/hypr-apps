//! What each key does in rTasks: the Todoist panel's keys, gathered by the
//! viewers' key reader, so `gg` and `G` work as in rPDF and rView. A digit
//! jumps to that list, as in the panel, so counts are not used here; `t` waits
//! for the number of the label to add or remove.
//!
//! GPUI hands the window one `Keystroke` per key pressed, typed characters
//! included, so `input_of` sorts them into keys, text and paste first.

pub use viewer::gpui::{Input, input_of};
use viewer::keys::{Key, Pending};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Tasks down, or up when negative.
    Move(i32),
    /// Half the rows on screen, down or up.
    HalfPage(i32),
    First,
    Last,
    /// Lists on, or back when negative.
    Lists(i32),
    /// The list with this number, counted from one.
    GoToList(usize),
    /// `/`: a line to search every task.
    Search,
    /// `a`: a line to add a task with Todoist's Quick Add words.
    Add,
    /// `x`: ticks the selected task off.
    Done,
    /// `t` and a number: adds or removes that label, counted from one.
    ToggleLabel(usize),
    /// `e`: the task's card, to change it.
    Edit,
    /// Enter or `o`: the task's page in Todoist.
    Open,
    Refresh,
    Quit,
    /// Escape: clears the search and any message.
    Clear,
}

#[derive(Debug)]
pub struct Keys(Pending);

impl Default for Keys {
    fn default() -> Self {
        Self(Pending::new(&['g', 't']))
    }
}

impl Keys {
    pub fn press(&mut self, key: Key) -> Option<Action> {
        if let Key::Char(digit @ '1'..='9') = key
            && self.0.shown().is_empty()
        {
            return Some(Action::GoToList(digit as usize - '0' as usize));
        }
        let press = self.0.press(key)?;
        match press.prefix {
            Some('g') => return (press.key == Key::Char('g')).then_some(Action::First),
            Some('t') => {
                return match press.key {
                    Key::Char(digit @ '1'..='9') => Some(Action::ToggleLabel(digit as usize - '0' as usize)),
                    _ => None,
                };
            }
            _ => {}
        }
        let action = match press.key {
            Key::Char('j' | 'n') | Key::Down | Key::Ctrl('j' | 'n') => Action::Move(1),
            Key::Char('k' | 'N') | Key::Up | Key::Ctrl('k' | 'p') => Action::Move(-1),
            Key::Ctrl('d') | Key::PageDown => Action::HalfPage(1),
            Key::Ctrl('u') | Key::PageUp => Action::HalfPage(-1),
            Key::Char('G') | Key::End => Action::Last,
            Key::Home => Action::First,
            Key::Char('l') | Key::Right => Action::Lists(1),
            Key::Char('h') | Key::Left => Action::Lists(-1),
            Key::Char('/') => Action::Search,
            Key::Char('a') => Action::Add,
            Key::Char('e') => Action::Edit,
            Key::Char('x') => Action::Done,
            Key::Char('o') | Key::Enter => Action::Open,
            Key::Char('r') => Action::Refresh,
            Key::Char('q') => Action::Quit,
            Key::Escape => Action::Clear,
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
    fn j_and_k_move_and_gg_and_g_go_to_the_ends() {
        assert_eq!(actions("jkggG"), [Action::Move(1), Action::Move(-1), Action::First, Action::Last]);
    }

    #[test]
    fn a_digit_jumps_to_a_list_rather_than_counting() {
        assert_eq!(actions("3j"), [Action::GoToList(3), Action::Move(1)]);
        assert_eq!(actions("0"), [], "there is no list nought");
    }

    #[test]
    fn t_and_a_digit_toggle_a_label() {
        assert_eq!(actions("t2"), [Action::ToggleLabel(2)]);
        assert_eq!(actions("tjk"), [Action::Move(-1)], "t then a letter does nothing and is forgotten");
    }

    #[test]
    fn a_waiting_prefix_is_shown_until_its_second_key() {
        let mut keys = Keys::default();
        keys.press(Key::Char('t'));
        assert_eq!(keys.waiting(), "t");
        keys.press(Key::Char('1'));
        assert_eq!(keys.waiting(), "");
    }

    #[test]
    fn the_panels_other_keys_still_work() {
        let mut keys = Keys::default();
        assert_eq!(keys.press(Key::Ctrl('j')), Some(Action::Move(1)));
        assert_eq!(keys.press(Key::Ctrl('d')), Some(Action::HalfPage(1)));
        assert_eq!(keys.press(Key::Ctrl('u')), Some(Action::HalfPage(-1)));
        assert_eq!(keys.press(Key::Enter), Some(Action::Open));
        assert_eq!(keys.press(Key::Escape), Some(Action::Clear));
        assert_eq!(
            actions("nNhl/aexrq"),
            [
                Action::Move(1),
                Action::Move(-1),
                Action::Lists(-1),
                Action::Lists(1),
                Action::Search,
                Action::Add,
                Action::Edit,
                Action::Done,
                Action::Refresh,
                Action::Quit,
            ]
        );
    }
}
