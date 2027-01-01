//! What each Vim key does in rView. A number typed first repeats the key
//! after it or names a file, `gg` goes to the first file, and `:` opens a line
//! at the bottom of the window. The same keys move a picture and steer a video:
//! `h` and `l` move a picture sideways but seek a video, for instance, so the
//! window decides what an action means for what it shows.

use viewer::keys::{Key, Pending};

/// The line rView types into after `:`; it has only the one kind.
pub type TypedLine = viewer::keys::TypedLine<()>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Steps; positive is right and down. A picture moves; a video seeks
    /// sideways and changes its volume up and down.
    Move {
        right: i32,
        down: i32,
    },
    /// `H` and `L`: a long seek in a video, by the minute.
    LongSeek(i32),
    /// Files on, or back when negative.
    Files(i32),
    /// Counted from one, as the status line shows it.
    GoToFile(usize),
    FirstFile,
    LastFile,
    ZoomIn,
    ZoomOut,
    Fit,
    FitWidth,
    /// The picture's own pixels, one to one with the screen's.
    ActualSize,
    Rotate,
    /// Space: plays or pauses a video; on a picture it goes this many files on.
    Pause(i32),
    /// `.` and `,`: a frame on or back in a paused video.
    Frames(i32),
    Mute,
    Subtitles,
    Reload,
    Open,
    ToggleFullscreen,
    Quit,
    /// `:`, to type a file number.
    OpenLine,
    /// Escape: forgets any message.
    Clear,
}

/// What has been typed toward the next action.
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
        let (count, times) = (press.count, press.times());
        if press.prefix == Some('g') {
            return (press.key == Key::Char('g')).then(|| count.map_or(Action::FirstFile, Action::GoToFile));
        }
        let action = match press.key {
            Key::Char('G') => count.map_or(Action::LastFile, Action::GoToFile),
            Key::Char('j') | Key::Down => Action::Move { right: 0, down: times },
            Key::Char('k') | Key::Up => Action::Move { right: 0, down: -times },
            Key::Char('h') | Key::Left => Action::Move { right: -times, down: 0 },
            Key::Char('l') | Key::Right => Action::Move { right: times, down: 0 },
            Key::Char('H') => Action::LongSeek(-times),
            Key::Char('L') => Action::LongSeek(times),
            Key::Char('n' | 'J') | Key::PageDown => Action::Files(times),
            Key::Char('p' | 'K') | Key::PageUp => Action::Files(-times),
            Key::Home => Action::FirstFile,
            Key::End => Action::LastFile,
            Key::Char('+' | '=') => Action::ZoomIn,
            Key::Char('-') => Action::ZoomOut,
            Key::Char('a') => Action::Fit,
            Key::Char('s') => Action::FitWidth,
            Key::Char('z') => Action::ActualSize,
            Key::Char('r') => Action::Rotate,
            Key::Space => Action::Pause(times),
            // Back from Space, as in rPDF; on a video too, where Space pauses.
            Key::Char('b') | Key::ShiftSpace => Action::Files(-times),
            Key::Char('.') => Action::Frames(times),
            Key::Char(',') => Action::Frames(-times),
            Key::Char('m') => Action::Mute,
            Key::Char('v') => Action::Subtitles,
            Key::Char('R') => Action::Reload,
            Key::Char('o') => Action::Open,
            Key::Char('f') | Key::F11 => Action::ToggleFullscreen,
            Key::Char('q') => Action::Quit,
            Key::Char(':') => Action::OpenLine,
            Key::Escape => Action::Clear,
            _ => return None,
        };
        Some(action)
    }

    /// What has been typed so far, for the status line, as Vim shows it.
    pub fn pending(&self) -> String {
        self.0.shown()
    }
}

