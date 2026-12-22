//! Which key hints the row under the status line shows: the keys that matter
//! for what is on screen now, most useful first. The row itself, and how it
//! drops hints that do not fit, is `viewer::bars`.

use viewer::bars::Hint;

/// What is on screen, which decides the hints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// Nothing is open yet.
    Empty,
    Picture,
    Video,
    /// Typing after `:`.
    Typing,
}

/// The hints for `context`, most useful first.
pub fn hints(context: Context) -> Vec<Hint> {
    match context {
        Context::Empty => vec![("o", "open a file"), ("q", "quit")],
        Context::Picture => vec![
            ("n p", "next, previous"),
            ("+ -", "zoom"),
            ("a s z", "fit, width, 1:1"),
            ("h j k l", "move"),
            ("r", "turn"),
            ("gg G", "first, last"),
            (":12", "file 12"),
            ("f", "full screen"),
            ("R", "reload"),
            ("o", "open"),
            ("q", "quit"),
        ],
        Context::Video => vec![
            ("Space", "pause"),
            ("h l", "5 s"),
            ("H L", "1 min"),
            ("j k", "volume"),
            ("n p", "next, previous"),
            ("m", "mute"),
            ("v", "subtitles"),
            (", .", "frame"),
            ("r", "turn"),
            ("gg G", "first, last"),
            (":12", "file 12"),
            ("f", "full screen"),
            ("R", "reload"),
            ("o", "open"),
            ("q", "quit"),
        ],
        Context::Typing => vec![("Enter", "go to the file"), ("q", "quit"), ("Esc", "cancel")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(context: Context) -> Vec<&'static str> {
        hints(context).into_iter().map(|(key, _)| key).collect()
    }

    #[test]
    fn pictures_start_with_stepping_and_videos_with_pausing() {
        assert_eq!(keys(Context::Picture)[0], "n p");
        assert_eq!(keys(Context::Video)[0], "Space");
        assert_eq!(keys(Context::Picture).last(), Some(&"q"));
        assert_eq!(keys(Context::Video).last(), Some(&"q"));
    }

    #[test]
    fn pictures_and_videos_both_hint_reload() {
        assert!(keys(Context::Picture).contains(&"R"));
        assert!(keys(Context::Video).contains(&"R"));
        assert!(keys(Context::Video).contains(&"gg G"));
    }

    #[test]
    fn nothing_open_and_typing_have_their_own_hints() {
        assert_eq!(keys(Context::Empty), ["o", "q"]);
        assert_eq!(keys(Context::Typing)[0], "Enter");
    }
}
