//! Keywords: a short word and a space that make the launcher search one place
//! only, such as `gg rust` for Google. Raycast's way rather than a leading
//! `/`, since a slash already starts a path search and every Linux path.

use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer};

use crate::item::Item;
use crate::web::SearchUrl;
use crate::{paths, shell};

/// Where the item goes in a list keyword's `run`.
const ITEM_PLACEHOLDER: &str = "{item}";
/// Where the typed text goes in a hand keyword's `run`.
const QUERY_PLACEHOLDER: &str = "{query}";
/// More lines than this are left out, and the command stopped, so one that
/// prints a whole disk cannot fill memory.
const MAX_LISTED: usize = 10_000;
/// Only the first lines of what a command says on stderr are kept.
const MAX_COMPLAINT_LINES: usize = 100;
/// A command that runs longer than this is stopped, so one that hangs does
/// not hold up every later one, nor leave a thread waiting on it for good.
const LIST_TIME_LIMIT: Duration = Duration::from_secs(10);
const HAND_TIME_LIMIT: Duration = Duration::from_secs(30);
/// How long a command's output may stay open once it has ended: something it
/// started in the background can hold it open for as long as that runs.
const OUTPUT_GRACE: Duration = Duration::from_millis(300);
const POLL: Duration = Duration::from_millis(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keyword {
    /// What is typed before the space; never empty and without spaces.
    pub key: String,
    /// What the search bar shows once the keyword is in use.
    pub title: String,
    /// Words for the empty search bar, such as an example of what to type;
    /// without one it is "Search" and the title.
    pub hint: Option<String>,
    pub action: Action,
}

/// What a keyword searches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// A site, through the browser.
    Web(SearchUrl),
    /// One part of what the launcher knows.
    Scope(Scope),
    /// The lines a command prints, each opened by another command.
    List(List),
    /// A command that is handed what was typed, such as an expense to note.
    Hand(Hand),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hand {
    /// The command line, with `{query}` where the typed text goes.
    pub run: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    /// A command line for the system's shell that prints one item a line.
    pub list: String,
    /// The command line that opens an item, with `{item}` where it goes.
    pub run: String,
}

/// The parts of the catalog a keyword can search on their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Apps,
    Files,
    /// rLauncher's own commands and those other programs list.
    Commands,
    /// The battery's state, then locking, suspending, restarting, shutting
    /// down and signing out.
    Power,
    /// The logins in the Bitwarden vault (see `accounts`).
    Passwords,
    /// Todoist's tasks, and adding one.
    Tasks,
}

impl Scope {
    /// Whether it lists what Bitwarden or Todoist sends rather than part of
    /// the catalog.
    pub fn is_account(self) -> bool {
        matches!(self, Scope::Passwords | Scope::Tasks)
    }
}

/// The keyword as written in the config, checked into a `Keyword` so that a
/// mistake is reported with its line like any other.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    key: String,
    title: String,
    url: Option<SearchUrl>,
    scope: Option<Scope>,
    list: Option<String>,
    run: Option<String>,
    hint: Option<String>,
}

impl<'de> Deserialize<'de> for Keyword {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let written = Written::deserialize(deserializer)?;
        Self::try_from(written).map_err(serde::de::Error::custom)
    }
}

impl TryFrom<Written> for Keyword {
    type Error = String;

    fn try_from(written: Written) -> Result<Self, String> {
        let key = written.key.trim().to_owned();
        if key.is_empty() || key.contains(char::is_whitespace) {
            return Err(format!("the keyword \"{}\" must be one word", written.key));
        }
        let action = match (written.url, written.scope, written.list, written.run) {
            (Some(url), None, None, None) => Action::Web(url),
            (None, Some(scope), None, None) => Action::Scope(scope),
            (None, None, Some(list), Some(run)) if run.contains(ITEM_PLACEHOLDER) => Action::List(List { list, run }),
            (None, None, Some(_), Some(_)) => return Err(format!("the keyword {key} needs {{item}} in its run")),
            (None, None, Some(_), None) => return Err(format!("the keyword {key} needs a run beside its list")),
            (None, None, None, Some(run)) if run.contains(QUERY_PLACEHOLDER) => Action::Hand(Hand { run }),
            (None, None, None, Some(_)) => {
                return Err(format!("the keyword {key} needs {{query}} in its run, or a list beside it"));
            }
            (None, None, None, None) => return Err(format!("the keyword {key} needs a url, a scope, a list or a run")),
            _ => return Err(format!("the keyword {key} takes only one of url, scope and list")),
        };
        let hint = written.hint.map(|hint| hint.trim().to_owned()).filter(|hint| !hint.is_empty());
        Ok(Self { key, title: written.title.trim().to_owned(), hint, action })
    }
}

