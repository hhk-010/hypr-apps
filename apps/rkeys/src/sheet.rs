//! The sheet: every key, by place (Hyprland, the leader, tmux) and by section
//! within a place, and the rows a search leaves on screen. The cursor only
//! ever rests on a bind; the headers are there to read, never to land on.

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Hyprland,
    Leader,
    Tmux,
}

impl Place {
    pub fn name(self) -> &'static str {
        match self {
            Place::Hyprland => "Hyprland",
            Place::Leader => "Leader",
            Place::Tmux => "tmux",
        }
    }
}

/// Keys pressed together: the modifiers held, and the key. A chord can hold
/// a family of keys that do the same to different things (`H J K L`), drawn
/// side by side as one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub mods: Vec<String>,
    pub keys: Vec<String>,
}

impl Chord {
    pub fn new(mods: &[&str], key: &str) -> Self {
        Self { mods: mods.iter().map(|&mod_| mod_.to_owned()).collect(), keys: vec![key.to_owned()] }
    }

    /// A key pressed alone, such as the leader or tmux's prefix.
    pub fn alone(key: &str) -> Self {
        Self::new(&[], key)
    }
}

/// Chords pressed one after the other: `Leader`, `a`, `u`.
pub type Sequence = Vec<Chord>;

/// One thing a key does, with every way of pressing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bind {
    pub desc: String,
    pub keys: Vec<Sequence>,
}

impl Bind {
    pub fn new(desc: &str, keys: Sequence) -> Self {
        Self { desc: desc.to_owned(), keys: vec![keys] }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub binds: Vec<Bind>,
}

/// One place's sections, or why they could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub place: Place,
    pub sections: Vec<Section>,
    pub trouble: Option<String>,
}

impl Part {
    pub fn count(&self) -> usize {
        self.sections.iter().map(|section| section.binds.len()).sum()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sheet {
    pub parts: Vec<Part>,
}

/// One row on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Place { part: usize },
    Section { part: usize, section: usize },
    Bind { part: usize, section: usize, bind: usize },
}

impl Item {
    pub fn is_bind(self) -> bool {
        matches!(self, Item::Bind { .. })
    }
}

impl Sheet {
    pub fn bind(&self, item: Item) -> Option<&Bind> {
        match item {
            Item::Bind { part, section, bind } => self.parts.get(part)?.sections.get(section)?.binds.get(bind),
            _ => None,
        }
    }

    pub fn section(&self, item: Item) -> Option<&Section> {
        match item {
            Item::Section { part, section } | Item::Bind { part, section, .. } => {
                self.parts.get(part)?.sections.get(section)
            }
            Item::Place { .. } => None,
        }
    }

    pub fn part(&self, item: Item) -> Option<&Part> {
        let (Item::Place { part } | Item::Section { part, .. } | Item::Bind { part, .. }) = item;
        self.parts.get(part)
    }

    /// The rows on screen for `query`: every word of it, in any order, must be
    /// somewhere in a bind's keys, its description, its section or its place.
    /// A header stays only above binds that are left; a place that could not
    /// be read says so while nothing is searched for.
    pub fn items(&self, query: &str) -> Vec<Item> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut items = Vec::new();
        for (part_at, part) in self.parts.iter().enumerate() {
            let place = items.len();
            for (section_at, section) in part.sections.iter().enumerate() {
                let header = items.len();
                for (bind_at, bind) in section.binds.iter().enumerate() {
                    let hay = hay(part.place, section, bind);
                    if words.iter().all(|word| hay.contains(word.as_str())) {
                        items.push(Item::Bind { part: part_at, section: section_at, bind: bind_at });
                    }
                }
                if items.len() > header {
                    items.insert(header, Item::Section { part: part_at, section: section_at });
                }
            }
            if items.len() > place || (words.is_empty() && part.trouble.is_some()) {
                items.insert(place, Item::Place { part: part_at });
            }
        }
        items
    }

    /// Where the cursor goes when a search changes: the first bind whose
    /// description's words best start with the words typed. A description's
    /// first word counts most and a word in brackets least, so `sc` lands on
    /// "Screenshot region" rather than on "Cycle layout (scrolling ...)", and
    /// `screen` not on "Fullscreen".
    pub fn best(&self, items: &[Item], query: &str) -> usize {
        let typed: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let score = |bind: &Bind| -> u32 {
            let words = described(&bind.desc);
            let weight = |typed: &String| {
                let starting = words.iter().enumerate().filter(|(_, (_, word))| word.starts_with(typed.as_str()));
                let weights = starting.map(|(at, (bracketed, _))| match (at, bracketed) {
                    (0, _) => 3,
                    (_, false) => 2,
                    (_, true) => 1,
                });
                weights.max().unwrap_or(0)
            };
            typed.iter().map(weight).sum()
        };
        let mut best: Option<(usize, u32)> = None;
        for (at, &item) in items.iter().enumerate() {
            let Some(bind) = self.bind(item) else { continue };
            let score = score(bind);
            if best.is_none_or(|(_, most)| score > most) {
                best = Some((at, score));
            }
        }
        best.map_or(0, |(at, _)| at)
    }
}

