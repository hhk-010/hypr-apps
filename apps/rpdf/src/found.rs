//! The results of a search and which one is current. `n` moves the way the
//! search went and `N` the other way; both wrap round the ends of the document.

use crate::document::Match;

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub text: String,
    matches: Vec<Match>,
    current: usize,
    backwards: bool,
}

impl Found {
    /// Starts at the first match on or after `page`, or for a backwards
    /// search the last one on or before it. `None` when nothing was found.
    pub fn new(text: String, matches: Vec<Match>, page: usize, backwards: bool) -> Option<Self> {
        let last = matches.len().checked_sub(1)?;
        let current = if backwards {
            matches.iter().rposition(|found| found.page <= page).unwrap_or(last)
        } else {
            matches.iter().position(|found| found.page >= page).unwrap_or(0)
        };
        Some(Self { text, matches, current, backwards })
    }

    pub fn current(&self) -> &Match {
        &self.matches[self.current]
    }

    /// `n`.
    pub fn next(&mut self) -> &Match {
        self.step(!self.backwards)
    }

    /// `N`.
    pub fn previous(&mut self) -> &Match {
        self.step(self.backwards)
    }

    fn step(&mut self, down: bool) -> &Match {
        let count = self.matches.len();
        self.current = if down { (self.current + 1) % count } else { (self.current + count - 1) % count };
        self.current()
    }

    /// Which match is current, counted from one, and how many there are.
    pub fn position(&self) -> (usize, usize) {
        (self.current + 1, self.matches.len())
    }

    /// The matches on `page`, each with whether it is the current one.
    pub fn on_page(&self, page: usize) -> impl Iterator<Item = (&Match, bool)> {
        let first = self.matches.partition_point(|found| found.page < page);
        let end = self.matches.partition_point(|found| found.page <= page);
        (first..end).map(move |index| (&self.matches[index], index == self.current))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_pages(pages: &[usize]) -> Vec<Match> {
        pages.iter().map(|page| Match { page: *page, areas: Vec::new() }).collect()
    }

    fn found(pages: &[usize], from: usize, backwards: bool) -> Found {
        Found::new("x".to_owned(), on_pages(pages), from, backwards).unwrap()
    }

    #[test]
    fn nothing_found_is_none() {
        assert_eq!(Found::new("x".to_owned(), Vec::new(), 0, false), None);
    }

    #[test]
    fn a_search_starts_at_the_first_match_from_the_current_page() {
        assert_eq!(found(&[1, 4, 9], 3, false).current().page, 4);
        assert_eq!(found(&[1, 4, 9], 4, false).current().page, 4);
        assert_eq!(found(&[1, 4, 9], 10, false).current().page, 1, "past the last it wraps to the first");
    }

    #[test]
    fn a_backwards_search_starts_at_the_last_match_up_to_the_current_page() {
        assert_eq!(found(&[1, 4, 9], 5, true).current().page, 4);
        assert_eq!(found(&[1, 4, 9], 0, true).current().page, 9, "before the first it wraps to the last");
    }

    #[test]
    fn n_follows_the_search_and_wraps() {
        let mut forwards = found(&[1, 4, 9], 4, false);
        assert_eq!(forwards.next().page, 9);
        assert_eq!(forwards.next().page, 1);
        assert_eq!(forwards.previous().page, 9);
        let mut backwards = found(&[1, 4, 9], 4, true);
        assert_eq!(backwards.next().page, 1);
        assert_eq!(backwards.next().page, 9);
        assert_eq!(backwards.previous().page, 1);
    }

    #[test]
    fn position_counts_from_one() {
        let mut results = found(&[2, 2, 3], 0, false);
        assert_eq!(results.position(), (1, 3));
        results.previous();
        assert_eq!(results.position(), (3, 3));
    }

    #[test]
    fn on_page_lists_a_pages_matches_and_marks_the_current_one() {
        let results = found(&[1, 3, 3, 5], 3, false);
        let marks: Vec<bool> = results.on_page(3).map(|(_, current)| current).collect();
        assert_eq!(marks, [true, false]);
        assert_eq!(results.on_page(2).count(), 0);
    }
}