impl Keyword {
    pub fn web(key: &str, title: &str, url: &str) -> Self {
        let url = SearchUrl::parse(url).expect("a built-in search address is valid");
        Self { key: key.to_owned(), title: title.to_owned(), hint: None, action: Action::Web(url) }
    }

    pub fn scope(key: &str, title: &str, scope: Scope) -> Self {
        Self { key: key.to_owned(), title: title.to_owned(), hint: None, action: Action::Scope(scope) }
    }

    pub fn list(key: &str, title: &str, list: &str, run: &str) -> Self {
        let list = List { list: list.to_owned(), run: run.to_owned() };
        Self { key: key.to_owned(), title: title.to_owned(), hint: None, action: Action::List(list) }
    }

    #[cfg(test)]
    pub fn hand(key: &str, title: &str, run: &str) -> Self {
        let hand = Hand { run: run.to_owned() };
        Self { key: key.to_owned(), title: title.to_owned(), hint: None, action: Action::Hand(hand) }
    }

    /// Words for the empty search bar while the keyword is in use.
    pub fn placeholder(&self) -> String {
        match (&self.hint, &self.action) {
            (Some(hint), _) => hint.clone(),
            (None, Action::Hand(_)) => format!("Type for {}, then Enter", self.title),
            (None, _) => format!("Search {}", self.title),
        }
    }
}

/// The keywords a new config starts with. On Linux these include the git
/// repositories under `~/Projects`, opened in Neovim, and tmux's sessions.
pub fn defaults() -> Vec<Keyword> {
    let mut keywords = vec![
        Keyword::web("gg", "Google", "https://www.google.com/search?q={query}"),
        Keyword::web("yt", "YouTube", "https://www.youtube.com/results?search_query={query}"),
        Keyword::scope("file", "Files", Scope::Files),
        Keyword::scope("power", "Power", Scope::Power),
    ];
    if cfg!(target_os = "linux") {
        keywords.extend([
            Keyword::list("nvim", "Projects", PROJECTS, "ghostty --working-directory={item} -e nvim"),
            Keyword::list("tmux", "tmux sessions", "tmux list-sessions -F '#S'", "ghostty -e tmux attach -t {item}"),
            Keyword::scope("pw", "Passwords", Scope::Passwords),
            Keyword::scope("todo", "Tasks", Scope::Tasks),
        ]);
    }
    keywords
}

/// Every folder with a `.git` in it, down to `~/Projects/group/repository`.
/// A repository's own folders are not searched for more.
const PROJECTS: &str = r"find ~/Projects -maxdepth 3 -name .git -prune -printf '%h\n'";

/// A key used twice would make one of the two unreachable.
pub fn check(keywords: &[Keyword]) -> Result<(), String> {
    for (index, keyword) in keywords.iter().enumerate() {
        if keywords[..index].iter().any(|earlier| earlier.key.eq_ignore_ascii_case(&keyword.key)) {
            return Err(format!("the keyword {} is listed twice", keyword.key));
        }
    }
    Ok(())
}

/// The keyword `query` starts with, followed by a space, and what comes after
/// it. Case does not matter, as nowhere else in a search.
pub fn typed<'a, 'q>(query: &'q str, keywords: &'a [Keyword]) -> Option<(&'a Keyword, &'q str)> {
    let (word, rest) = query.split_once(' ')?;
    let keyword = keywords.iter().find(|keyword| keyword.key.eq_ignore_ascii_case(word))?;
    Some((keyword, rest.trim_start()))
}

