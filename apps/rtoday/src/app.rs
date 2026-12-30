//! What the keys do to the screen: the cursor, the search and the help. Pure,
//! but for the day it holds, which the sources fill in.

use chrono::NaiveDateTime;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::day::{Day, Item, Section};
use crate::open::Target;

/// The keys, as the help lists them.
pub const HELP: [(&str, &str); 9] = [
    ("j k", "down, up"),
    ("h l", "the column beside, or the section before and after"),
    ("1 to 5", "to a section"),
    ("g G", "to the top, to the end"),
    ("Ctrl+d Ctrl+u", "half a page down, up"),
    ("/", "search, then n and N for the next and the one before"),
    ("Enter", "open the task, session, project or server"),
    ("r", "ask everything again"),
    ("q Esc", "close"),
];

/// What a key asks for that the screen cannot do itself.
#[derive(Debug, Clone, PartialEq)]
pub enum Wish {
    Quit,
    Refresh,
    Open(Target),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    Told(String),
    Wrong(String),
}

#[derive(Default)]
pub struct App {
    pub day: Day,
    pub sections: Vec<Section>,
    /// The cursor's place among all the items, and what is there: the item
    /// is looked for again when the rows change.
    at: usize,
    key: String,
    /// The section that starts the second column; none while there is one.
    pub second: Option<usize>,
    /// Half the rows that fit, as last drawn.
    pub half_page: usize,
    pub query: String,
    pub typing: bool,
    pub help: bool,
    pub note: Option<Note>,
    /// The first line shown in each column.
    pub scrolled: [usize; 2],
    /// Where the cursor was when the search began.
    before: usize,
}

