//! What each key does in rServers: Vim's moves, gathered by the viewers' key
//! reader so `gg` and counts work as in rPDF and rView, and a letter for each
//! command. What `s`, `S` and `R` start, stop or restart depends on the row
//! they are pressed on (`jobs`).
//!
//! GPUI hands the window one `Keystroke` per key pressed, typed characters
//! included, so `input_of` sorts them into keys, text and paste first; it is
//! rTasks' own.

use viewer::keys::{Key, Motion, Pending};

use crate::jobs::Verb;
pub use viewer::gpui::{Input, input_of};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Rows down, or up when negative.
    Move(i32),
    /// To the next server's row, or the one before when negative.
    Server(i32),
    /// Half the rows on screen, down or up.
    HalfPage(i32),
    First,
    Last,
    /// The row with this number, counted from one (`3G`).
    GoTo(usize),
    /// `/`: a line to search the rows.
    Search,
    /// Enter or `o`: the selected server's page.
    Open,
    /// `s`, `S`, `R`, `c`: a command for the selected row.
    Run(Verb),
    /// Ctrl+c: stop the command running.
    Cancel,
    /// `r`: ask every server now.
    Refresh,
    /// Escape: clears the search and any message, or closes.
    Escape,
    Quit,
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
                Motion::Move(rows) => Action::Move(rows),
                Motion::HalfPage(times) => Action::HalfPage(times),
                Motion::First => Action::First,
                Motion::Last => Action::Last,
                Motion::GoTo(row) => Action::GoTo(row),
            });
        }
        if press.prefix.is_some() {
            return None;
        }
        let times = press.times();
        let action = match press.key {
            Key::Char('J') | Key::Char('}') => Action::Server(times),
            Key::Char('K') | Key::Char('{') => Action::Server(-times),
            Key::Char('/') => Action::Search,
            Key::Char('o') | Key::Enter => Action::Open,
            Key::Char('s') => Action::Run(Verb::Start),
            Key::Char('S') => Action::Run(Verb::Stop),
            Key::Char('R') => Action::Run(Verb::Restart),
            Key::Char('c') => Action::Run(Verb::Check),
            Key::Ctrl('c') => Action::Cancel,
            Key::Char('r') => Action::Refresh,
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
    fn vim_moves_take_counts_and_gg_goes_to_the_top() {
        assert_eq!(actions("j3kggG"), [Action::Move(1), Action::Move(-3), Action::First, Action::Last]);
        assert_eq!(actions("JK2J"), [Action::Server(1), Action::Server(-1), Action::Server(2)]);
        assert_eq!(actions("3G2gg"), [Action::GoTo(3), Action::GoTo(2)]);
    }

    #[test]
    fn escape_after_a_count_only_drops_it() {
        let mut keys = Keys::default();
        keys.press(Key::Char('5'));
        assert_eq!(keys.press(Key::Escape), None, "the popup stays open");
        assert_eq!(keys.press(Key::Escape), Some(Action::Escape));
    }

    #[test]
    fn half_pages_and_the_arrows_move_too() {
        let mut keys = Keys::default();
        assert_eq!(keys.press(Key::Ctrl('d')), Some(Action::HalfPage(1)));
        assert_eq!(keys.press(Key::Ctrl('u')), Some(Action::HalfPage(-1)));
        assert_eq!(keys.press(Key::Down), Some(Action::Move(1)));
        assert_eq!(keys.press(Key::Enter), Some(Action::Open));
        assert_eq!(keys.press(Key::Escape), Some(Action::Escape));
        assert_eq!(keys.press(Key::Ctrl('c')), Some(Action::Cancel));
    }

    #[test]
    fn the_command_letters_start_stop_restart_and_check() {
        assert_eq!(
            actions("sSRcr/oq"),
            [
                Action::Run(Verb::Start),
                Action::Run(Verb::Stop),
                Action::Run(Verb::Restart),
                Action::Run(Verb::Check),
                Action::Refresh,
                Action::Search,
                Action::Open,
                Action::Quit,
            ]
        );
    }

    #[test]
    fn a_waiting_g_is_shown_until_its_second_key() {
        let mut keys = Keys::default();
        keys.press(Key::Char('g'));
        assert_eq!(keys.waiting(), "g");
        keys.press(Key::Char('x'));
        assert_eq!(keys.waiting(), "");
    }
}