impl List {
    /// Runs the list command and returns its lines; slow, so it is called on
    /// a thread of its own. A command that fails but prints something still
    /// lists it, since `find` fails over one folder it cannot read. The error
    /// is what it said, to show in the window.
    pub fn lines(&self) -> Result<Vec<String>, String> {
        let printed = run_for(&mut shell::shell_command(&self.list), LIST_TIME_LIMIT, MAX_LISTED)
            .map_err(|problem| format!("{} could not be started: {problem}", self.list))?;
        if printed.out.is_empty() && !printed.succeeded() {
            let reason = match (printed.err.first(), printed.status) {
                (Some(line), _) => line.clone(),
                (None, Some(status)) => format!("ended with {status}"),
                (None, None) => "took too long and was stopped".to_owned(),
            };
            return Err(format!("{}: {reason}", self.list));
        }
        Ok(printed.out)
    }

    /// A row for each line, opened by `run` with the line in place of
    /// `{item}`. A line that is a full path is shown as a name and a folder.
    pub fn items(&self, lines: &[String]) -> Vec<Item> {
        lines
            .iter()
            .map(|line| {
                let command_line = self.run.replace(ITEM_PLACEHOLDER, &shell::quoted(line));
                let path = Path::new(line);
                let name = path.file_name().filter(|_| path.is_absolute());
                match (name, path.parent()) {
                    (Some(name), Some(folder)) => {
                        let folder = paths::shortened(&folder.to_string_lossy()).into_owned();
                        Item::external(&name.to_string_lossy(), &folder, Vec::new(), &command_line)
                    }
                    _ => Item::external(line, "", Vec::new(), &command_line),
                }
            })
            .collect()
    }
}

impl Hand {
    /// The row that hands `text` to the command, or none while nothing is
    /// typed.
    pub fn item(&self, title: &str, text: &str) -> Option<Item> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let command_line = self.run.replace(QUERY_PLACEHOLDER, &shell::quoted(text));
        Some(Item::hand(text, title, &command_line))
    }
}

/// Runs a hand keyword's command line and waits for it; called on a thread
/// of its own. What it printed last comes back to show in the window, such as
/// a new total; a failure comes back as what it said on stderr, so a mistake
/// in what was typed can be fixed and sent again.
pub fn hand_over(command_line: &str) -> Result<String, String> {
    hand_over_within(command_line, HAND_TIME_LIMIT)
}

fn hand_over_within(command_line: &str, time_limit: Duration) -> Result<String, String> {
    let printed = run_for(&mut shell::shell_command(command_line), time_limit, MAX_LISTED)
        .map_err(|problem| format!("{command_line} could not be started: {problem}"))?;
    let Some(status) = printed.status else {
        return Err(format!("{command_line} took too long and was stopped"));
    };
    if status.success() {
        return Ok(printed.out.last().cloned().unwrap_or_else(|| "Done".to_owned()));
    }
    Err(printed
        .err
        .last()
        .or(printed.out.last())
        .cloned()
        .unwrap_or_else(|| format!("{command_line} ended with {status}")))
}

/// The lines a command printed, trimmed and without blank ones.
struct Printed {
    out: Vec<String>,
    err: Vec<String>,
    /// How it ended; `None` when it was stopped, for taking too long or for
    /// printing more lines than were wanted.
    status: Option<ExitStatus>,
}

impl Printed {
    fn succeeded(&self) -> bool {
        self.status.is_some_and(|status| status.success())
    }

    /// Keeps a line a reader sent. True when it says its stream has ended.
    fn take(&mut self, (stream, line): (Stream, Option<String>)) -> bool {
        match (stream, line) {
            (Stream::Out, Some(line)) => self.out.push(line),
            (Stream::Err, Some(line)) => self.err.push(line),
            (_, None) => return true,
        }
        false
    }
}

