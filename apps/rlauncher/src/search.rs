//! Ranks everything the launcher knows against what was typed.

use std::borrow::Cow;
use std::cmp::Ordering;

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as MatcherConfig, Matcher, Utf32Str};

use crate::item::{Command, Item, ItemKind};
use crate::keywords::Scope;
use crate::usage::Usage;

/// Apps beat files on an equal match, since launching is the common case.
const APP_BONUS: u32 = 40;
const COMMAND_BONUS: u32 = 20;
const FOLDER_BONUS: u32 = 8;
/// A keyword whose key is typed in full comes first, so Enter takes it.
const TYPED_KEY_BONUS: u32 = 1000;
/// Each past open is worth this much, up to `MAX_COUNTED_OPENS`.
const BONUS_PER_OPEN: u32 = 4;
const MAX_COUNTED_OPENS: u32 = 20;

#[derive(Debug, Clone, PartialEq)]
pub struct Catalog {
    pub apps: Vec<Item>,
    pub files: Vec<Item>,
    pub commands: Vec<Item>,
    /// Commands other programs list, such as the leader keys: found by a
    /// search, never suggested.
    pub external: Vec<Item>,
    /// The keywords from the config, found by their key or title.
    pub keywords: Vec<Item>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            apps: Vec::new(),
            files: Vec::new(),
            commands: Command::ALL.into_iter().map(Item::command).collect(),
            external: Vec::new(),
            keywords: Vec::new(),
        }
    }
}

impl Catalog {
    /// What is searched in `scope`, or everything.
    fn parts(&self, scope: Option<Scope>) -> Box<dyn Iterator<Item = &Item> + '_> {
        match scope {
            None => Box::new(
                self.apps.iter().chain(&self.commands).chain(&self.external).chain(&self.files).chain(&self.keywords),
            ),
            Some(Scope::Apps) => Box::new(self.apps.iter()),
            Some(Scope::Files) => Box::new(self.files.iter()),
            Some(Scope::Commands) => Box::new(self.commands.iter().chain(&self.external)),
            Some(Scope::Power) => Box::new(self.commands.iter().filter(|item| is_power(item))),
            Some(Scope::Passwords | Scope::Tasks) => Box::new(std::iter::empty()),
        }
    }
}

struct Ranked<'a> {
    score: u32,
    item: &'a Item,
}

/// Keeps the matchers' scratch memory between searches.
pub struct Searcher {
    names: Matcher,
    paths: Matcher,
    buffer: Vec<char>,
}

impl Default for Searcher {
    fn default() -> Self {
        Self {
            names: Matcher::new(MatcherConfig::DEFAULT),
            paths: Matcher::new(MatcherConfig::DEFAULT.match_paths()),
            buffer: Vec::new(),
        }
    }
}

impl Searcher {
    /// The best `limit` items for `query`, best first.
    pub fn search(&mut self, catalog: &Catalog, usage: &Usage, query: &str, limit: usize) -> Vec<Item> {
        self.search_in(None, catalog, usage, query, limit)
    }

    /// The same within `scope` alone, as a keyword searches; everything when
    /// there is none. Only files are searched by their paths.
    pub fn search_in(
        &mut self,
        scope: Option<Scope>,
        catalog: &Catalog,
        usage: &Usage,
        query: &str,
        limit: usize,
    ) -> Vec<Item> {
        let query = query.trim();
        if query.is_empty() {
            return suggestions(scope, catalog, usage, limit);
        }
        let ranked = if is_path_query(query) && matches!(scope, None | Some(Scope::Files)) {
            self.rank_paths(catalog, usage, query)
        } else {
            self.rank_names(scope, catalog, usage, query)
        };
        best(ranked, limit)
    }

    /// The best `limit` of `items` for `query`, as a list keyword lists
    /// them: by name, and with nothing typed all of them, most opened first.
    pub fn search_items(&mut self, items: &[Item], usage: &Usage, query: &str, limit: usize) -> Vec<Item> {
        let query = query.trim();
        let ranked: Vec<Ranked> = if query.is_empty() {
            let ordered = most_opened_first(items, usage);
            return ordered.into_iter().take(limit).cloned().collect();
        } else {
            self.rank(items.iter(), usage, query)
        };
        best(ranked, limit)
    }

