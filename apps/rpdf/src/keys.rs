//! Vim keys. A number typed first repeats the key after it or names a page,
//! `g`, `[` and `]` wait for a second key, and `/`, `?` and `:` open a line at
//! the bottom of the window to type into.

/// A key as rPDF sees it: a typed character, a Ctrl+letter, or a named key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Space,
    ShiftSpace,
    Enter,
    Backspace,
    Escape,
    F11,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// `/`: search forwards.
    Search,
    /// `?`: search backwards, so `n` goes up the document.
    SearchBackwards,
    /// `:`: a page number, or `q`.
    Command,
}

impl Line {
    pub fn prefix(self) -> char {
        match self {
            Self::Search => '/',
            Self::SearchBackwards => '?',
            Self::Command => ':',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Steps of a few lines; positive is right and down.
    Scroll {
        right: i32,
        down: i32,
    },
    HalfScreens(i32),
    Screens(i32),
    /// Whole pages, each landing at the top of the window.
    Pages(i32),
    /// Counted from one, as the status line shows it.
    GoToPage(usize),
    FirstPage,
    LastPage,
    ZoomIn,
    ZoomOut,
    FitWidth,
    FitPage,
    Rotate,
    Reload,
    ToggleDark,
    Open,
    ToggleFullscreen,
    Quit,
    OpenLine(Line),
    NextMatch,
    PreviousMatch,
    /// Escape: forgets the matches and any message.
    Clear,
    /// `]]` and `[[` with `top_level`, `][` and `[]` without: that many
    /// headings of the table of contents on, or back when negative.
    Headings {
        count: i32,
        top_level: bool,
    },
    /// `t`: shows or hides the table of contents.
    Contents,
}

/// More digits than this is a typing slip, not a page anyone has.
const LONGEST_COUNT: usize = 999_999;

/// What has been typed toward the next action.
#[derive(Debug, Default)]
pub struct Keys {
    count: Option<usize>,
    after_g: bool,
    /// The `[` or `]` that starts a jump between headings.
    bracket: Option<char>,
}

impl Keys {
    pub fn press(&mut self, key: Key) -> Option<Action> {
        let count = self.count.take();
        if std::mem::take(&mut self.after_g) {
            return (key == Key::Char('g')).then(|| count.map_or(Action::FirstPage, Action::GoToPage));
        }
        let times = count.unwrap_or(1).min(i32::MAX as usize) as i32;
        if let Some(first) = self.bracket.take() {
            // As in Vim, a doubled bracket moves between sections; the mixed
            // pairs here move between headings of any level.
            let Key::Char(second @ ('[' | ']')) = key else { return None };
            let count = if first == ']' { times } else { -times };
            return Some(Action::Headings { count, top_level: first == second });
        }
        let action = match key {
            Key::Char(digit @ '0'..='9') if digit != '0' || count.is_some() => {
                let digit = digit.to_digit(10).unwrap_or(0) as usize;
                self.count = Some((count.unwrap_or(0) * 10 + digit).min(LONGEST_COUNT));
                return None;
            }
            Key::Char('g') => {
                self.count = count;
                self.after_g = true;
                return None;
            }
            Key::Char(bracket @ ('[' | ']')) => {
                self.count = count;
                self.bracket = Some(bracket);
                return None;
            }
            Key::Char('G') => count.map_or(Action::LastPage, Action::GoToPage),
            Key::Char('j') | Key::Down => Action::Scroll { right: 0, down: times },
            Key::Char('k') | Key::Up => Action::Scroll { right: 0, down: -times },
            Key::Char('h') | Key::Left => Action::Scroll { right: -times, down: 0 },
            Key::Char('l') | Key::Right => Action::Scroll { right: times, down: 0 },
            Key::Ctrl('d') => Action::HalfScreens(times),
            Key::Ctrl('u') => Action::HalfScreens(-times),
            Key::Ctrl('f') | Key::PageDown => Action::Screens(times),
            Key::Ctrl('b') | Key::PageUp => Action::Screens(-times),
            // Space and b turn a whole page, as zathura's were set to: reading a page at a time.
            Key::Char('J') | Key::Space => Action::Pages(times),
            Key::Char('K' | 'b') | Key::ShiftSpace => Action::Pages(-times),
            Key::Home => Action::FirstPage,
            Key::End => Action::LastPage,
            Key::Char('+' | '=') => Action::ZoomIn,
            Key::Char('-') => Action::ZoomOut,
            Key::Char('s') => Action::FitWidth,
            Key::Char('a') => Action::FitPage,
            Key::Char('r') => Action::Rotate,
            Key::Char('R') => Action::Reload,
            Key::Char('i') => Action::ToggleDark,
            Key::Char('o') => Action::Open,
            Key::F11 => Action::ToggleFullscreen,
            Key::Char('q') => Action::Quit,
            Key::Char('/') => Action::OpenLine(Line::Search),
            Key::Char('?') => Action::OpenLine(Line::SearchBackwards),
            Key::Char(':') => Action::OpenLine(Line::Command),
            Key::Char('n') => Action::NextMatch,
            Key::Char('t') => Action::Contents,
            Key::Char('N') => Action::PreviousMatch,
            Key::Escape => Action::Clear,
            _ => return None,
        };
        Some(action)
    }

    /// What has been typed so far, for the status line, as Vim shows it.
    pub fn pending(&self) -> String {
        let mut pending = self.count.map(|count| count.to_string()).unwrap_or_default();
        pending.extend(self.after_g.then_some('g'));
        pending.extend(self.bracket);
        pending
    }
}

/// The line typed after `/`, `?` or `:`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedLine {
    pub kind: Line,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineOutcome {
    Typing,
    Cancelled,
    Entered,
}

impl TypedLine {
    pub fn new(kind: Line) -> Self {
        Self { kind, text: String::new() }
    }

    pub fn type_text(&mut self, text: &str) {
        self.text.extend(text.chars().filter(|character| !character.is_control()));
    }

    /// The keys that edit or end the line; what is typed, spaces included,
    /// arrives through `type_text`. As in Vim, Backspace on an empty line closes it.
    pub fn press(&mut self, key: Key) -> LineOutcome {
        match key {
            Key::Enter => LineOutcome::Entered,
            Key::Escape => LineOutcome::Cancelled,
            Key::Backspace if self.text.pop().is_none() => LineOutcome::Cancelled,
            Key::Ctrl('u') => {
                self.text.clear();
                LineOutcome::Typing
            }
            _ => LineOutcome::Typing,
        }
    }
}

/// What a line typed after `:` asks for: a page number, or `q` to quit.
pub fn command(text: &str) -> Result<Option<Action>, String> {
    match text.trim() {
        "" => Ok(None),
        "q" | "q!" | "quit" => Ok(Some(Action::Quit)),
        number => match number.parse::<usize>() {
            Ok(page) => Ok(Some(Action::GoToPage(page.max(1)))),
            Err(_) => Err(format!("Not a page number: {number}")),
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
    fn hjkl_and_the_arrows_scroll() {
        let down = Action::Scroll { right: 0, down: 1 };
        assert_eq!(
            chars("jkhl"),
            [
                down,
                Action::Scroll { right: 0, down: -1 },
                Action::Scroll { right: -1, down: 0 },
                Action::Scroll { right: 1, down: 0 },
            ]
        );
        assert_eq!(typed(&[Key::Down, Key::Left]), [down, Action::Scroll { right: -1, down: 0 }]);
    }

    #[test]
    fn a_count_repeats_the_key_after_it() {
        assert_eq!(chars("5j"), [Action::Scroll { right: 0, down: 5 }]);
        assert_eq!(chars("12J"), [Action::Pages(12)]);
        assert_eq!(typed(&[Key::Char('3'), Key::Ctrl('d')]), [Action::HalfScreens(3)]);
        assert_eq!(chars("2jj"), [Action::Scroll { right: 0, down: 2 }, Action::Scroll { right: 0, down: 1 }]);
    }

    #[test]
    fn g_and_capital_g_go_to_the_ends_or_to_a_numbered_page() {
        assert_eq!(chars("gg"), [Action::FirstPage]);
        assert_eq!(chars("G"), [Action::LastPage]);
        assert_eq!(chars("42G"), [Action::GoToPage(42)]);
        assert_eq!(chars("7gg"), [Action::GoToPage(7)]);
    }

    #[test]
    fn g_followed_by_another_key_does_nothing() {
        assert_eq!(chars("gj"), []);
        assert_eq!(chars("gjj"), [Action::Scroll { right: 0, down: 1 }]);
    }

    #[test]
    fn zero_is_part_of_a_count_but_never_starts_one() {
        assert_eq!(chars("10j"), [Action::Scroll { right: 0, down: 10 }]);
        assert_eq!(chars("0j"), [Action::Scroll { right: 0, down: 1 }]);
    }

    #[test]
    fn a_huge_count_is_capped() {
        assert_eq!(chars("99999999999999999999G"), [Action::GoToPage(LONGEST_COUNT)]);
    }

    #[test]
    fn an_unknown_key_drops_the_count() {
        assert_eq!(chars("5xj"), [Action::Scroll { right: 0, down: 1 }]);
    }

    #[test]
    fn whole_screens_by_ctrl_f_and_b_and_page_keys() {
        let forward = Action::Screens(1);
        let back = Action::Screens(-1);
        assert_eq!(typed(&[Key::Ctrl('f'), Key::PageDown]), [forward, forward]);
        assert_eq!(typed(&[Key::Ctrl('b'), Key::PageUp]), [back, back]);
    }

    #[test]
    fn space_and_b_turn_whole_pages_as_shift_j_and_k_do() {
        assert_eq!(typed(&[Key::Char('J'), Key::Space]), [Action::Pages(1), Action::Pages(1)]);
        assert_eq!(typed(&[Key::Char('K'), Key::Char('b'), Key::ShiftSpace]), [Action::Pages(-1); 3]);
        assert_eq!(
            typed(&[Key::Char('3'), Key::Space, Key::Char('2'), Key::Char('b')]),
            [Action::Pages(3), Action::Pages(-2)]
        );
    }

    #[test]
    fn viewing_keys() {
        assert_eq!(
            chars("+=-sariRoqnN"),
            [
                Action::ZoomIn,
                Action::ZoomIn,
                Action::ZoomOut,
                Action::FitWidth,
                Action::FitPage,
                Action::Rotate,
                Action::ToggleDark,
                Action::Reload,
                Action::Open,
                Action::Quit,
                Action::NextMatch,
                Action::PreviousMatch,
            ]
        );
        assert_eq!(
            typed(&[Key::F11, Key::Escape, Key::Home, Key::End]),
            [Action::ToggleFullscreen, Action::Clear, Action::FirstPage, Action::LastPage,]
        );
    }

    #[test]
    fn slash_question_mark_and_colon_open_a_line() {
        assert_eq!(
            chars("/?:"),
            [Action::OpenLine(Line::Search), Action::OpenLine(Line::SearchBackwards), Action::OpenLine(Line::Command),]
        );
    }

    #[test]
    fn doubled_brackets_move_between_top_level_headings_and_mixed_ones_between_any() {
        assert_eq!(chars("]]"), [Action::Headings { count: 1, top_level: true }]);
        assert_eq!(chars("[["), [Action::Headings { count: -1, top_level: true }]);
        assert_eq!(chars("]["), [Action::Headings { count: 1, top_level: false }]);
        assert_eq!(chars("[]"), [Action::Headings { count: -1, top_level: false }]);
        assert_eq!(chars("3]]"), [Action::Headings { count: 3, top_level: true }]);
        assert_eq!(chars("2[]"), [Action::Headings { count: -2, top_level: false }]);
    }

    #[test]
    fn a_bracket_followed_by_another_key_does_nothing() {
        assert_eq!(chars("]j"), []);
        assert_eq!(chars("[jj"), [Action::Scroll { right: 0, down: 1 }]);
    }

    #[test]
    fn t_shows_the_table_of_contents() {
        assert_eq!(chars("t"), [Action::Contents]);
    }

    #[test]
    fn pending_shows_a_waiting_bracket() {
        let mut keys = Keys::default();
        keys.press(Key::Char('2'));
        keys.press(Key::Char(']'));
        assert_eq!(keys.pending(), "2]");
        keys.press(Key::Char(']'));
        assert_eq!(keys.pending(), "");
    }

    #[test]
    fn pending_shows_the_count_and_a_waiting_g() {
        let mut keys = Keys::default();
        keys.press(Key::Char('1'));
        keys.press(Key::Char('2'));
        assert_eq!(keys.pending(), "12");
        keys.press(Key::Char('g'));
        assert_eq!(keys.pending(), "12g");
        keys.press(Key::Char('g'));
        assert_eq!(keys.pending(), "");
    }

    #[test]
    fn a_typed_line_takes_text_and_ends_on_enter_or_escape() {
        let mut line = TypedLine::new(Line::Search);
        line.type_text("needle\u{7}");
        assert_eq!(line.press(Key::Space), LineOutcome::Typing, "the space itself comes as text");
        line.type_text(" x");
        assert_eq!(line.text, "needle x");
        assert_eq!(line.press(Key::Backspace), LineOutcome::Typing);
        assert_eq!(line.text, "needle ");
        assert_eq!(line.press(Key::Enter), LineOutcome::Entered);
        assert_eq!(line.press(Key::Escape), LineOutcome::Cancelled);
    }

    #[test]
    fn backspace_on_an_empty_line_closes_it_and_ctrl_u_clears_it() {
        let mut line = TypedLine::new(Line::Command);
        line.type_text("12");
        assert_eq!(line.press(Key::Ctrl('u')), LineOutcome::Typing);
        assert_eq!(line.text, "");
        assert_eq!(line.press(Key::Backspace), LineOutcome::Cancelled);
    }

    #[test]
    fn commands_are_page_numbers_or_quit() {
        assert_eq!(command("42"), Ok(Some(Action::GoToPage(42))));
        assert_eq!(command(" 0 "), Ok(Some(Action::GoToPage(1))));
        assert_eq!(command("q"), Ok(Some(Action::Quit)));
        assert_eq!(command(""), Ok(None));
        assert!(command("w").unwrap_err().contains("w"));
    }
}
