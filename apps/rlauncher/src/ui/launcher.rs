//! The apps-and-files view: a query and the ranked results under it.

use std::borrow::Cow;

use eframe::egui::{Response, ScrollArea, Ui};

use super::icon_cache::{self, IconCache};
use super::list::Selection;
use super::symbols::Symbol;
use super::theme::{ANSWER_ROW_HEIGHT, ROW_HEIGHT, Theme};
use super::widgets::{self, Picture, Row};
use crate::item::{Command, Item, ItemKind};
use crate::keywords::{self, Action, Keyword, List, Scope};
use crate::search::{Catalog, Searcher};
use crate::usage::Usage;
use crate::web::{self, SearchUrl};
use crate::{calculator, paths};

/// Typed alone, lists every keyword, so they can be found without
/// remembering one.
const LIST_KEYWORDS: &str = "?";
/// Space above the first row and below the last.
const LIST_GAP: f32 = 6.0;

/// What a search needs besides the query.
pub struct SearchScope<'a> {
    pub catalog: &'a Catalog,
    pub usage: &'a Usage,
    /// Most apps, files and commands listed.
    pub limit: usize,
    pub web_search: &'a SearchUrl,
    /// Whether an empty query lists the most used apps or nothing at all.
    pub suggestions: bool,
}

#[derive(Default)]
pub struct LauncherView {
    pub query: String,
    results: Vec<Item>,
    selection: Selection,
    searcher: Searcher,
    /// The keyword in use: only what it searches is listed.
    keyword: Option<Keyword>,
    /// What a list keyword's command printed, as rows; empty until it has.
    listed: Vec<Item>,
    /// Counts the lists asked for, so a late answer to an older one is
    /// dropped.
    listing: u64,
    /// The battery's rows, read as the power keyword starts.
    power_state: Vec<Item>,
    /// The results no longer match the query or the catalog.
    stale: bool,
}

impl LauncherView {
    /// Back to an empty query and no keyword, as each time the window opens.
    pub fn reset(&mut self) {
        self.query.clear();
        self.keyword = None;
        self.query_changed();
    }

    pub fn keyword(&self) -> Option<&Keyword> {
        self.keyword.as_ref()
    }

    /// Nothing typed and no keyword in use.
    pub fn is_blank(&self) -> bool {
        self.query.is_empty() && self.keyword.is_none()
    }

    /// Starts the keyword the query begins with, once a space follows it,
    /// and keeps the rest of the query. True when one was started.
    pub fn start_typed_keyword(&mut self, keywords: &[Keyword]) -> bool {
        if self.keyword.is_some() {
            return false;
        }
        let Some((keyword, rest)) = keywords::typed(&self.query, keywords) else { return false };
        (self.keyword, self.query) = (Some(keyword.clone()), rest.to_owned());
        self.query_changed();
        true
    }

    /// Starts `keyword` with an empty query, as Enter on its row does.
    pub fn start_keyword(&mut self, keyword: &Keyword) {
        self.keyword = Some(keyword.clone());
        self.query.clear();
        self.query_changed();
    }

    /// The list to run for the keyword just started, if it is a list
    /// keyword, and the number its answer must bring back.
    pub fn begin_listing(&mut self) -> Option<(u64, List)> {
        let Some(Action::List(list)) = self.keyword.as_ref().map(|keyword| &keyword.action) else { return None };
        self.listing += 1;
        self.listed.clear();
        Some((self.listing, list.clone()))
    }

    /// Whether the keyword in use wants the battery's state.
    pub fn wants_power_state(&self) -> bool {
        self.keyword.as_ref().is_some_and(|keyword| keyword.action == Action::Scope(Scope::Power))
    }

    /// Rows to list above the power commands.
    pub fn set_power_state(&mut self, rows: Vec<Item>) {
        self.power_state = rows;
        self.catalog_changed();
    }

    /// Takes in the lines listing number `listing` printed, while it is still
    /// the one wanted; a failure is handed back to be shown then.
    pub fn listed(&mut self, listing: u64, lines: Result<Vec<String>, String>) -> Option<String> {
        let Some(Action::List(list)) = self.keyword.as_ref().map(|keyword| &keyword.action) else { return None };
        if listing != self.listing {
            return None;
        }
        match lines {
            Ok(lines) => {
                self.listed = list.items(&lines);
                self.catalog_changed();
                None
            }
            Err(problem) => Some(problem),
        }
    }

    /// Back to searching everything. True when a keyword was in use.
    pub fn leave_keyword(&mut self) -> bool {
        let left = self.keyword.take().is_some();
        if left {
            self.query_changed();
        }
        left
    }

    pub fn query_changed(&mut self) {
        self.selection.reset();
        self.stale = true;
    }