    fn rank_names<'a>(
        &mut self,
        scope: Option<Scope>,
        catalog: &'a Catalog,
        usage: &Usage,
        query: &str,
    ) -> Vec<Ranked<'a>> {
        self.rank(catalog.parts(scope), usage, query)
    }

    fn rank<'a>(&mut self, items: impl Iterator<Item = &'a Item>, usage: &Usage, query: &str) -> Vec<Ranked<'a>> {
        let pattern = fuzzy_pattern(query);
        items
            .filter_map(|item| {
                let matched = pattern.score(Utf32Str::new(&searched_text(item), &mut self.buffer), &mut self.names)?;
                let typed_key = item.kind == ItemKind::Keyword && item.target.eq_ignore_ascii_case(query);
                let key_bonus = if typed_key { TYPED_KEY_BONUS } else { 0 };
                Some(Ranked { score: matched + bonus(item, usage) + key_bonus, item })
            })
            .collect()
    }

    /// A query with a slash is matched against whole paths, so `docs\rep`
    /// finds `D:\Docs\Report.pdf`. Either slash stands for the system's own.
    fn rank_paths<'a>(&mut self, catalog: &'a Catalog, usage: &Usage, query: &str) -> Vec<Ranked<'a>> {
        let pattern = fuzzy_pattern(&query.replace(['/', '\\'], std::path::MAIN_SEPARATOR_STR));
        catalog
            .files
            .iter()
            .filter_map(|item| {
                let matched = pattern.score(Utf32Str::new(&item.target, &mut self.buffer), &mut self.paths)?;
                Some(Ranked { score: matched + bonus(item, usage), item })
            })
            .collect()
    }
}

fn is_power(item: &Item) -> bool {
    matches!(item.kind, ItemKind::Command(command) if command.is_power())
}

fn is_path_query(query: &str) -> bool {
    query.contains(['\\', '/'])
}

/// Words are matched separately and all must appear; case never matters.
fn fuzzy_pattern(query: &str) -> Pattern {
    Pattern::new(query, CaseMatching::Ignore, Normalization::Smart, AtomKind::Fuzzy)
}

/// What a name search reads: the title, and for another program's command
/// the group it sits in too, so `toggle` lists every toggle and `send jmr`
/// finds the right one of two commands titled JMR. A keyword is found by its
/// key as well.
fn searched_text(item: &Item) -> Cow<'_, str> {
    match item.kind {
        ItemKind::External if !item.subtitle.is_empty() => Cow::Owned(format!("{} {}", item.title, item.subtitle)),
        ItemKind::Keyword => Cow::Owned(format!("{} {}", item.title, item.target)),
        ItemKind::Login | ItemKind::Task => Cow::Owned(format!("{} {}", item.title, item.subtitle)),
        _ => Cow::Borrowed(&item.title),
    }
}

fn bonus(item: &Item, usage: &Usage) -> u32 {
    let kind_bonus = match item.kind {
        ItemKind::App => APP_BONUS,
        ItemKind::Command(_) | ItemKind::External | ItemKind::Keyword => COMMAND_BONUS,
        ItemKind::Folder => FOLDER_BONUS,
        ItemKind::File
        | ItemKind::Web
        | ItemKind::Calculation
        | ItemKind::Status
        | ItemKind::Hand
        | ItemKind::Login
        | ItemKind::Task
        | ItemKind::NewTask => 0,
    };
    kind_bonus + usage_bonus(item, usage)
}

fn usage_bonus(item: &Item, usage: &Usage) -> u32 {
    opens(item, usage).min(MAX_COUNTED_OPENS) * BONUS_PER_OPEN
}

/// How often `item` was opened. Its key is built only when anything was.
fn opens(item: &Item, usage: &Usage) -> u32 {
    if usage.is_empty() { 0 } else { usage.count(&item.usage_key()) }
}

/// The best `limit` of `ranked`, best first. A short query matches most of
/// the files, so only the few kept are sorted.
fn best(mut ranked: Vec<Ranked>, limit: usize) -> Vec<Item> {
    if limit < ranked.len() {
        ranked.select_nth_unstable_by(limit, best_first);
        ranked.truncate(limit);
    }
    ranked.sort_by(best_first);
    ranked.into_iter().map(|ranked| ranked.item.clone()).collect()
}

