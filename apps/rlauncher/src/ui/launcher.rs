//! The apps-and-files view: a query and the ranked results under it.

use std::borrow::Cow;

use bitwarden::Login;
use chrono::NaiveDate;
use eframe::egui::{Response, ScrollArea, Ui};
use todoist::Task;

use super::icon_cache::{self, IconCache};
use super::list::Selection;
use super::motion::Glide;
use super::symbols::Symbol;
use super::theme::{ANSWER_ROW_HEIGHT, ROW_HEIGHT, Theme};
use super::widgets::{self, Picture, Row, SelectedHighlight};
use crate::accounts::{self, TaskList, Trouble};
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

/// How far the pw or todo keyword's rows have come.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum AccountState {
    #[default]
    Waiting,
    /// The vault is locked, so the query is its master password.
    Locked,
    /// Bitwarden or Todoist could not be reached; the message says why.
    Failed,
    Ready,
}

#[derive(Default)]
struct AccountRows {
    state: AccountState,
    /// Every login, or every task.
    rows: Vec<Item>,
    /// The tasks due today or before, listed with nothing typed.
    due: Vec<Item>,
    tasks: TaskList,
}

/// Status rows name what they are about in their target, for their symbol.
const VAULT_STATUS: &str = "vault";
const TASKS_STATUS: &str = "tasks";

#[derive(Default)]
pub struct LauncherView {
    pub query: String,
    results: Vec<Item>,
    selection: Selection,
    glide: Glide,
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
    /// What Bitwarden or Todoist sent for the pw or todo keyword.
    account: AccountRows,
    /// The results no longer match the query or the catalog.
    stale: bool,
}

impl LauncherView {
    /// Back to an empty query and no keyword, as each time the window opens.
    pub fn reset(&mut self) {
        self.query.clear();
        self.keyword = None;
        self.account = AccountRows::default();
        self.query_changed();
    }

    /// The pw or todo keyword's scope, while one is in use.
    pub fn account_scope(&self) -> Option<Scope> {
        match self.keyword.as_ref()?.action {
            Action::Scope(scope) if scope.is_account() => Some(scope),
            _ => None,
        }
    }

    /// Forgets the rows of an earlier answer and waits for the next one.
    /// The scope to ask for, if the keyword in use is pw or todo.
    pub fn begin_account(&mut self) -> Option<Scope> {
        let scope = self.account_scope()?;
        self.account = AccountRows::default();
        self.catalog_changed();
        Some(scope)
    }

    /// Whether the query is now the vault's master password.
    pub fn is_locked(&self) -> bool {
        self.account_scope().is_some() && self.account.state == AccountState::Locked
    }

    /// The vault was found locked; the query becomes its master password.
    pub fn lock(&mut self) {
        if self.account_scope().is_some() {
            self.account.state = AccountState::Locked;
            self.query.clear();
            self.query_changed();
        }
    }

    /// Takes in the vault's logins while pw is in use. A problem other than a
    /// locked vault is handed back to be shown.
    pub fn logins_arrived(&mut self, logins: Result<Vec<Login>, Trouble>) -> Option<String> {
        if self.account_scope() != Some(Scope::Passwords) {
            return None;
        }
        let logins = match self.arrived(logins) {
            Ok(logins) => logins,
            Err(message) => return message,
        };
        self.account.rows = logins.iter().map(accounts::login_row).collect();
        None
    }

    /// Takes in Todoist's tasks while todo is in use.
    pub fn tasks_arrived(&mut self, tasks: Result<TaskList, Trouble>, today: NaiveDate) -> Option<String> {
        if self.account_scope() != Some(Scope::Tasks) {
            return None;
        }
        let tasks = match self.arrived(tasks) {
            Ok(tasks) => tasks,
            Err(message) => return message,
        };
        (self.account.rows, self.account.due) = tasks.rows(today);
        self.account.tasks = tasks;
        None
    }

