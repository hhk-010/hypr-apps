//! What each Vim key does in rLibrary. A count repeats a move or gives the
//! number of episodes for `+` and the score for `s`; `t`, `f`, `o` and `m`
//! wait for a letter that names a kind, a status or a sort; `/` and `:` open
//! a line at the bottom of the window.

use viewer::keys::{Key, Pending};

use library::record::{Kind, Status};
use library::shelf::{Sort, Step};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Move(Step),
    /// Half a screen of rows, down or up.
    HalfPage(i64),
    Page(i64),
    /// Counted from one.
    GoTo(usize),
    /// Show one kind, or every kind.
    Kind(Option<Kind>),
    /// Show one status, or every status.
    Filter(Option<Status>),
    Sort(Sort),
    /// Give the selected record this status.
    Mark(Status),
    /// Episodes, chapters or pages on, or back.
    Progress(i64),
    /// A score typed as a count before `s`; without one, `s` opens the score line.
    Score(Option<usize>),
    Search,
    CommandLine,
    /// Opens the note in Obsidian.
    Open,
    /// Starts the game in Steam.
    Play,
    Sync,
    Reload,
    Quit,
    /// Escape: forgets the search and any message.
    Clear,
}

/// The letter after `f` or `m`: c current, p planning, d done, h on hold,
/// x dropped, r repeating.
pub fn status_letter(letter: char) -> Option<Status> {
    Some(match letter {
        'c' => Status::Current,
        'p' => Status::Planning,
        'd' => Status::Completed,
        'h' => Status::Paused,
        'x' => Status::Dropped,
        'r' => Status::Repeating,
        _ => return None,
    })
}

#[derive(Debug)]
pub struct Keys(Pending);

impl Default for Keys {
    fn default() -> Self {
        Self(Pending::new(&['g', 't', 'f', 'o', 'm']))
    }
}

impl Keys {
    pub fn press(&mut self, key: Key) -> Option<Action> {
        let press = self.0.press(key)?;
        let (count, times) = (press.count, i64::from(press.times()));
        if let Some(prefix) = press.prefix {
            let Key::Char(letter) = press.key else { return None };
            return match (prefix, letter) {
                ('g', 'g') => Some(count.map_or(Action::Move(Step::First), Action::GoTo)),
                ('t', 'a') => Some(Action::Kind(Some(Kind::Anime))),
                // `m` is movies, so manga has the capital.
                ('t', 'M') => Some(Action::Kind(Some(Kind::Manga))),
                ('t', 'b') => Some(Action::Kind(Some(Kind::Book))),
                ('t', 'g') => Some(Action::Kind(Some(Kind::Game))),
                ('t', 'm') => Some(Action::Kind(Some(Kind::Movie))),
                ('t', 's') => Some(Action::Kind(Some(Kind::Series))),
                ('t', 't') => Some(Action::Kind(None)),
                ('f', 'f') => Some(Action::Filter(None)),
                ('f', letter) => status_letter(letter).map(|status| Action::Filter(Some(status))),
                ('m', letter) => status_letter(letter).map(Action::Mark),
                ('o', 'd') => Some(Action::Sort(Sort::Date)),
                ('o', 's') => Some(Action::Sort(Sort::Score)),
                ('o', 't') => Some(Action::Sort(Sort::Title)),
                ('o', 'y') => Some(Action::Sort(Sort::Year)),
                _ => None,
            };
        }
        let action = match press.key {
            Key::Char('l') | Key::Right => Action::Move(Step::Cards(times)),
            Key::Char('h') | Key::Left => Action::Move(Step::Cards(-times)),
            Key::Char('j') | Key::Down => Action::Move(Step::Rows(times)),
            Key::Char('k') | Key::Up => Action::Move(Step::Rows(-times)),
            Key::Char('G') => count.map_or(Action::Move(Step::Last), Action::GoTo),
            Key::Home => Action::Move(Step::First),
            Key::End => Action::Move(Step::Last),
            Key::Ctrl('d') => Action::HalfPage(times),
            Key::Ctrl('u') => Action::HalfPage(-times),
            Key::Ctrl('f') | Key::PageDown => Action::Page(times),
            Key::Ctrl('b') | Key::PageUp => Action::Page(-times),
            Key::Char('+') => Action::Progress(times),
            Key::Char('-') => Action::Progress(-times),
            Key::Char('s') => Action::Score(count),
            Key::Char('/') => Action::Search,
            Key::Char(':') => Action::CommandLine,
            Key::Enter => Action::Open,
            Key::Char('p') => Action::Play,
            Key::Char('S') => Action::Sync,
            Key::Char('R') => Action::Reload,
            Key::Char('q') => Action::Quit,
            Key::Escape => Action::Clear,
            _ => return None,
        };
        Some(action)
    }