/// A description's words in lower case, each with whether it is in brackets:
/// "Cycle layout (scrolling / dwindle)" is "cycle", "layout", then the rest
/// bracketed.
fn described(desc: &str) -> Vec<(bool, String)> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut depth = 0usize;
    for character in desc.chars().chain([' ']) {
        if character.is_alphanumeric() {
            word.extend(character.to_lowercase());
            continue;
        }
        if !word.is_empty() {
            words.push((depth > 0, std::mem::take(&mut word)));
        }
        match character {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    words
}

/// What a search looks through for one bind, in lower case: the place and
/// section, the description, and every key as its cap reads.
fn hay(place: Place, section: &Section, bind: &Bind) -> String {
    let mut hay = format!("{} {} {}", place.name(), section.title, bind.desc);
    for chord in bind.keys.iter().flatten() {
        for key in chord.mods.iter().chain(&chord.keys) {
            hay.push(' ');
            hay.push_str(key);
        }
    }
    hay.to_lowercase()
}

/// The bind `count` binds on from `from`, or back when negative, stopping at
/// the first and the last.
pub fn step(items: &[Item], from: usize, count: isize) -> usize {
    let binds: Vec<usize> = (0..items.len()).filter(|&at| items[at].is_bind()).collect();
    let Some(last) = binds.len().checked_sub(1) else { return from };
    let here = binds.iter().position(|&at| at >= from).unwrap_or(last);
    binds[here.saturating_add_signed(count).min(last)]
}

pub fn first(items: &[Item]) -> usize {
    items.iter().position(|item| item.is_bind()).unwrap_or(0)
}

pub fn last(items: &[Item]) -> usize {
    items.iter().rposition(|item| item.is_bind()).unwrap_or(0)
}

/// The first bind of the next section, or of this one's start and then the
/// one before when `forward` is false, as Vim's `}` and `{` move by
/// paragraphs. With `places`, by whole places instead.
pub fn jump(items: &[Item], from: usize, forward: bool, places: bool) -> usize {
    let starts: Vec<usize> = (0..items.len())
        .filter(|&at| match items[at] {
            Item::Place { .. } => places,
            Item::Section { .. } => !places,
            Item::Bind { .. } => false,
        })
        .filter_map(|header| (header..items.len()).find(|&at| items[at].is_bind()))
        .collect::<Vec<_>>();
    let mut starts = starts;
    starts.dedup();
    let found = if forward {
        starts.iter().find(|&&start| start > from)
    } else {
        starts.iter().rev().find(|&&start| start < from)
    };
    found.copied().unwrap_or(if forward { last(items) } else { first(items) })
}

/// Where to scroll to show the bind at `at`: going up, the headers right
/// above it come into view with it.
pub fn shown_from(items: &[Item], at: usize) -> usize {
    let mut top = at;
    while top > 0 && !items[top - 1].is_bind() {
        top -= 1;
    }
    top
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A small sheet in the shape the real one has.
    pub fn sheet() -> Sheet {
        let screenshot = Bind::new("Screenshot region", vec![Chord::alone("PrtSc")]);
        let terminal = Bind::new("Terminal (Ghostty)", vec![Chord::new(&["Super"], "Enter")]);
        let close = Bind::new("Close window", vec![Chord::new(&["Super"], "Q")]);
        let usage = Bind::new(
            "Claude Code (rAgents popup)",
            vec![Chord::alone("Leader"), Chord::alone("A"), Chord::alone("U")],
        );
        let split = Bind::new("Split side by side", vec![Chord::alone("Prefix"), Chord::alone("|")]);
        Sheet {
            parts: vec![
                Part {
                    place: Place::Hyprland,
                    sections: vec![
                        Section { title: "Apps".into(), binds: vec![terminal] },
                        Section { title: "Windows".into(), binds: vec![close] },
                        Section { title: "Clipboard and tools".into(), binds: vec![screenshot] },
                    ],
                    trouble: None,
                },
                Part {
                    place: Place::Leader,
                    sections: vec![Section { title: "Apps".into(), binds: vec![usage] }],
                    trouble: None,
                },
                Part {
                    place: Place::Tmux,
                    sections: vec![Section { title: "Prefix".into(), binds: vec![split] }],
                    trouble: None,
                },
            ],
        }
    }

    fn descriptions(sheet: &Sheet, items: &[Item]) -> Vec<String> {
        items.iter().filter_map(|&item| sheet.bind(item)).map(|bind| bind.desc.clone()).collect()
    }

    #[test]
    fn nothing_searched_for_lists_every_header_and_bind_in_order() {
        let sheet = sheet();
        let items = sheet.items("");
        assert_eq!(items.len(), 3 + 5 + 5);
        assert_eq!(items[0], Item::Place { part: 0 });
        assert_eq!(items[1], Item::Section { part: 0, section: 0 });
        assert_eq!(items[2], Item::Bind { part: 0, section: 0, bind: 0 });
    }

    #[test]
    fn one_word_finds_the_screenshot_bind_and_keeps_only_its_headers() {
        let sheet = sheet();
        let items = sheet.items("screen");
        assert_eq!(
            items,
            [
                Item::Place { part: 0 },
                Item::Section { part: 0, section: 2 },
                Item::Bind { part: 0, section: 2, bind: 0 }
            ]
        );
    }

    #[test]
    fn a_search_puts_the_cursor_where_a_word_starts_with_it() {
        let mut sheet = sheet();
        sheet.parts[0].sections[1].binds.push(Bind::new("Fullscreen", vec![Chord::new(&["Super"], "F")]));
        let items = sheet.items("screen");
        assert_eq!(sheet.bind(items[sheet.best(&items, "screen")]).unwrap().desc, "Screenshot region");
        let items = sheet.items("");
        assert_eq!(sheet.best(&items, ""), first(&items), "with nothing typed, the first bind");
    }

    #[test]
    fn a_descriptions_first_word_counts_most_and_a_word_in_brackets_least() {
        let mut sheet = sheet();
        let cycle = Bind::new("Cycle layout (scrolling / dwindle / master)", vec![Chord::new(&["Super"], "Z")]);
        let send = Bind::new("Send the screen to a scratchpad", vec![Chord::new(&["Super"], "S")]);
        sheet.parts[0].sections[1].binds.extend([cycle, send]);
        let items = sheet.items("sc");
        assert_eq!(sheet.bind(items[sheet.best(&items, "sc")]).unwrap().desc, "Screenshot region");
        let items = sheet.items("dwindle");
        assert_eq!(
            sheet.bind(items[sheet.best(&items, "dwindle")]).unwrap().desc,
            "Cycle layout (scrolling / dwindle / master)"
        );
        let items = sheet.items("screen");
        assert_eq!(sheet.bind(items[sheet.best(&items, "screen")]).unwrap().desc, "Screenshot region");
        let items = sheet.items("scr send");
        assert_eq!(sheet.bind(items[sheet.best(&items, "scr send")]).unwrap().desc, "Send the screen to a scratchpad");
    }

    #[test]
    fn a_descriptions_words_know_whether_they_are_in_brackets() {
        assert_eq!(
            described("Files (yazi popup), Code"),
            [(false, "files".into()), (true, "yazi".into()), (true, "popup".into()), (false, "code".into())]
        );
        assert_eq!(described(")) Odd ((input"), [(false, "odd".into()), (true, "input".into())]);
    }

    #[test]
    fn every_word_must_match_in_any_order_and_any_case() {
        let sheet = sheet();
        assert_eq!(descriptions(&sheet, &sheet.items("GHOSTTY term")), ["Terminal (Ghostty)"]);
        assert_eq!(descriptions(&sheet, &sheet.items("term zen")), Vec::<String>::new());
    }

    #[test]
    fn keys_sections_and_places_are_searched_too() {
        let sheet = sheet();
        assert_eq!(descriptions(&sheet, &sheet.items("super q")), ["Close window"]);
        assert_eq!(descriptions(&sheet, &sheet.items("leader a u")), ["Claude Code (rAgents popup)"]);
        assert_eq!(descriptions(&sheet, &sheet.items("tmux prefix")), ["Split side by side"]);
        assert_eq!(descriptions(&sheet, &sheet.items("windows")), ["Close window"]);
    }

    #[test]
    fn a_place_that_could_not_be_read_says_so_until_a_search() {
        let mut sheet = sheet();
        sheet.parts[2] = Part { place: Place::Tmux, sections: Vec::new(), trouble: Some("no config".into()) };
        assert_eq!(sheet.items("").last(), Some(&Item::Place { part: 2 }));
        assert!(!sheet.items("close").contains(&Item::Place { part: 2 }));
    }

    #[test]
    fn steps_skip_the_headers_and_stop_at_the_ends() {
        let items = sheet().items("");
        let first = first(&items);
        assert_eq!(first, 2);
        assert_eq!(step(&items, first, 1), 4);
        assert_eq!(step(&items, 4, -1), 2);
        assert_eq!(step(&items, first, -3), first);
        assert_eq!(step(&items, first, 100), last(&items));
        assert_eq!(last(&items), items.len() - 1);
    }

    #[test]
    fn sections_and_places_are_jumped_between() {
        let items = sheet().items("");
        // Hyprland's Apps, Windows, Clipboard, then the leader's Apps.
        assert_eq!(jump(&items, 2, true, false), 4);
        assert_eq!(jump(&items, 4, true, false), 6);
        assert_eq!(jump(&items, 6, true, false), 9);
        assert_eq!(jump(&items, 9, false, false), 6);
        assert_eq!(jump(&items, 2, true, true), 9);
        assert_eq!(jump(&items, 9, true, true), 12);
        assert_eq!(jump(&items, 12, true, true), 12, "the last place has nowhere further to go");
        assert_eq!(jump(&items, 12, false, true), 9);
    }

    #[test]
    fn going_up_to_a_sections_first_bind_shows_its_headers() {
        let items = sheet().items("");
        assert_eq!(shown_from(&items, 2), 0);
        assert_eq!(shown_from(&items, 9), 7);
    }
}