    /// The apps or files were indexed again; keep the selection if possible.
    pub fn catalog_changed(&mut self) {
        self.stale = true;
    }

    pub fn has_query(&self) -> bool {
        !self.query.trim().is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.results.is_empty()
    }

    /// Searches again if anything changed since the last search.
    pub fn refresh(&mut self, scope: &SearchScope) {
        if !self.stale {
            return;
        }
        self.results = self.results_for(scope);
        self.selection.clamp(self.results.len());
        // A status row is only read, so Enter starts on the first row below it.
        if self.selection.index == 0 {
            self.selection.index = self.results.iter().take_while(|item| item.kind == ItemKind::Status).count();
            self.selection.clamp(self.results.len());
        }
        self.stale = false;
    }

    /// A calculation's result first, then what was found, and last the row
    /// that takes the query to the browser.
    fn results_for(&mut self, scope: &SearchScope) -> Vec<Item> {
        if let Some(keyword) = &self.keyword {
            return match &keyword.action {
                Action::Web(url) => web::site_search(&self.query, &keyword.title, url).into_iter().collect(),
                Action::Scope(Scope::Power) => {
                    let commands = self.searcher.search_in(
                        Some(Scope::Power),
                        scope.catalog,
                        scope.usage,
                        &self.query,
                        scope.limit,
                    );
                    self.power_state.iter().cloned().chain(commands).collect()
                }
                Action::Scope(part) => {
                    self.searcher.search_in(Some(*part), scope.catalog, scope.usage, &self.query, scope.limit)
                }
                Action::List(_) => self.searcher.search_items(&self.listed, scope.usage, &self.query, scope.limit),
                Action::Hand(hand) => hand.item(&keyword.title, &self.query).into_iter().collect(),
            };
        }
        if self.query.trim() == LIST_KEYWORDS {
            return scope.catalog.keywords.clone();
        }
        if !self.has_query() && !scope.suggestions {
            return Vec::new();
        }
        let found = self.searcher.search(scope.catalog, scope.usage, &self.query, scope.limit);
        let answer = calculator::item_for(&self.query);
        let browser = web::item_for(&self.query, scope.web_search);
        answer.into_iter().chain(found).chain(browser).collect()
    }

    pub fn move_selection(&mut self, rows: isize) {
        self.selection.step(rows, self.results.len());
    }

    pub fn selected(&self) -> Option<&Item> {
        self.results.get(self.selection.index)
    }

    /// How tall the list is when nothing has to scroll.
    pub fn content_height(&self) -> f32 {
        let rows: f32 = self.results.iter().map(|item| row_height(item.kind)).sum();
        rows + 2.0 * LIST_GAP
    }

    /// Draws the results. True when a row was clicked; that row is then the
    /// selected one.
    pub fn show(&mut self, ui: &mut Ui, theme: &Theme, icons: &mut IconCache) -> bool {
        if self.results.is_empty() {
            let note = if self.keyword.is_some() { "Type what to search for" } else { "Looking for your apps…" };
            widgets::empty_note(ui, theme, note);
            return false;
        }
        let mut clicked = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(LIST_GAP);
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
            ui.add_space(LIST_GAP);
        });
        self.selection.scroll_pending = false;
        self.selection.index = clicked.unwrap_or(self.selection.index);
        clicked.is_some()
    }
}

fn row_height(kind: ItemKind) -> f32 {
    if kind == ItemKind::Calculation { ANSWER_ROW_HEIGHT } else { ROW_HEIGHT }
}

fn show_item(ui: &mut Ui, theme: &Theme, icons: &mut IconCache, item: &Item, selected: bool) -> Response {
    let icon = icon_cache::source_for_item(item).and_then(|source| icons.get(source));
    // A file's subtitle is its folder, which reads better with `~` for home.
    let detail =
        if item.is_on_disk() { paths::shortened(&item.subtitle) } else { Cow::Borrowed(item.subtitle.as_str()) };
    let row = Row {
        picture: icon.map_or(Picture::Symbol(symbol(item.kind)), Picture::Icon),
        title: &item.title,
        subtitle: &detail,
        tag: item.kind_label(),
        keys: &item.keys,
        selected,
    };
    if item.kind == ItemKind::Calculation {
        widgets::answer_row(ui, theme, &row)
    } else {
        widgets::row(ui, theme, &row)
    }
}