impl App {
    /// Makes the rows again, with the cursor on the same item, or in the same
    /// place when that is gone.
    pub fn update(&mut self, now: NaiveDateTime, at: u64) {
        self.sections = self.day.sections(now, at);
        // Until a key moves it, the cursor stays on the first row, whatever
        // comes in above.
        let kept = self.items().position(|item| item.key == self.key).filter(|_| !self.key.is_empty());
        self.at = kept.unwrap_or(self.at).min(self.count().saturating_sub(1));
    }

    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.sections.iter().flat_map(|section| &section.items)
    }

    pub fn count(&self) -> usize {
        self.sections.iter().map(|section| section.items.len()).sum()
    }

    /// The place of the item under the cursor.
    pub fn cursor(&self) -> usize {
        self.at
    }

    fn go(&mut self, at: usize) {
        self.at = at.min(self.count().saturating_sub(1));
        let key = self.items().nth(self.at).map(|item| item.key.clone());
        self.key = key.unwrap_or_default();
    }

    /// The place of the section's first item.
    fn start(&self, section: usize) -> usize {
        self.sections[..section].iter().map(|section| section.items.len()).sum()
    }

    /// The section holding the cursor.
    fn section(&self) -> usize {
        (0..self.sections.len())
            .rev()
            .find(|section| self.start(*section) <= self.at && self.has(*section))
            .unwrap_or(0)
    }

    fn has(&self, section: usize) -> bool {
        !self.sections[section].items.is_empty()
    }

    pub fn press(&mut self, key: KeyEvent) -> Option<Wish> {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && key.code == KeyCode::Char('c') {
            return Some(Wish::Quit);
        }
        self.note = None;
        if self.typing {
            self.type_in(key, control);
            return None;
        }
        if std::mem::take(&mut self.help) {
            // Any key closes the help; those that close or open it do only that.
            if matches!(key.code, KeyCode::Char('?' | 'q') | KeyCode::Esc) {
                return None;
            }
        }
        match key.code {
            KeyCode::Char('d') if control => self.go(self.at + self.half_page.max(1)),
            KeyCode::Char('u') if control => self.go(self.at.saturating_sub(self.half_page.max(1))),
            KeyCode::Char('j') | KeyCode::Down => self.go(self.at + 1),
            KeyCode::Char('k') | KeyCode::Up => self.go(self.at.saturating_sub(1)),
            KeyCode::Char('h') | KeyCode::Left | KeyCode::BackTab => self.sideways(false),
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Tab => self.sideways(true),
            KeyCode::Char('g') | KeyCode::Home => self.go(0),
            KeyCode::Char('G') | KeyCode::End => self.go(usize::MAX),
            KeyCode::Char(digit @ '1'..='9') => {
                let section = digit as usize - '1' as usize;
                if section < self.sections.len() && self.has(section) {
                    self.go(self.start(section));
                }
            }
            KeyCode::Char('/') => {
                self.query.clear();
                self.typing = true;
                self.before = self.at;
            }
            KeyCode::Char('n') => self.next_match(self.at + 1, true),
            KeyCode::Char('N') => self.next_match(self.at + self.count().saturating_sub(1), false),
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char('r') => return Some(Wish::Refresh),
            KeyCode::Char('q') => return Some(Wish::Quit),
            KeyCode::Esc if !self.query.is_empty() => self.query.clear(),
            KeyCode::Esc => return Some(Wish::Quit),
            KeyCode::Enter => return self.items().nth(self.at)?.target.clone().map(Wish::Open),
            _ => {}
        }
        None
    }

    /// With two columns to the other one, else to the section before or
    /// after, over those with nothing in them.
    fn sideways(&mut self, right: bool) {
        let here = self.section();
        let to = match self.second {
            Some(second) if right == (here < second) => {
                let column = if right { second..self.sections.len() } else { 0..second };
                column.into_iter().find(|section| self.has(*section))
            }
            Some(_) => None,
            None if right => (here + 1..self.sections.len()).find(|section| self.has(*section)),
            None => (0..here).rev().find(|section| self.has(*section)),
        };
        if let Some(to) = to {
            self.go(self.start(to));
        }
    }

    fn type_in(&mut self, key: KeyEvent, control: bool) {
        match key.code {
            KeyCode::Char('j' | 'n') if control => return self.next_match(self.at + 1, true),
            KeyCode::Char('k' | 'p') if control => {
                return self.next_match(self.at + self.count().saturating_sub(1), false);
            }
            KeyCode::Char('u') if control => self.query.clear(),
            KeyCode::Char('w') if control => {
                let kept = self.query.trim_end().rfind(' ').map_or(0, |space| space + 1);
                self.query.truncate(kept);
            }
            KeyCode::Char(character) if !control => self.query.push(character),
            KeyCode::Backspace if !self.query.is_empty() => _ = self.query.pop(),
            KeyCode::Esc | KeyCode::Backspace => {
                self.typing = false;
                self.query.clear();
            }
            KeyCode::Enter => return self.typing = false,
            _ => return,
        }
        // The match nearest to where the search began, or back there.
        self.go(self.before);
        if !self.query.is_empty() {
            self.next_match(self.before, true);
        }
    }

    /// Moves to the first match from `from` on, round the end.
    fn next_match(&mut self, from: usize, forwards: bool) {
        let count = self.count();
        let found: Vec<bool> = self.items().map(|item| self.matches(item)).collect();
        let places = (0..count).map(|step| if forwards { from + step } else { from + count - step } % count);
        if let Some(place) = places.into_iter().find(|place| found[*place]) {
            self.go(place);
        } else if !self.query.is_empty() {
            self.note = Some(Note::Wrong(format!("Nothing matches \"{}\"", self.query)));
        }
    }

    pub fn matches(&self, item: &Item) -> bool {
        let query = self.query.to_lowercase();
        !query.is_empty()
            && [&item.title, &item.note, &item.detail].iter().any(|text| text.to_lowercase().contains(&query))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::day::tests::{AT, day, noon};

    pub fn app() -> App {
        let mut app = App { day: day(), ..App::default() };
        app.update(noon(), AT);
        app
    }

    pub fn press(app: &mut App, keys: &str) -> Option<Wish> {
        keys.chars().fold(None, |_, key| {
            app.press(match key {
                '\n' => KeyCode::Enter.into(),
                '\x1b' => KeyCode::Esc.into(),
                '\x08' => KeyCode::Backspace.into(),
                '\x04' => KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL),
                '\x15' => KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
                '\x0a'..='\x1f' => KeyEvent::new(KeyCode::Char((key as u8 + 0x60) as char), KeyModifiers::CONTROL),
                key => KeyCode::Char(key).into(),
            })
        })
    }

    fn here(app: &App) -> &str {
        &app.items().nth(app.cursor()).unwrap().title
    }

    #[test]
    fn j_and_k_walk_every_section_and_stop_at_the_ends() {
        let mut app = app();
        let mut seen = vec![here(&app).to_owned()];
        for _ in 0..9 {
            press(&mut app, "j");
            seen.push(here(&app).to_owned());
        }
        assert_eq!(seen, ["Pay the rent", "Send the report", "app-1", "app-2", "app-3", "app", "site", "/", "/", "/"]);
        press(&mut app, "kk");
        assert_eq!(here(&app), "app");
        press(&mut app, "gk");
        assert_eq!(here(&app), "Pay the rent");
        press(&mut app, "G");
        assert_eq!(here(&app), "/");
    }

    #[test]
    fn numbers_and_h_l_go_to_sections_and_pass_the_empty_ones() {
        let mut app = app();
        press(&mut app, "3");
        assert_eq!(here(&app), "app");
        press(&mut app, "4");
        assert_eq!(here(&app), "app", "no servers to go to");
        press(&mut app, "l");
        assert_eq!(here(&app), "/");
        press(&mut app, "lhh");
        assert_eq!(here(&app), "app-1");
        app.second = Some(2);
        press(&mut app, "l");
        assert_eq!(here(&app), "app");
        press(&mut app, "l");
        assert_eq!(here(&app), "app", "the last column");
        press(&mut app, "Gh");
        assert_eq!(here(&app), "Pay the rent");
    }

    #[test]
    fn half_a_page_is_what_fits() {
        let mut app = App { half_page: 3, ..app() };
        press(&mut app, "\x04");
        assert_eq!(here(&app), "app-2");
        press(&mut app, "\x15");
        assert_eq!(here(&app), "Pay the rent");
    }

    #[test]
    fn a_search_goes_to_the_match_as_you_type_and_n_to_the_next() {
        let mut app = app();
        press(&mut app, "/app");
        assert_eq!(here(&app), "app-1");
        press(&mut app, "\nn");
        assert_eq!(here(&app), "app-2");
        press(&mut app, "nnn");
        assert_eq!(here(&app), "app-1", "round the end");
        press(&mut app, "N");
        assert_eq!(here(&app), "app");
        assert_eq!(press(&mut app, "\x1b"), None, "Escape leaves the search first");
        assert_eq!(press(&mut app, "\x1b"), Some(Wish::Quit));
    }

    #[test]
    fn a_search_that_finds_nothing_says_so_and_leaving_it_goes_back() {
        let mut app = app();
        press(&mut app, "j/zzz");
        assert_eq!(
            (here(&app), app.note.clone()),
            ("Send the report", Some(Note::Wrong("Nothing matches \"zzz\"".into())))
        );
        press(&mut app, "\x08\x08\x08rent");
        assert_eq!(here(&app), "Pay the rent");
        press(&mut app, "\x1b");
        assert_eq!((here(&app), app.typing), ("Send the report", false));
    }

    #[test]
    fn enter_opens_what_is_under_the_cursor_and_a_disk_has_nothing_to_open() {
        let mut app = app();
        assert_eq!(press(&mut app, "\n"), Some(Wish::Open(Target::Task("2".into()))));
        let project = Target::Project { session: "app".into(), folder: "/p/app".into() };
        assert_eq!(press(&mut app, "3\n"), Some(Wish::Open(project)));
        assert_eq!(press(&mut app, "G\n"), None);
    }

    #[test]
    fn the_cursor_stays_on_its_item_when_rows_come_and_go() {
        let mut app = app();
        press(&mut app, "3");
        app.day.tasks.as_mut().unwrap().tasks.clear();
        app.update(noon(), AT);
        assert_eq!(here(&app), "app");
        app.day.projects = Some(Vec::new());
        app.update(noon(), AT);
        assert_eq!(app.cursor(), 3);
    }

    #[test]
    fn with_nothing_to_show_no_key_goes_wrong() {
        let mut app = App::default();
        app.update(noon(), AT);
        press(&mut app, "jkhlgG135\x04\x15nN/ab\n\n?r");
        assert_eq!(app.cursor(), 0);
    }

    #[test]
    fn the_help_closes_with_the_key_that_opened_it() {
        let mut app = app();
        press(&mut app, "?");
        assert!(app.help);
        assert_eq!(press(&mut app, "q"), None);
        assert!(!app.help);
    }
}