    /// `Ok` keeps going; a locked vault locks; any other problem leaves the
    /// rows empty and comes back as the message to show.
    fn arrived<T>(&mut self, answer: Result<T, Trouble>) -> Result<T, Option<String>> {
        self.catalog_changed();
        match answer {
            Ok(value) => {
                self.account.state = AccountState::Ready;
                Ok(value)
            }
            Err(trouble) if trouble.is_locked() => {
                self.lock();
                Err(None)
            }
            Err(trouble) => {
                self.account.state = AccountState::Failed;
                Err(Some(trouble.to_string()))
            }
        }
    }

    /// What the task `id` says, to name it once it is gone.
    pub fn task_title(&self, id: &str) -> String {
        let task = self.account.tasks.tasks.iter().find(|task| task.id == id);
        task.map(|task| task.content.clone()).unwrap_or_default()
    }

    /// A task ticked off leaves the list.
    pub fn task_closed(&mut self, id: &str) {
        self.account.rows.retain(|row| row.target != id);
        self.account.due.retain(|row| row.target != id);
        self.account.tasks.tasks.retain(|task| task.id != id);
        self.catalog_changed();
    }

    /// A task just added joins the list, among today's if it is due.
    pub fn task_added(&mut self, task: Task, today: NaiveDate) {
        self.account.tasks.tasks.push(task);
        (self.account.rows, self.account.due) = self.account.tasks.rows(today);
        self.catalog_changed();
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
        self.account = AccountRows::default();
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
        // A rescan or an answer arriving while the user has moved down the list
        // must not slide another row under the highlight.
        let kept = self.selected().filter(|_| self.selection.index > 0).map(|item| (item.kind, item.target.clone()));
        self.results = self.results_for(scope);
        let same =
            |item: &Item| kept.as_ref().is_some_and(|(kind, target)| item.kind == *kind && item.target == *target);
        match self.results.iter().position(same) {
            Some(index) => self.selection.index = index,
            None => self.selection.clamp(self.results.len()),
        }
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
                Action::Scope(account) if account.is_account() => self.account_results(*account, scope),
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

    /// The pw or todo keyword's rows: a status while waiting or locked,
    /// then the logins or tasks that match. With nothing typed, todo lists
    /// what is due; with something typed, a last row adds it as a task.
    fn account_results(&mut self, account: Scope, scope: &SearchScope) -> Vec<Item> {
        let status = if account == Scope::Passwords { VAULT_STATUS } else { TASKS_STATUS };
        let row = |title: &str, detail: &str| {
            let mut row = Item::status(title, detail);
            row.target = status.to_owned();
            row
        };
        match self.account.state {
            AccountState::Locked => vec![row("Bitwarden is locked", "Type its master password, then press Enter")],
            AccountState::Waiting if account == Scope::Passwords => vec![row("Opening the vault\u{2026}", "")],
            AccountState::Waiting => vec![row("Fetching your tasks\u{2026}", "")],
            // A task can still be added once Todoist answers again.
            AccountState::Failed if account == Scope::Tasks && self.has_query() => {
                vec![Item::new_task(self.query.trim())]
            }
            AccountState::Failed => Vec::new(),
            AccountState::Ready if account == Scope::Passwords => {
                self.searcher.search_items(&self.account.rows, scope.usage, &self.query, scope.limit)
            }
            AccountState::Ready if !self.has_query() => {
                if self.account.due.is_empty() {
                    vec![row("Nothing due today", "Type to search every task, or to add one")]
                } else {
                    self.account.due.clone()
                }
            }
            AccountState::Ready => {
                let found = self.searcher.search_items(&self.account.rows, scope.usage, &self.query, scope.limit);
                found.into_iter().chain([Item::new_task(self.query.trim())]).collect()
            }
        }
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
            let (highlight, mut selected_row) = (SelectedHighlight::begin(ui), None);
            ui.add_space(LIST_GAP);
            for (index, item) in self.results.iter().enumerate() {
                let is_selected = index == self.selection.index;
                let visible = widgets::next_row_is_visible(ui, row_height(item.kind));
                let response = show_item(ui, theme, visible.then_some(&mut *icons), item, is_selected);
                if is_selected {
                    selected_row = Some(response.rect);
                }
                if is_selected && self.selection.scroll_pending {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    clicked = Some(index);
                }
            }
            if let Some(row) = selected_row {
                highlight.finish(ui, theme, &mut self.glide, row, self.selection.jumped);
            }
            ui.add_space(LIST_GAP);
        });
        self.selection.drawn();
        self.selection.index = clicked.unwrap_or(self.selection.index);
        clicked.is_some()
    }
}

