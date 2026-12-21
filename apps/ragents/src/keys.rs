//! What each key does in the popup: `j` and `k` move (with a count), `gg`
//! and `G` go to the first and last session, Enter goes to the session's tmux
//! window, `x` forgets a session that is gone, `q` and Escape close.

use viewer::keys::{Key, Pending};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Move(i64),
    First,
    Last,
    /// Counted from one.
    GoTo(usize),
    Go,
    Forget,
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
        let (count, times) = (press.count, i64::from(press.times()));
        if let Some(prefix) = press.prefix {
            return match (prefix, press.key) {
                ('g', Key::Char('g')) => Some(count.map_or(Action::First, Action::GoTo)),
                _ => None,
            };
        }
        Some(match press.key {
            Key::Char('j') | Key::Down => Action::Move(times),
            Key::Char('k') | Key::Up => Action::Move(-times),
            Key::Char('G') => count.map_or(Action::Last, Action::GoTo),
            Key::Home => Action::First,
            Key::End => Action::Last,
            Key::Enter => Action::Go,
            Key::Char('x') => Action::Forget,
            Key::Char('q') | Key::Escape => Action::Quit,
            _ => return None,
        })
    }

    pub fn pending(&self) -> String {
        self.0.shown()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(text: &str) -> Vec<Action> {
        let mut keys = Keys::default();
        text.chars().filter_map(|character| keys.press(Key::Char(character))).collect()
    }

    #[test]
    fn j_and_k_move_with_counts_and_g_goes_to_the_ends() {
        assert_eq!(chars("j3jk"), [Action::Move(1), Action::Move(3), Action::Move(-1)]);
        assert_eq!(chars("ggG2G3gg"), [Action::First, Action::Last, Action::GoTo(2), Action::GoTo(3)]);
    }

    #[test]
    fn enter_goes_x_forgets_and_q_or_escape_closes() {
        let mut keys = Keys::default();
        let named: Vec<Action> =
            [Key::Enter, Key::Escape, Key::Down].into_iter().filter_map(|key| keys.press(key)).collect();
        assert_eq!(named, [Action::Go, Action::Quit, Action::Move(1)]);
        assert_eq!(chars("xq"), [Action::Forget, Action::Quit]);
    }
}