/// Higher score first; a shorter title is the closer match on a tie.
fn best_first(left: &Ranked, right: &Ranked) -> Ordering {
    right
        .score
        .cmp(&left.score)
        .then_with(|| left.item.title.len().cmp(&right.item.title.len()))
        .then_with(|| left.item.title.cmp(&right.item.title))
}

/// With nothing typed: apps, most opened first, then rLauncher's own
/// commands. Within a scope, what it holds; for files only those opened
/// before, since the rest are too many to be worth a list.
fn suggestions(scope: Option<Scope>, catalog: &Catalog, usage: &Usage, limit: usize) -> Vec<Item> {
    let suggested: Vec<&Item> = match scope {
        None => most_opened_first(&catalog.apps, usage).into_iter().chain(&catalog.commands).collect(),
        Some(Scope::Apps) => most_opened_first(&catalog.apps, usage),
        Some(Scope::Commands) => catalog.commands.iter().chain(&catalog.external).collect(),
        Some(Scope::Power | Scope::Passwords | Scope::Tasks) => catalog.parts(scope).collect(),
        Some(Scope::Files) => {
            let opened = catalog.files.iter().filter(|item| opens(item, usage) > 0);
            most_opened_first(opened, usage)
        }
    };
    suggested.into_iter().take(limit).cloned().collect()
}