fn row_height(kind: ItemKind) -> f32 {
    if kind == ItemKind::Calculation { ANSWER_ROW_HEIGHT } else { ROW_HEIGHT }
}

/// `icons` is left out for a row out of sight, which needs none.
fn show_item(ui: &mut Ui, theme: &Theme, icons: Option<&mut IconCache>, item: &Item, selected: bool) -> Response {
    let icon = icons.zip(icon_cache::source_for_item(item)).and_then(|(icons, source)| icons.get(source));
    // A file's subtitle is its folder, which reads better with `~` for home.
    let detail =
        if item.is_on_disk() { paths::shortened(&item.subtitle) } else { Cow::Borrowed(item.subtitle.as_str()) };
    let row = Row {
        picture: icon.map_or(Picture::Symbol(symbol(item)), Picture::Icon),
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
fn symbol(item: &Item) -> Symbol {
    match item.kind {
        ItemKind::Status if item.target == VAULT_STATUS => Symbol::Key,
        ItemKind::Status if item.target == TASKS_STATUS => Symbol::Task,
        ItemKind::App => Symbol::App,
        ItemKind::Folder => Symbol::Folder,
        ItemKind::File => Symbol::File,
        ItemKind::Command(command) if command.is_power() => Symbol::Power,
        ItemKind::Command(Command::EmptyTrash) => Symbol::Bin,
        ItemKind::Command(_) | ItemKind::External | ItemKind::Hand => Symbol::Command,
        ItemKind::Web => Symbol::Web,
        ItemKind::Calculation => Symbol::Calculator,
        ItemKind::Status => Symbol::Battery,
        ItemKind::Keyword => Symbol::Search,
        ItemKind::Login => Symbol::Key,
        ItemKind::Task | ItemKind::NewTask => Symbol::Task,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn catalog() -> Catalog {
        Catalog {
            apps: vec![Item::app("Alpha", "a"), Item::app("Beta", "b"), Item::app("Gamma", "g")],
            files: vec![Item::path(Path::new("/Docs/alphabet.txt"), false)],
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
    fn a_rescan_keeps_the_highlight_on_the_row_it_was_on() {
        let mut view = view_with("");
        view.move_selection(1);
        let grown = Catalog { apps: [vec![Item::app("Aardvark", "aa")], catalog().apps].concat(), ..catalog() };
        view.catalog_changed();
        refresh(&mut view, &grown);
        assert_eq!(view.selected().unwrap().title, "Beta");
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

    fn account_view(scope: Scope) -> LauncherView {
        let mut view = LauncherView::default();
        view.start_keyword(&Keyword::scope("k", "K", scope));
        assert_eq!(view.begin_account(), Some(scope));
        view
    }

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 21).unwrap()
    }

    fn task(id: &str, content: &str, due: Option<&str>) -> Task {
        let due = due.map(|date| todoist::Due { date: date.into(), string: date.into(), is_recurring: false });
        Task { id: id.into(), content: content.into(), due, ..Task::default() }
    }

    #[test]
    fn a_locked_vault_turns_the_query_into_its_master_password() {
        let mut view = account_view(Scope::Passwords);
        refresh(&mut view, &Catalog::default());
        assert_eq!(view.results[0].title, "Opening the vault\u{2026}");
        view.query = "half typed search".into();
        let locked = Err(Trouble::Bitwarden(bitwarden::Problem::Locked));
        assert_eq!(view.logins_arrived(locked), None);
        assert!(view.is_locked());
        assert_eq!(view.query, "", "what was typed before is not sent as the password");
        refresh(&mut view, &Catalog::default());
        assert_eq!(view.results[0].title, "Bitwarden is locked");
        view.leave_keyword();
        assert!(!view.is_locked());
    }

    #[test]
    fn logins_are_found_by_name_username_or_site() {
        let mut view = account_view(Scope::Passwords);
        let login = |id: &str, name: &str, username: &str, uri: &str| bitwarden::Login {
            id: id.into(),
            name: name.into(),
            username: username.into(),
            uris: vec![uri.into()],
            has_totp: false,
        };
        let logins =
            vec![login("1", "Bank", "hhk", "https://bank.example"), login("2", "Forge", "dev", "https://git.example")];
        assert_eq!(view.logins_arrived(Ok(logins)), None);
        for (query, found) in [("bank", "Bank"), ("dev", "Forge"), ("git.ex", "Forge")] {
            view.query = query.into();
            view.query_changed();
            refresh(&mut view, &Catalog::default());
            assert_eq!(view.selected().map(|row| row.title.as_str()), Some(found), "{query}");
            assert_eq!(view.selected().unwrap().kind, ItemKind::Login);
        }
        let failed = view.logins_arrived(Err(Trouble::Bitwarden(bitwarden::Problem::NotInstalled)));
        assert!(failed.unwrap().contains("isn't installed"));
        refresh(&mut view, &Catalog::default());
        assert!(view.results.is_empty(), "the logins of before are not offered as if they were fresh");
    }

    #[test]
    fn todo_lists_what_is_due_and_offers_to_add_what_is_typed() {
        let mut view = account_view(Scope::Tasks);
        let tasks = TaskList {
            tasks: vec![task("1", "Pay rent", Some("2026-12-20")), task("2", "Buy a lamp", None)],
            ..TaskList::default()
        };
        assert_eq!(view.tasks_arrived(Ok(tasks), today()), None);
        refresh(&mut view, &Catalog::default());
        let titles: Vec<&str> = view.results.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["Pay rent"]);
        view.query = "lamp".into();
        view.query_changed();
        refresh(&mut view, &Catalog::default());
        let rows: Vec<(ItemKind, &str)> = view.results.iter().map(|row| (row.kind, row.title.as_str())).collect();
        assert_eq!(rows, [(ItemKind::Task, "Buy a lamp"), (ItemKind::NewTask, "Add \u{201c}lamp\u{201d}")]);
        assert_eq!(view.task_title("2"), "Buy a lamp");
        view.task_closed("1");
        view.task_added(task("3", "Call mum", Some("2026-12-21")), today());
        view.query.clear();
        view.query_changed();
        refresh(&mut view, &Catalog::default());
        assert_eq!(view.results.iter().map(|row| row.title.as_str()).collect::<Vec<_>>(), ["Call mum"]);
    }

    #[test]
    fn with_nothing_due_todo_says_so() {
        let mut view = account_view(Scope::Tasks);
        view.tasks_arrived(Ok(TaskList::default()), today());
        refresh(&mut view, &Catalog::default());
        assert_eq!((view.results[0].kind, view.results[0].title.as_str()), (ItemKind::Status, "Nothing due today"));
        assert_eq!(symbol(&view.results[0]), Symbol::Task);
    }

    #[test]
    fn when_todoist_cannot_be_reached_nothing_is_said_to_be_due_but_a_task_can_be_typed() {
        let mut view = account_view(Scope::Tasks);
        let offline = view.tasks_arrived(Err(Trouble::Todoist(todoist::Problem::Offline)), today());
        assert!(offline.unwrap().contains("Can't reach Todoist"));
        refresh(&mut view, &Catalog::default());
        assert!(view.results.is_empty());
        view.query = "Call the bank".into();
        view.query_changed();
        refresh(&mut view, &Catalog::default());
        assert_eq!(view.results.iter().map(|row| row.kind).collect::<Vec<_>>(), [ItemKind::NewTask]);
    }

    #[test]
    fn an_answer_for_the_other_keyword_is_dropped() {
        let mut view = account_view(Scope::Passwords);
        assert_eq!(view.tasks_arrived(Err(Trouble::Clipboard("x".into())), today()), None);
        refresh(&mut view, &Catalog::default());
        assert_eq!(view.results[0].title, "Opening the vault\u{2026}");
    }

    #[test]
    fn results_are_not_searched_again_until_something_changes() {
        let mut view = view_with("alp");
        view.query = "beta".to_owned();
        refresh(&mut view, &catalog());
        assert_eq!(view.selected().unwrap().title, "Alpha", "no change was announced");
    }
}