/// Runs `command` for at most `time_limit`, keeping at most `max_lines` of
/// what it prints. Its output is read on threads of its own, so a full pipe
/// never stalls it and nothing past the limits is held in memory.
fn run_for(command: &mut Command, time_limit: Duration, max_lines: usize) -> io::Result<Printed> {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let deadline = Instant::now() + time_limit;
    let (sender, received) = mpsc::channel();
    read_lines_on_a_thread(child.stdout.take(), max_lines, Stream::Out, sender.clone());
    read_lines_on_a_thread(child.stderr.take(), MAX_COMPLAINT_LINES, Stream::Err, sender);
    let mut printed = Printed { out: Vec::new(), err: Vec::new(), status: None };
    let mut open_streams = 2;
    printed.status = loop {
        for message in received.try_iter() {
            open_streams -= usize::from(printed.take(message));
        }
        // Lines enough: the rest is not wanted, so the command need not go on.
        if printed.out.len() >= max_lines || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        thread::sleep(POLL);
    };
    let grace = Instant::now() + OUTPUT_GRACE;
    while open_streams > 0 {
        match received.recv_timeout(grace.saturating_duration_since(Instant::now())) {
            Ok(message) => open_streams -= usize::from(printed.take(message)),
            Err(_) => break,
        }
    }
    Ok(printed)
}

#[derive(Clone, Copy)]
enum Stream {
    Out,
    Err,
}

/// Sends each line of `pipe` as it comes, and `None` once it ends or has
/// given `max_lines`.
fn read_lines_on_a_thread(
    pipe: Option<impl Read + Send + 'static>,
    max_lines: usize,
    stream: Stream,
    sender: Sender<(Stream, Option<String>)>,
) {
    thread::spawn(move || {
        if let Some(pipe) = pipe {
            let lines = BufReader::new(pipe).split(b'\n').map_while(Result::ok);
            let lines = lines.map(|line| String::from_utf8_lossy(&line).trim().to_owned());
            for line in lines.filter(|line| !line.is_empty()).take(max_lines) {
                if sender.send((stream, Some(line))).is_err() {
                    return;
                }
            }
        }
        let _ = sender.send((stream, None));
    });
}