/// Ties go by name, ignoring case.
fn most_opened_first<'a>(items: impl IntoIterator<Item = &'a Item>, usage: &Usage) -> Vec<&'a Item> {
    let mut items: Vec<&Item> = items.into_iter().collect();
    items.sort_by_cached_key(|item| (std::cmp::Reverse(opens(item, usage)), item.title.to_lowercase()));
    items
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::paths::native;

    fn path(windows_path: &str) -> PathBuf {
        PathBuf::from(native(windows_path))
    }

    fn catalog() -> Catalog {
        Catalog {
            apps: vec![
                Item::app("Visual Studio Code", "code"),
                Item::app("Calculator", "calc"),
                Item::app("Google Chrome", "chrome"),
                Item::app("Notepad", "notepad"),
            ],
            files: vec![
                Item::path(&path(r"D:\Docs\Calculus notes.pdf"), false),
                Item::path(&path(r"D:\Docs\Report.pdf"), false),
                Item::path(&path(r"D:\Projects\chrome-extension"), true),
                Item::path(&path(r"D:\Projects\chrome-extension\notes.txt"), false),
                Item::path(&path(r"D:\Docs\Résumé.docx"), false),
            ],
            ..Catalog::default()
        }
    }

    fn titles(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.title.as_str()).collect()
    }

    fn search(query: &str) -> Vec<Item> {
        Searcher::default().search(&catalog(), &Usage::default(), query, 10)
    }

    #[test]
    fn empty_query_lists_apps_by_name_then_commands() {
        let results = search("  ");
        assert_eq!(
            titles(&results)[..5],
            ["Calculator", "Google Chrome", "Notepad", "Visual Studio Code", "Clipboard History"]
        );
        assert!(results.iter().all(|item| !matches!(item.kind, ItemKind::File | ItemKind::Folder)));
    }

    #[test]
    fn empty_query_puts_most_opened_apps_first() {
        let mut usage = Usage::default();
        usage.record(&Item::app("Notepad", "notepad").usage_key());
        let results = Searcher::default().search(&catalog(), &usage, "", 10);
        assert_eq!(results[0].title, "Notepad");
        assert_eq!(results[1].title, "Calculator");
    }

    #[test]
    fn apps_outrank_files_on_a_similar_match() {
        assert_eq!(titles(&search("calc"))[..2], ["Calculator", "Calculus notes.pdf"]);
    }

    #[test]
    fn matching_ignores_case_and_accents_and_allows_gaps() {
        assert_eq!(search("NOTEPAD")[0].title, "Notepad");
        assert_eq!(search("vsc")[0].title, "Visual Studio Code");
        assert_eq!(search("resume")[0].title, "Résumé.docx");
    }

    #[test]
    fn every_word_must_match() {
        assert_eq!(titles(&search("studio code")), ["Visual Studio Code"]);
        assert!(search("studio zzz").is_empty());
    }

    #[test]
    fn folders_and_files_are_both_found() {
        let results = search("chrome");
        assert_eq!(results[0].title, "Google Chrome");
        assert!(results.iter().any(|item| item.kind == ItemKind::Folder));
    }

    #[test]
    fn nothing_matches_nonsense() {
        assert!(search("qqqqzzzz").is_empty());
    }

    #[test]
    fn commands_are_searchable() {
        assert_eq!(search("quit")[0].kind, ItemKind::Command(Command::Quit));
        assert_eq!(search("clipboard")[0].kind, ItemKind::Command(Command::ClipboardHistory));
    }

    fn with_leader_commands() -> Catalog {
        let leader = |title: &str, group: &str, keys: &[&str]| {
            let keys: Vec<String> = keys.iter().map(|key| (*key).to_owned()).collect();
            Item::external(title, group, keys.clone(), &format!("run-leader-command.exe {}", keys.join(" ")))
        };
        Catalog {
            external: vec![
                leader("Pomodoro start / pause", "toggle", &["t", "p"]),
                leader("keep awake", "toggle", &["t", "k"]),
                leader("JMR", "go to workspace", &["g", "j"]),
                leader("JMR", "window › send to workspace", &["w", "s", "j"]),
            ],
            ..catalog()
        }
    }

    fn search_leader(query: &str) -> Vec<Item> {
        Searcher::default().search(&with_leader_commands(), &Usage::default(), query, 10)
    }

    #[test]
    fn other_programs_commands_are_found_by_name_with_their_keys() {
        let found = search_leader("pomodoro");
        assert_eq!(found[0].title, "Pomodoro start / pause");
        assert_eq!(found[0].keys, ["t", "p"]);
    }

    #[test]
    fn other_programs_commands_are_found_by_their_group_too() {
        assert_eq!(titles(&search_leader("toggle")), ["keep awake", "Pomodoro start / pause"]);
        let sent = search_leader("send jmr");
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].keys, ["w", "s", "j"]);
    }

    #[test]
    fn other_programs_commands_are_never_suggested() {
        let suggested = Searcher::default().search(&with_leader_commands(), &Usage::default(), "", 100);
        assert!(suggested.iter().all(|item| item.kind != ItemKind::External));
    }

    fn with_keywords() -> Catalog {
        Catalog { keywords: crate::keywords::items(&crate::keywords::defaults()), ..catalog() }
    }

    #[test]
    fn a_keyword_is_found_by_its_title_and_comes_first_when_its_key_is_typed() {
        let catalog = with_keywords();
        let found = |query| Searcher::default().search(&catalog, &Usage::default(), query, 10);
        assert_eq!(found("youtu")[0].title, "YouTube");
        let typed = found("GG");
        assert_eq!((typed[0].kind, typed[0].title.as_str()), (ItemKind::Keyword, "Google"));
        assert_eq!(found("goo")[0].title, "Google Chrome", "only a key typed in full jumps ahead");
    }

    #[test]
    fn keywords_are_never_suggested() {
        let suggested = Searcher::default().search(&with_keywords(), &Usage::default(), "", 100);
        assert!(suggested.iter().all(|item| item.kind != ItemKind::Keyword));
    }

    #[test]
    fn a_scope_searches_only_its_part_of_the_catalog() {
        let found =
            |scope, query| Searcher::default().search_in(Some(scope), &with_keywords(), &Usage::default(), query, 10);
        assert_eq!(titles(&found(Scope::Files, "calc")), ["Calculus notes.pdf"]);
        assert_eq!(titles(&found(Scope::Apps, "calc")), ["Calculator"]);
        assert_eq!(titles(&found(Scope::Files, "docs/rep")), ["Report.pdf"]);
        assert!(found(Scope::Apps, "docs/rep").is_empty(), "apps have no paths to match");
        let commands = found(Scope::Commands, "quit");
        assert!(commands.iter().all(|item| matches!(item.kind, ItemKind::Command(_) | ItemKind::External)));
        assert!(found(Scope::Files, "gg").is_empty(), "keywords belong to no scope");
        assert_eq!(titles(&found(Scope::Power, "re")), ["Restart"], "not Reindex or Clear Clipboard History");
    }

    #[test]
    fn an_empty_query_in_a_scope_lists_what_it_holds_and_only_files_opened_before() {
        let mut usage = Usage::default();
        let report = Item::path(&path(r"D:\Docs\Report.pdf"), false);
        usage.record(&report.usage_key());
        let suggested = |scope| Searcher::default().search_in(Some(scope), &catalog(), &usage, "", 20);
        assert_eq!(titles(&suggested(Scope::Files)), ["Report.pdf"]);
        assert_eq!(titles(&suggested(Scope::Apps)), ["Calculator", "Google Chrome", "Notepad", "Visual Studio Code"]);
        assert_eq!(suggested(Scope::Commands).len(), Command::ALL.len());
        let power = suggested(Scope::Power);
        assert_eq!(titles(&power)[..2], ["Lock", if cfg!(windows) { "Sleep" } else { "Suspend" }]);
        assert_eq!(titles(&power)[2..], ["Restart", "Shut Down", "Sign Out"]);
    }

    #[test]
    fn listed_items_are_found_by_name_and_folder_and_all_listed_most_opened_first() {
        let items = [
            Item::external("app", "~/Projects", Vec::new(), "open app"),
            Item::external("lib", "~/Projects/group", Vec::new(), "open lib"),
            Item::external("notes", "~/Projects", Vec::new(), "open notes"),
        ];
        let mut usage = Usage::default();
        usage.record(&items[2].usage_key());
        let found = |query| Searcher::default().search_items(&items, &usage, query, 10);
        assert_eq!(titles(&found("")), ["notes", "app", "lib"]);
        assert_eq!(titles(&found("group")), ["lib"]);
        assert_eq!(titles(&found("ap")), ["app"]);
    }

    #[test]
    fn slash_searches_whole_paths_with_either_separator() {
        for query in [r"docs\rep", "docs/rep"] {
            let results = search(query);
            assert_eq!(titles(&results), ["Report.pdf"], "{query}");
        }
        assert!(search(r"ext\notes")[0].target.ends_with(&native(r"chrome-extension\notes.txt")));
    }

    #[test]
    fn opening_an_item_often_lifts_it_above_a_better_kind() {
        let mut usage = Usage::default();
        let file = Item::path(&path(r"D:\Docs\Calculus notes.pdf"), false);
        for _ in 0..MAX_COUNTED_OPENS {
            usage.record(&file.usage_key());
        }
        let results = Searcher::default().search(&catalog(), &usage, "calc", 10);
        assert_eq!(results[0].title, "Calculus notes.pdf");
    }

    #[test]
    fn limit_caps_the_results() {
        assert_eq!(Searcher::default().search(&catalog(), &Usage::default(), "", 2).len(), 2);
        assert_eq!(Searcher::default().search(&catalog(), &Usage::default(), "o", 3).len(), 3);
    }

    #[test]
    fn ties_prefer_the_shorter_title() {
        let catalog =
            Catalog { apps: vec![Item::app("Notes Extended", "a"), Item::app("Notes", "b")], ..Catalog::default() };
        let results = Searcher::default().search(&catalog, &Usage::default(), "notes", 10);
        assert_eq!(results[0].title, "Notes");
    }

    /// Times indexing and searching a real folder of yours:
    /// `$env:RLAUNCHER_BENCH_FOLDER = 'D:\Projects'`
    /// `cargo test --release -- --ignored --nocapture times_a_real_folder`
    #[test]
    #[ignore = "a benchmark, run by hand"]
    fn times_a_real_folder() {
        use std::time::Instant;

        let folder = std::env::var("RLAUNCHER_BENCH_FOLDER").expect("set RLAUNCHER_BENCH_FOLDER to a folder");
        let config = crate::config::FilesConfig { folders: vec![folder], ..Default::default() };
        let started = Instant::now();
        let catalog = Catalog { files: crate::files::index(&config), ..Catalog::default() };
        println!("indexed {} entries in {:?}", catalog.files.len(), started.elapsed());
        let mut searcher = Searcher::default();
        for query in ["r", "re", "readme", "main rs", r"src\main", "zzzzqq"] {
            let started = Instant::now();
            let found = searcher.search(&catalog, &Usage::default(), query, 60).len();
            println!("{query:>10}: {found:>2} results in {:?}", started.elapsed());
        }
    }
}