/// What a line typed after `:` asks for: a file number, or `q` to quit.
pub fn command(text: &str) -> Result<Option<Action>, String> {
    match text.trim() {
        "" => Ok(None),
        "q" | "q!" | "quit" => Ok(Some(Action::Quit)),
        number => match number.parse::<usize>() {
            Ok(file) => Ok(Some(Action::GoToFile(file.max(1)))),
            Err(_) => Err(format!("Not a file number: {number}")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(keys: &[Key]) -> Vec<Action> {
        let mut state = Keys::default();
        keys.iter().filter_map(|key| state.press(*key)).collect()
    }

    fn chars(text: &str) -> Vec<Action> {
        typed(&text.chars().map(Key::Char).collect::<Vec<_>>())
    }

    #[test]
    fn hjkl_and_the_arrows_move() {
        assert_eq!(
            chars("hjkl"),
            [
                Action::Move { right: -1, down: 0 },
                Action::Move { right: 0, down: 1 },
                Action::Move { right: 0, down: -1 },
                Action::Move { right: 1, down: 0 },
            ]
        );
        assert_eq!(
            typed(&[Key::Right, Key::Up]),
            [Action::Move { right: 1, down: 0 }, Action::Move { right: 0, down: -1 }]
        );
    }

    #[test]
    fn n_and_p_step_through_the_files_and_a_count_repeats_them() {
        assert_eq!(chars("np3n"), [Action::Files(1), Action::Files(-1), Action::Files(3)]);
        assert_eq!(chars("JK"), [Action::Files(1), Action::Files(-1)]);
        assert_eq!(
            typed(&[Key::PageDown, Key::PageUp, Key::ShiftSpace]),
            [Action::Files(1), Action::Files(-1), Action::Files(-1)]
        );
    }

    #[test]
    fn space_and_b_step_through_the_pictures_and_a_count_repeats_them() {
        assert_eq!(typed(&[Key::Char('3'), Key::Space]), [Action::Pause(3)]);
        assert_eq!(chars("b2b"), [Action::Files(-1), Action::Files(-2)]);
    }

    #[test]
    fn g_and_capital_g_go_to_the_ends_or_to_a_numbered_file() {
        assert_eq!(chars("gg"), [Action::FirstFile]);
        assert_eq!(chars("G"), [Action::LastFile]);
        assert_eq!(chars("12G"), [Action::GoToFile(12)]);
        assert_eq!(chars("7gg"), [Action::GoToFile(7)]);
        assert_eq!(chars("gj"), []);
        assert_eq!(typed(&[Key::Home, Key::End]), [Action::FirstFile, Action::LastFile]);
    }

    #[test]
    fn the_viewing_keys_zoom_fit_turn_reload_open_and_quit() {
        assert_eq!(
            chars("+=-asz"),
            [Action::ZoomIn, Action::ZoomIn, Action::ZoomOut, Action::Fit, Action::FitWidth, Action::ActualSize]
        );
        assert_eq!(
            chars("rRofq:"),
            [Action::Rotate, Action::Reload, Action::Open, Action::ToggleFullscreen, Action::Quit, Action::OpenLine]
        );
        assert_eq!(typed(&[Key::F11, Key::Escape]), [Action::ToggleFullscreen, Action::Clear]);
    }

    #[test]
    fn space_pauses_and_the_video_keys_seek_step_frames_mute_and_show_subtitles() {
        assert_eq!(typed(&[Key::Space]), [Action::Pause(1)]);
        assert_eq!(
            chars("HL.,2.mv"),
            [
                Action::LongSeek(-1),
                Action::LongSeek(1),
                Action::Frames(1),
                Action::Frames(-1),
                Action::Frames(2),
                Action::Mute,
                Action::Subtitles
            ]
        );
    }

    #[test]
    fn pending_shows_the_count_and_a_waiting_g() {
        let mut keys = Keys::default();
        keys.press(Key::Char('4'));
        keys.press(Key::Char('g'));
        assert_eq!(keys.pending(), "4g");
    }

    #[test]
    fn commands_are_file_numbers_or_quit() {
        assert_eq!(command("42"), Ok(Some(Action::GoToFile(42))));
        assert_eq!(command(" 0 "), Ok(Some(Action::GoToFile(1))));
        assert_eq!(command("q"), Ok(Some(Action::Quit)));
        assert_eq!(command(""), Ok(None));
        assert!(command("w").unwrap_err().contains("w"));
    }
}
