//! The apps-and-files view: a query and the ranked results under it.

use eframe::egui::{ScrollArea, Ui};

use super::icon_cache::{self, IconCache};
use super::list::Selection;
use super::symbols::Symbol;
use super::theme::Theme;
use super::widgets::{self, Picture, Row};
use crate::item::{Item, ItemKind};
use crate::search::{Catalog, Searcher};
use crate::usage::Usage;

const LIST_TOP_GAP: f32 = 4.0;

#[derive(Default)]
pub struct LauncherView {
    pub query: String,
    results: Vec<Item>,
    selection: Selection,
    searcher: Searcher,
    /// The results no longer match the query or the catalog.
    stale: bool,
}

impl LauncherView {
    /// Back to an empty query, as each time the window opens.
    pub fn reset(&mut self) {
        self.query.clear();
        self.query_changed();
    }

    pub fn query_changed(&mut self) {
        self.selection.reset();
        self.stale = true;
    }

    /// The apps or files were indexed again; keep the selection if possible.
    pub fn catalog_changed(&mut self) {
        self.stale = true;
    }

    /// Searches again if anything changed since the last search.
    pub fn refresh(&mut self, catalog: &Catalog, usage: &Usage, limit: usize) {
        if !self.stale {
            return;
        }
        self.results = self.searcher.search(catalog, usage, &self.query, limit);
        self.selection.clamp(self.results.len());
        self.stale = false;
    }

    pub fn move_selection(&mut self, rows: isize) {
        self.selection.step(rows, self.results.len());
    }

    pub fn selected(&self) -> Option<&Item> {
        self.results.get(self.selection.index)
    }

    /// Draws the results. True when a row was clicked; that row is then the
    /// selected one.
    pub fn show(&mut self, ui: &mut Ui, theme: &Theme, icons: &mut IconCache) -> bool {
        if self.results.is_empty() {
            widgets::empty_note(ui, theme, self.empty_note());
            return false;
        }
        let mut clicked = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(LIST_TOP_GAP);
            for (index, item) in self.results.iter().enumerate() {
                let is_selected = index == self.selection.index;
                let response = show_item(ui, theme, icons, item, is_selected);
                if is_selected && self.selection.scroll_pending {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    clicked = Some(index);
                }
            }
        });
        self.selection.scroll_pending = false;
        self.selection.index = clicked.unwrap_or(self.selection.index);
        clicked.is_some()
    }

    fn empty_note(&self) -> &'static str {
        if self.query.trim().is_empty() { "Looking for your apps…" } else { "No results" }
    }
}

fn show_item(ui: &mut Ui, theme: &Theme, icons: &mut IconCache, item: &Item, selected: bool) -> eframe::egui::Response {
    let icon = icon_cache::source_for_item(item).and_then(|source| icons.get(source));
    let row = Row {
        picture: icon.map_or(Picture::Symbol(symbol(item.kind)), Picture::Icon),
        title: &item.title,
        subtitle: &item.subtitle,
        tag: item.kind_label(),
        selected,
    };
    widgets::row(ui, theme, &row)
}

/// Stands in for an icon that is missing or still loading.
fn symbol(kind: ItemKind) -> Symbol {
    match kind {
        ItemKind::App => Symbol::App,
        ItemKind::Folder => Symbol::Folder,
        ItemKind::File => Symbol::File,
        ItemKind::Command(_) => Symbol::Command,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn catalog() -> Catalog {
        Catalog {
            apps: vec![Item::app("Alpha", "a"), Item::app("Beta", "b"), Item::app("Gamma", "g")],
            files: vec![Item::path(Path::new(r"D:\Docs\alphabet.txt"), false)],
            commands: Vec::new(),
        }
    }

    fn view_with(query: &str) -> LauncherView {
        let mut view = LauncherView { query: query.to_owned(), ..LauncherView::default() };
        view.query_changed();
        view.refresh(&catalog(), &Usage::default(), 10);
        view
    }

    #[test]
    fn first_result_is_selected_after_a_search() {
        let view = view_with("alp");
        assert_eq!(view.selected().unwrap().title, "Alpha");
    }

    #[test]
    fn selection_moves_through_the_results_and_wraps() {
        let mut view = view_with("");
        view.move_selection(1);
        assert_eq!(view.selected().unwrap().title, "Beta");
        view.move_selection(-1);
        view.move_selection(-1);
        assert_eq!(view.selected().unwrap().title, "Gamma");
    }

    #[test]
    fn typing_starts_the_selection_from_the_top_again() {
        let mut view = view_with("");
        view.move_selection(2);
        view.query = "a".to_owned();
        view.query_changed();
        view.refresh(&catalog(), &Usage::default(), 10);
        assert_eq!(view.selected().unwrap().title, "Alpha");
    }

    #[test]
    fn a_shrinking_catalog_keeps_the_selection_on_a_row() {
        let mut view = view_with("");
        view.move_selection(2);
        let smaller = Catalog { apps: vec![Item::app("Alpha", "a")], files: Vec::new(), commands: Vec::new() };
        view.catalog_changed();
        view.refresh(&smaller, &Usage::default(), 10);
        assert_eq!(view.selected().unwrap().title, "Alpha");
    }

    #[test]
    fn nothing_is_selected_without_results_and_reset_clears_the_query() {
        let mut view = view_with("zzzz");
        assert_eq!(view.selected(), None);
        view.move_selection(1);
        assert_eq!(view.selected(), None);
        view.reset();
        view.refresh(&catalog(), &Usage::default(), 10);
        assert!(view.query.is_empty());
        assert_eq!(view.selected().unwrap().title, "Alpha");
    }

    #[test]
    fn results_are_not_searched_again_until_something_changes() {
        let mut view = view_with("alp");
        view.query = "beta".to_owned();
        view.refresh(&catalog(), &Usage::default(), 10);
        assert_eq!(view.selected().unwrap().title, "Alpha", "no change was announced");
    }
}
