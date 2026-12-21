//! What each key does in rProjects, gathered by the viewers' key reader, so
//! counts, `gg` and `G` work as in rPDF, rView and rTasks: `5j` moves five
//! rows and `3G` goes to the third.
//!
//! GPUI hands the window one `Keystroke` per key pressed, typed characters
//! included, so `input_of` sorts them into keys, text and paste first, as
//! rTasks' does.

pub use viewer::gpui::{Input, input_of};
use viewer::keys::{Key, Pending};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Rows down, or up when negative.
    Move(i32),
    /// Half the rows on screen, down or up.
    HalfPage(i32),
    First,
    Last,
    /// The row with this number, counted from one (`3G`).
    GoTo(usize),
    /// `/`: a line to search the projects.
    Search,
    /// Enter or `o`: the project in tmux, as `tmux-project open` opens it.
    Open,
    /// `a`: the project's Claude Code session, the waiting one first.
    Agent,
    /// `w`: the next project with a session waiting for an answer.
    NextWaiting,
    /// `f`: fetches the selected project's remotes.
    Fetch,
    /// `F`: fetches every project's.
    FetchAll,
    /// `r`: looks for the projects again and reads them all.
    Refresh,
    Quit,
    /// Escape: clears the search or a message, or else closes.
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
        if press.prefix == Some('g') {
            return (press.key == Key::Char('g')).then_some(match press.count {
                Some(row) => Action::GoTo(row),
                None => Action::First,
            });
        }
        // As in Vim, Escape after a count drops the count and does nothing else.
        if press.key == Key::Escape && press.count.is_some() {
            return None;
        }
        let times = press.times();
        let action = match press.key {
            Key::Char('j') | Key::Down | Key::Ctrl('j' | 'n') => Action::Move(times),
            Key::Char('k') | Key::Up | Key::Ctrl('k' | 'p') => Action::Move(-times),
            Key::Ctrl('d') | Key::PageDown => Action::HalfPage(times),
            Key::Ctrl('u') | Key::PageUp => Action::HalfPage(-times),
            Key::Char('G') | Key::End => match press.count {
                Some(row) => Action::GoTo(row),
                None => Action::Last,
            },
            Key::Home => Action::First,
            Key::Char('/') => Action::Search,
            Key::Char('o') | Key::Enter => Action::Open,
            Key::Char('a') => Action::Agent,
            Key::Char('w') => Action::NextWaiting,
            Key::Char('f') => Action::Fetch,
            Key::Char('F') => Action::FetchAll,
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
    fn j_and_k_move_with_a_count_and_gg_and_g_go_to_the_ends() {
        assert_eq!(
            actions("jk5jggG"),
            [Action::Move(1), Action::Move(-1), Action::Move(5), Action::First, Action::Last]
        );
        assert_eq!(actions("3G12gg"), [Action::GoTo(3), Action::GoTo(12)]);
    }

    #[test]
    fn the_project_keys() {
        assert_eq!(
            actions("/oawfFrq"),
            [
                Action::Search,
                Action::Open,
                Action::Agent,
                Action::NextWaiting,
                Action::Fetch,
                Action::FetchAll,
                Action::Refresh,
                Action::Quit
            ]
        );
        let mut keys = Keys::default();
        assert_eq!(keys.press(Key::Enter), Some(Action::Open));
        assert_eq!(keys.press(Key::Ctrl('d')), Some(Action::HalfPage(1)));
        assert_eq!(keys.press(Key::Ctrl('u')), Some(Action::HalfPage(-1)));
        assert_eq!(keys.press(Key::Escape), Some(Action::Escape));
    }

    #[test]
    fn escape_after_a_count_or_g_only_drops_it() {
        let mut keys = Keys::default();
        for waiting in ['5', 'g'] {
            keys.press(Key::Char(waiting));
            assert_eq!(keys.press(Key::Escape), None, "after {waiting}");
            assert_eq!(keys.waiting(), "");
        }
        assert_eq!(keys.press(Key::Escape), Some(Action::Escape));
    }

    #[test]
    fn a_waiting_count_or_g_is_shown_until_its_key() {
        let mut keys = Keys::default();
        keys.press(Key::Char('4'));
        keys.press(Key::Char('g'));
        assert_eq!(keys.waiting(), "4g");
        keys.press(Key::Char('x'));
        assert_eq!(keys.waiting(), "");
    }
}