/// Each keyword as a row of its own, so searching for its key or title finds
/// it, and shows the key to type next time.
pub fn items(keywords: &[Keyword]) -> Vec<Item> {
    keywords.iter().map(|keyword| Item::keyword(&keyword.key, &keyword.title)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::ItemKind;

    fn parse(text: &str) -> Result<Vec<Keyword>, String> {
        #[derive(Deserialize)]
        struct File {
            keywords: Vec<Keyword>,
        }
        toml::from_str::<File>(text).map(|file| file.keywords).map_err(|error| error.to_string())
    }

    #[test]
    fn a_web_keyword_is_read_from_the_config() {
        let keywords =
            parse("[[keywords]]\nkey = ' gh '\ntitle = 'GitHub'\nurl = 'https://github.com/search?q={query}'").unwrap();
        assert_eq!(keywords, [Keyword::web("gh", "GitHub", "https://github.com/search?q={query}")]);
    }

    #[test]
    fn a_keyword_needs_one_word_and_something_to_do() {
        let url = "url = 'https://a.com/?q={query}'";
        assert!(parse(&format!("[[keywords]]\nkey = 'g g'\ntitle = 'G'\n{url}")).unwrap_err().contains("one word"));
        assert!(parse(&format!("[[keywords]]\nkey = ''\ntitle = 'G'\n{url}")).is_err());
        assert!(
            parse("[[keywords]]\nkey = 'g'\ntitle = 'G'")
                .unwrap_err()
                .contains("needs a url, a scope, a list or a run")
        );
        let both = format!("[[keywords]]\nkey = 'g'\ntitle = 'G'\nscope = 'files'\n{url}");
        assert!(parse(&both).unwrap_err().contains("only one"));
        assert!(parse("[[keywords]]\nkey = 'g'\ntitle = 'G'\nscope = 'music'").is_err());
        assert!(parse("[[keywords]]\nkey = 'g'\ntitle = 'G'\nurl = 'calc.exe'").is_err());
        assert!(parse(&format!("[[keywords]]\nkey = 'g'\ntitle = 'G'\nlink = 'x'\n{url}")).is_err());
    }

    #[test]
    fn a_key_may_be_used_once() {
        assert_eq!(check(&defaults()), Ok(()));
        let twice =
            [Keyword::web("gg", "A", "https://a.com/?q={query}"), Keyword::web("GG", "B", "https://b.com/?q={query}")];
        assert!(check(&twice).unwrap_err().contains("twice"));
    }

    #[test]
    fn a_keyword_is_typed_as_its_key_and_a_space() {
        let keywords = defaults();
        let (keyword, rest) = typed("gg rust egui", &keywords).unwrap();
        assert_eq!((keyword.key.as_str(), rest), ("gg", "rust egui"));
        assert_eq!(typed("YT ", &keywords).map(|(keyword, rest)| (keyword.key.as_str(), rest)), Some(("yt", "")));
        for not_yet in ["gg", "ggg rust", " gg rust", "g g", "zz rust"] {
            assert!(typed(not_yet, &keywords).is_none(), "{not_yet}");
        }
    }

    #[test]
    fn a_list_keyword_needs_a_run_with_a_place_for_the_item() {
        let list = "[[keywords]]\nkey = 's'\ntitle = 'S'\nlist = 'ls'\n";
        let keywords = parse(&format!("{list}run = 'open {{item}}'")).unwrap();
        assert_eq!(keywords, [Keyword::list("s", "S", "ls", "open {item}")]);
        assert!(parse(list).unwrap_err().contains("needs a run"));
        assert!(parse(&format!("{list}run = 'open'")).unwrap_err().contains("{item}"));
        assert!(parse(&format!("{list}run = 'open {{item}}'\nscope = 'apps'")).unwrap_err().contains("only one"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_list_is_what_its_command_prints_without_blank_lines() {
        let list = List { list: "printf 'b\\n\\n  a  \\n'".to_owned(), run: "x {item}".to_owned() };
        assert_eq!(list.lines(), Ok(vec!["b".to_owned(), "a".to_owned()]));
        let partly = List { list: "echo kept; exit 1".to_owned(), run: "x {item}".to_owned() };
        assert_eq!(partly.lines(), Ok(vec!["kept".to_owned()]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_list_that_fails_and_prints_nothing_says_why() {
        let list = List { list: "echo 'no server running' >&2; exit 1".to_owned(), run: "x {item}".to_owned() };
        assert_eq!(list.lines(), Err("echo 'no server running' >&2; exit 1: no server running".to_owned()));
        let silent = List { list: "exit 3".to_owned(), run: "x {item}".to_owned() };
        assert!(silent.lines().unwrap_err().contains("exit status: 3"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_default_projects_are_the_git_repositories_under_projects() {
        let home = tempfile::tempdir().unwrap();
        for folder in ["Projects/app/.git", "Projects/group/lib/.git", "Projects/app/vendor/dep/.git", "Projects/notes"]
        {
            std::fs::create_dir_all(home.path().join(folder)).unwrap();
        }
        let list = List { list: PROJECTS.replace('~', &home.path().to_string_lossy()), run: "x {item}".to_owned() };
        let mut found = list.lines().unwrap();
        found.sort();
        let under = |rest: &str| home.path().join(rest).to_string_lossy().into_owned();
        assert_eq!(found, [under("Projects/app"), under("Projects/group/lib")]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn each_line_is_a_row_whose_command_has_it_quoted() {
        let list = List { list: String::new(), run: "ghostty --working-directory={item} -e nvim".to_owned() };
        let rows = list.items(&["/srv/my app".to_owned(), "main".to_owned()]);
        assert_eq!((rows[0].title.as_str(), rows[0].subtitle.as_str()), ("my app", "/srv"));
        assert_eq!(rows[0].target, "ghostty --working-directory='/srv/my app' -e nvim");
        assert_eq!((rows[1].title.as_str(), rows[1].subtitle.as_str()), ("main", ""));
        assert_eq!(rows[1].target, "ghostty --working-directory=main -e nvim");
        assert_eq!(rows[1].kind, ItemKind::External);
    }

    #[test]
    fn a_hand_keyword_needs_a_place_for_the_typed_text() {
        let hand = "[[keywords]]\nkey = 'spend'\ntitle = 'Expenses'\n";
        let keywords = parse(&format!("{hand}run = 'note {{query}}'")).unwrap();
        assert_eq!(keywords, [Keyword::hand("spend", "Expenses", "note {query}")]);
        assert_eq!(keywords[0].placeholder(), "Type for Expenses, then Enter");
        assert!(parse(&format!("{hand}run = 'note'")).unwrap_err().contains("{query}"));
        assert!(parse(&format!("{hand}run = 'note {{query}}'\nurl = 'https://a.com/?q={{query}}'")).is_err());
    }

    #[test]
    fn a_hint_takes_the_place_of_the_placeholder() {
        let keywords =
            parse("[[keywords]]\nkey = 'spend'\ntitle = 'Expenses'\nrun = 'note {query}'\nhint = ' 12k food lunch '")
                .unwrap();
        assert_eq!(keywords[0].hint.as_deref(), Some("12k food lunch"));
        assert_eq!(keywords[0].placeholder(), "12k food lunch");
        let blank = parse("[[keywords]]\nkey = 'gg'\ntitle = 'G'\nurl = 'https://a.com/?q={query}'\nhint = ' '");
        assert_eq!(blank.unwrap()[0].placeholder(), "Search G");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_typed_is_handed_over_as_one_quoted_word() {
        let hand = Hand { run: "add today {query}".to_owned() };
        assert!(hand.item("Expenses", "  ").is_none());
        let row = hand.item("Expenses", " 12k food it's lunch ").unwrap();
        assert_eq!(
            (row.kind, row.title.as_str(), row.subtitle.as_str()),
            (ItemKind::Hand, "12k food it's lunch", "Expenses")
        );
        assert_eq!(row.target, r"add today '12k food it'\''s lunch'");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn handing_over_brings_back_the_last_line_printed_or_why_it_failed() {
        assert_eq!(hand_over("printf 'Updated\\nTotal: 12,000 IQD\\n\\n'"), Ok("Total: 12,000 IQD".to_owned()));
        assert_eq!(hand_over("true"), Ok("Done".to_owned()));
        assert_eq!(
            hand_over("echo noise; echo 'Not added, unknown category' >&2; exit 1"),
            Err("Not added, unknown category".to_owned())
        );
        assert!(hand_over("exit 4").unwrap_err().contains("exit status: 4"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_hand_command_that_hangs_is_stopped_and_says_so() {
        let started = Instant::now();
        let outcome = hand_over_within("sleep 30", Duration::from_millis(200));
        assert_eq!(outcome, Err("sleep 30 took too long and was stopped".to_owned()));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_command_that_leaves_something_running_in_the_background_is_not_waited_for() {
        let started = Instant::now();
        assert_eq!(hand_over("sleep 30 & echo Sent"), Ok("Sent".to_owned()));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_list_command_that_prints_without_end_is_stopped_at_the_line_limit() {
        let printed = run_for(&mut shell::shell_command("yes"), Duration::from_secs(20), 5).unwrap();
        assert_eq!(printed.out, ["y"; 5]);
        assert_eq!(printed.status, None);
    }

    #[test]
    fn a_scope_keyword_is_read_from_the_config() {
        let keywords = parse("[[keywords]]\nkey = 'app'\ntitle = 'Apps'\nscope = 'apps'").unwrap();
        assert_eq!(keywords, [Keyword::scope("app", "Apps", Scope::Apps)]);
        assert_eq!(keywords[0].placeholder(), "Search Apps");
    }

    #[test]
    fn each_keyword_is_a_row_that_shows_its_key() {
        let rows = items(&defaults());
        assert_eq!(rows[1].kind, ItemKind::Keyword);
        assert_eq!(rows[1].title, "YouTube");
        assert_eq!(rows[1].target, "yt");
        assert_eq!(rows[1].keys, ["yt", "Space"]);
    }
}