    pub fn pending(&self) -> String {
        self.0.shown()
    }
}

/// What a line typed after `:` asks for.
pub fn command(text: &str) -> Result<Option<Action>, String> {
    match text.trim() {
        "" => Ok(None),
        "q" | "q!" | "quit" => Ok(Some(Action::Quit)),
        "sync" => Ok(Some(Action::Sync)),
        "reload" | "e" => Ok(Some(Action::Reload)),
        number => match number.parse::<usize>() {
            Ok(card) => Ok(Some(Action::GoTo(card.max(1)))),
            Err(_) => Err(format!("Not a command: {number} (q, sync, reload or a card's number)")),
        },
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
    fn hjkl_move_through_the_grid_with_counts() {
        assert_eq!(
            chars("hl3jk"),
            [
                Action::Move(Step::Cards(-1)),
                Action::Move(Step::Cards(1)),
                Action::Move(Step::Rows(3)),
                Action::Move(Step::Rows(-1))
            ]
        );
        assert_eq!(chars("ggG12G"), [Action::Move(Step::First), Action::Move(Step::Last), Action::GoTo(12)]);
    }

    #[test]
    fn t_f_and_o_choose_what_is_shown_and_how() {
        assert_eq!(chars("tatt"), [Action::Kind(Some(Kind::Anime)), Action::Kind(None)]);
        assert_eq!(
            chars("tMtmts"),
            [Kind::Manga, Kind::Movie, Kind::Series].map(|kind| Action::Kind(Some(kind))),
            "manga has the capital, since m is movies"
        );
        assert_eq!(
            chars("fcfdff"),
            [Action::Filter(Some(Status::Current)), Action::Filter(Some(Status::Completed)), Action::Filter(None)]
        );
        assert_eq!(
            chars("osodotoy"),
            [Action::Sort(Sort::Score), Action::Sort(Sort::Date), Action::Sort(Sort::Title), Action::Sort(Sort::Year)]
        );
        assert_eq!(chars("tzfz"), [], "an unknown letter after a prefix does nothing");
    }

    #[test]
    fn m_marks_a_status_and_counts_go_to_progress_and_score() {
        assert_eq!(chars("mdmh"), [Action::Mark(Status::Completed), Action::Mark(Status::Paused)]);
        assert_eq!(chars("+3+-"), [Action::Progress(1), Action::Progress(3), Action::Progress(-1)]);
        assert_eq!(chars("8ss"), [Action::Score(Some(8)), Action::Score(None)]);
    }

    #[test]
    fn the_other_keys() {
        assert_eq!(
            chars("/:pSRq"),
            [Action::Search, Action::CommandLine, Action::Play, Action::Sync, Action::Reload, Action::Quit]
        );
        let mut keys = Keys::default();
        let named: Vec<Action> = [Key::Enter, Key::Escape, Key::Ctrl('d'), Key::PageUp]
            .into_iter()
            .filter_map(|key| keys.press(key))
            .collect();
        assert_eq!(named, [Action::Open, Action::Clear, Action::HalfPage(1), Action::Page(-1)]);
    }

    #[test]
    fn commands_are_quit_sync_reload_or_a_card() {
        assert_eq!(command("q"), Ok(Some(Action::Quit)));
        assert_eq!(command(" sync "), Ok(Some(Action::Sync)));
        assert_eq!(command("40"), Ok(Some(Action::GoTo(40))));
        assert_eq!(command(""), Ok(None));
        assert!(command("w").is_err());
    }
}