/// Stands in for an icon that is missing or still loading.
fn symbol(kind: ItemKind) -> Symbol {
    match kind {
        ItemKind::App => Symbol::App,
        ItemKind::Folder => Symbol::Folder,
        ItemKind::File => Symbol::File,
        ItemKind::Command(command) if command.is_power() => Symbol::Power,
        ItemKind::Command(Command::EmptyRecycleBin) => Symbol::Bin,
        ItemKind::Command(_) | ItemKind::External | ItemKind::Hand => Symbol::Command,
        ItemKind::Web => Symbol::Web,
        ItemKind::Calculation => Symbol::Calculator,
        ItemKind::Status => Symbol::Battery,
        ItemKind::Keyword => Symbol::Search,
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
            external: Vec::new(),
            keywords: keywords::items(&keywords::defaults()),
        }
    }

    fn refresh(view: &mut LauncherView, catalog: &Catalog) {
        let (usage, web_search) = (Usage::default(), SearchUrl::default());
        let scope = SearchScope { catalog, usage: &usage, limit: 10, web_search: &web_search, suggestions: true };
        view.refresh(&scope);
    }

    fn view_with(query: &str) -> LauncherView {
        let mut view = LauncherView { query: query.to_owned(), ..LauncherView::default() };
        view.query_changed();
        refresh(&mut view, &catalog());
        view
    }

    fn kinds(view: &LauncherView) -> Vec<ItemKind> {
        view.results.iter().map(|item| item.kind).collect()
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
        refresh(&mut view, &catalog());
        assert_eq!(view.selected().unwrap().title, "Alpha");
    }

    #[test]
    fn a_shrinking_catalog_keeps_the_selection_on_a_row() {
        let mut view = view_with("");
        view.move_selection(2);
        let smaller = Catalog { apps: vec![Item::app("Alpha", "a")], files: Vec::new(), ..catalog() };
        view.catalog_changed();
        refresh(&mut view, &smaller);
        assert_eq!(view.selected().unwrap().title, "Alpha");
    }

    #[test]
    fn the_browser_row_closes_every_search_and_is_all_there_is_when_nothing_matches() {
        assert_eq!(kinds(&view_with("alp")), [ItemKind::App, ItemKind::File, ItemKind::Web]);
        let view = view_with("zzzz");
        assert_eq!(kinds(&view), [ItemKind::Web]);
        assert_eq!(view.selected().unwrap().title, "Search the web for \"zzzz\"");
    }

    #[test]
    fn a_calculation_is_answered_in_the_first_row() {
        let view = view_with("6 * 7");
        assert_eq!(kinds(&view), [ItemKind::Calculation, ItemKind::Web]);
        assert_eq!(view.selected().unwrap().target, "42");
    }

    #[test]
    fn an_empty_query_lists_only_what_can_be_opened() {
        let mut view = view_with("zzzz");
        view.reset();
        refresh(&mut view, &catalog());
        assert_eq!(kinds(&view), [ItemKind::App, ItemKind::App, ItemKind::App]);
        assert_eq!(view.selected().unwrap().title, "Alpha");
    }

    #[test]
    fn without_suggestions_an_empty_query_lists_nothing() {
        let (catalog, usage, web_search) = (catalog(), Usage::default(), SearchUrl::default());
        let scope =
            SearchScope { catalog: &catalog, usage: &usage, limit: 10, web_search: &web_search, suggestions: false };
        let mut view = LauncherView { query: "  ".to_owned(), ..LauncherView::default() };
        view.query_changed();
        view.refresh(&scope);
        assert!(view.is_empty());
        assert_eq!(view.selected(), None);
        view.query = "alp".to_owned();
        view.query_changed();
        view.refresh(&scope);
        assert_eq!(view.selected().unwrap().title, "Alpha");
    }

    #[test]
    fn the_list_is_as_tall_as_its_rows_and_the_gaps_around_them() {
        assert_eq!(view_with("zzzz").content_height(), ROW_HEIGHT + 2.0 * LIST_GAP);
        assert_eq!(view_with("6 * 7").content_height(), ANSWER_ROW_HEIGHT + ROW_HEIGHT + 2.0 * LIST_GAP);
    }

    fn typed(query: &str) -> LauncherView {
        let mut view = LauncherView { query: query.to_owned(), ..LauncherView::default() };
        view.query_changed();
        view.start_typed_keyword(&keywords::defaults());
        refresh(&mut view, &catalog());
        view
    }

    #[test]
    fn a_keyword_and_a_space_search_only_its_site() {
        let view = typed("gg alp");
        assert_eq!(view.keyword().unwrap().key, "gg");
        assert_eq!(view.query, "alp");
        assert_eq!(kinds(&view), [ItemKind::Web]);
        assert_eq!(view.selected().unwrap().title, "Search Google for \"alp\"");
    }

    #[test]
    fn a_scope_keyword_searches_only_its_part() {
        let view = typed("file alp");
        assert_eq!(view.keyword().unwrap().title, "Files");
        assert_eq!(kinds(&view), [ItemKind::File], "no app, and no row for the browser");
    }

    #[test]
    fn a_list_keyword_lists_what_its_command_printed_once_it_arrives() {
        let tmux = Keyword::list("tmux", "tmux sessions", "tmux ls", "attach {item}");
        let mut view = LauncherView::default();
        view.start_keyword(&tmux);
        let (listing, list) = view.begin_listing().unwrap();
        assert_eq!(list.list, "tmux ls");
        refresh(&mut view, &catalog());
        assert!(view.is_empty());
        let (older, _) = (listing, view.begin_listing().unwrap());
        assert_eq!(view.listed(older, Ok(vec!["stale".to_owned()])), None);
        assert_eq!(view.listed(older + 1, Ok(vec!["work".to_owned(), "play".to_owned()])), None);
        refresh(&mut view, &catalog());
        assert_eq!(view.results.iter().map(|item| item.title.as_str()).collect::<Vec<_>>(), ["play", "work"]);
        view.query = "wo".to_owned();
        view.query_changed();
        refresh(&mut view, &catalog());
        assert_eq!(view.selected().unwrap().target, format!("attach {}", crate::shell::quoted("work")));
    }

    #[test]
    fn a_failed_list_is_handed_back_only_while_it_is_wanted() {
        let mut view = LauncherView::default();
        view.start_keyword(&Keyword::list("t", "T", "tmux ls", "attach {item}"));
        let (listing, _) = view.begin_listing().unwrap();
        assert_eq!(view.listed(listing, Err("no server".to_owned())), Some("no server".to_owned()));
        view.reset();
        assert_eq!(view.listed(listing, Err("no server".to_owned())), None);
        assert!(view.begin_listing().is_none(), "only a list keyword lists");
    }

    #[test]
    fn the_power_keyword_lists_the_battery_above_the_power_commands() {
        let mut view = LauncherView::default();
        view.start_keyword(&Keyword::scope("power", "Power", Scope::Power));
        assert!(view.wants_power_state());
        view.set_power_state(vec![Item::status("Battery 82%", "On battery, 3 h left")]);
        let catalog = Catalog::default();
        refresh(&mut view, &catalog);
        assert_eq!(view.results[0].kind, ItemKind::Status);
        assert_eq!(view.results[1].kind, ItemKind::Command(Command::Lock));
        assert_eq!(view.selected().unwrap().kind, ItemKind::Command(Command::Lock), "Enter does nothing with a status");
        assert!(
            view.results[1..].iter().all(|item| matches!(item.kind, ItemKind::Command(command) if command.is_power()))
        );
        view.start_keyword(&keywords::defaults()[0]);
        assert!(!view.wants_power_state());
    }

    #[test]
    fn a_question_mark_lists_every_keyword_in_the_order_of_the_config() {
        let view = view_with(" ? ");
        let keys: Vec<&str> = view.results.iter().map(|item| item.target.as_str()).collect();
        let configured: Vec<String> = keywords::defaults().into_iter().map(|keyword| keyword.key).collect();
        assert_eq!(keys, configured);
        assert_eq!(view.selected().unwrap().kind, ItemKind::Keyword);
    }

    #[test]
    fn a_keyword_alone_lists_nothing_until_words_follow() {
        let view = typed("yt ");
        assert_eq!(view.keyword().unwrap().key, "yt");
        assert!(view.is_empty() && !view.is_blank());
    }

    #[test]
    fn a_keyword_in_use_is_not_started_again_by_its_key() {
        let view = typed("gg gg rust");
        assert_eq!(view.query, "gg rust");
        assert_eq!(view.selected().unwrap().title, "Search Google for \"gg rust\"");
    }

    #[test]
    fn leaving_a_keyword_searches_everything_again() {
        let mut view = typed("gg alp");
        assert!(view.leave_keyword());
        assert!(!view.leave_keyword());
        refresh(&mut view, &catalog());
        assert_eq!(view.selected().unwrap().title, "Alpha");
    }

    #[test]
    fn its_row_starts_a_keyword_and_opening_the_window_again_ends_it() {
        let mut view = view_with("youtube");
        assert_eq!(view.selected().unwrap().kind, ItemKind::Keyword);
        view.start_keyword(&keywords::defaults()[1]);
        assert_eq!((view.keyword().unwrap().key.as_str(), view.query.as_str()), ("yt", ""));
        view.reset();
        assert!(view.is_blank());
    }

    #[test]
    fn results_are_not_searched_again_until_something_changes() {
        let mut view = view_with("alp");
        view.query = "beta".to_owned();
        refresh(&mut view, &catalog());
        assert_eq!(view.selected().unwrap().title, "Alpha", "no change was announced");
    }
}
