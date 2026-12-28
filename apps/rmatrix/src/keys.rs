//! What each key does.

use crate::input::Key;

/// Shown for `?`.
pub const HELP: &str = "j k speed · h l density · c characters · Space pause · q quit";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Slower,
    Faster,
    Thinner,
    Thicker,
    NextCharacters,
    Pause,
    Help,
    Quit,
}

pub fn action(key: Key) -> Option<Action> {
    Some(match key {
        Key::Character('j') | Key::Down => Action::Slower,
        Key::Character('k') | Key::Up => Action::Faster,
        Key::Character('h') | Key::Left => Action::Thinner,
        Key::Character('l') | Key::Right => Action::Thicker,
        Key::Character('c') => Action::NextCharacters,
        Key::Character(' ') => Action::Pause,
        Key::Character('?') => Action::Help,
        Key::Character('q') | Key::Escape | Key::CtrlC => Action::Quit,
        Key::Character(_) => return None,
    })
}
