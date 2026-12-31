//! Which records the grid shows and in what order: a kind and a status to
//! filter on, a sort, and a search over titles and aliases. Also how the
//! selection moves around a grid of a given width. Pure, for testing.

use std::cmp::Ordering;

use crate::record::{Kind, Record, Status};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// The last date known, finished or else started, newest first; as the
    /// vault's Anime view sorts.
    Date,
    Score,
    Title,
    Year,
}

impl Sort {
    pub fn name(self) -> &'static str {
        match self {
            Sort::Date => "date",
            Sort::Score => "score",
            Sort::Title => "title",
            Sort::Year => "year",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelf {
    pub kind: Option<Kind>,
    pub status: Option<Status>,
    pub sort: Sort,
    /// The sort the other way round: oldest, lowest or Z first.
    pub reversed: bool,
    pub query: String,
}

impl Default for Shelf {
    fn default() -> Self {
        Self { kind: None, status: None, sort: Sort::Date, reversed: false, query: String::new() }
    }
}

impl Shelf {
    /// The same sort again turns it round; another starts the right way up.
    pub fn sort_by(&mut self, sort: Sort) {
        self.reversed = self.sort == sort && !self.reversed;
        self.sort = sort;
    }

    /// The sort in words, for the status line.
    pub fn sort_words(&self) -> String {
        let way = match (self.sort, self.reversed) {
            (Sort::Title, false) => "A to Z",
            (Sort::Title, true) => "Z to A",
            (Sort::Score, false) => "best first",
            (Sort::Score, true) => "lowest first",
            (_, false) => "newest first",
            (_, true) => "oldest first",
        };
        format!("{}, {way}", self.sort.name())
    }

    /// The records shown, as indices into `records`, in order.
    pub fn shown(&self, records: &[Record]) -> Vec<usize> {
        let words: Vec<String> = self.query.split_whitespace().map(str::to_lowercase).collect();
        let mut shown: Vec<usize> = (0..records.len())
            .filter(|&index| {
                let record = &records[index];
                self.kind.is_none_or(|kind| record.kind == kind)
                    && self.status.is_none_or(|status| record.status == Some(status))
                    && matches(record, &words)
            })
            .collect();
        shown.sort_by(|&a, &b| self.order(&records[a], &records[b]));
        shown
    }

    fn order(&self, a: &Record, b: &Record) -> Ordering {
        let by_title = || a.title.to_lowercase().cmp(&b.title.to_lowercase());
        let first = match self.sort {
            Sort::Title => by_title(),
            Sort::Score => later_first(a.score, b.score, |x, y| x.total_cmp(y)),
            Sort::Date => later_first(last_date(a), last_date(b), Ord::cmp),
            Sort::Year => later_first(a.year, b.year, Ord::cmp),
        };
        // Records without the value stay at the end either way round.
        let missing = |record: &Record| match self.sort {
            Sort::Title => false,
            Sort::Score => record.score.is_none(),
            Sort::Date => last_date(record).is_none(),
            Sort::Year => record.year.is_none(),
        };
        let first = match (missing(a), missing(b)) {
            (false, false) if self.reversed => first.reverse(),
            _ => first,
        };
        first.then_with(|| match self.sort {
            Sort::Title => Ordering::Equal,
            _ => by_title(),
        })
    }
}

fn last_date(record: &Record) -> Option<chrono::NaiveDate> {
    record.finished.max(record.started)
}

/// Biggest first, and nothing after everything.
fn later_first<T>(a: Option<T>, b: Option<T>, compare: impl Fn(&T, &T) -> Ordering) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => compare(&b, &a),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Every typed word is in the title or one of the aliases.
fn matches(record: &Record, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let names: Vec<String> = record.names().map(str::to_lowercase).collect();
    words.iter().all(|word| names.iter().any(|name| name.contains(word.as_str())))
}

/// A move of the selection in a grid `columns` wide holding `count` cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Cards on or back, through the rows.
    Cards(i64),
    /// Rows down, or up when negative, in the same column.
    Rows(i64),
    First,
    Last,
}

pub fn step(selected: usize, step: Step, columns: usize, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    let columns = columns.max(1) as i64;
    let last = count as i64 - 1;
    let at = selected.min(count - 1) as i64;
    let to = match step {
        Step::Cards(cards) => at + cards,
        Step::Rows(rows) => {
            let to = at + rows * columns;
            // Down past the last full row lands on the last card, as a file manager does.
            if to > last && rows > 0 && at / columns < last / columns {
                last
            } else if to > last {
                at
            } else {
                to
            }
        }
        Step::First => 0,
        Step::Last => last,
    };
    to.clamp(0, last) as usize
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use chrono::NaiveDate;

    use super::*;

    fn record(title: &str, kind: Kind, status: Status, score: Option<f64>, finished: Option<&str>) -> Record {
        let mut record = Record::parse(Path::new("/v/x.md"), &format!("---\ntype: {}\n---\n", kind.name())).unwrap();
        record.title = title.to_owned();
        record.status = Some(status);
        record.score = score;
        record.finished = finished.map(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap());
        record
    }

    fn records() -> Vec<Record> {
        let mut lion = record("3-gatsu no Lion", Kind::Anime, Status::Completed, Some(10.0), Some("2017-08-04"));
        lion.aliases = vec!["March comes in like a lion".to_owned()];
        vec![
            lion,
            record("Dune", Kind::Book, Status::Current, None, None),
            record("Mushishi", Kind::Anime, Status::Completed, Some(9.0), Some("2020-01-01")),
            record("Celeste", Kind::Game, Status::Completed, Some(9.0), Some("2019-05-01")),
        ]
    }

    fn titles(shelf: &Shelf) -> Vec<String> {
        let records = records();
        shelf.shown(&records).into_iter().map(|index| records[index].title.clone()).collect()
    }

    #[test]
    fn the_newest_finished_come_first_and_undated_ones_last() {
        assert_eq!(titles(&Shelf::default()), ["Mushishi", "Celeste", "3-gatsu no Lion", "Dune"]);
    }

    #[test]
    fn a_sort_chosen_again_turns_round_but_keeps_the_missing_last() {
        let mut shelf = Shelf::default();
        shelf.sort_by(Sort::Score);
        assert_eq!(titles(&shelf), ["3-gatsu no Lion", "Celeste", "Mushishi", "Dune"], "ties go by title");
        shelf.sort_by(Sort::Score);
        assert!(shelf.reversed);
        assert_eq!(titles(&shelf), ["Celeste", "Mushishi", "3-gatsu no Lion", "Dune"]);
        assert_eq!(shelf.sort_words(), "score, lowest first");
        shelf.sort_by(Sort::Title);
        assert!(!shelf.reversed);
        assert_eq!(shelf.sort_words(), "title, A to Z");
        assert_eq!(titles(&shelf), ["3-gatsu no Lion", "Celeste", "Dune", "Mushishi"]);
    }

    #[test]
    fn kind_and_status_filter_the_grid() {
        let shelf = Shelf { kind: Some(Kind::Anime), ..Shelf::default() };
        assert_eq!(titles(&shelf), ["Mushishi", "3-gatsu no Lion"]);
        let shelf = Shelf { status: Some(Status::Current), ..Shelf::default() };
        assert_eq!(titles(&shelf), ["Dune"]);
    }

    #[test]
    fn a_search_finds_every_word_in_the_title_or_an_alias() {
        let shelf = Shelf { query: "LION march".to_owned(), ..Shelf::default() };
        assert_eq!(titles(&shelf), ["3-gatsu no Lion"]);
        let shelf = Shelf { query: "lion dune".to_owned(), ..Shelf::default() };
        assert!(titles(&shelf).is_empty());
    }

    #[test]
    fn the_selection_moves_through_cards_and_rows() {
        // Ten cards, four a row: 0-3, 4-7, 8-9.
        assert_eq!(step(1, Step::Cards(1), 4, 10), 2);
        assert_eq!(step(0, Step::Cards(-1), 4, 10), 0);
        assert_eq!(step(1, Step::Rows(1), 4, 10), 5);
        assert_eq!(step(6, Step::Rows(1), 4, 10), 9, "the last row is short, so the last card");
        assert_eq!(step(9, Step::Rows(1), 4, 10), 9);
        assert_eq!(step(9, Step::Rows(-1), 4, 10), 5);
        assert_eq!(step(5, Step::Rows(-9), 4, 10), 0);
        assert_eq!((step(5, Step::First, 4, 10), step(5, Step::Last, 4, 10)), (0, 9));
        assert_eq!(step(3, Step::Cards(1), 4, 0), 0);
    }
}
