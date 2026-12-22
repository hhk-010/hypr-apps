//! The window: the lists down the side, the chosen list's tasks, and the
//! viewers' status line and key hints along the bottom, drawn with GPUI. It
//! owns all state; the worker thread does every network call and answers
//! through `Reply`, waking the window through a channel it awaits.
//!
//! `e` opens a task's card in place of the list (`card.rs`), and a new task is
//! typed into a line that lists what `#`, `/`, `@` and `+` can name
//! (`entry.rs`). The same window, started with `--add`, is only that line: it
//! adds the task and closes.

use std::collections::HashMap;
use std::ops::Range;
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AnyElement, ClickEvent, Context, Div, FocusHandle, KeyDownEvent, Keystroke, Rgba, ScrollStrategy, Stateful,
    UniformListScrollHandle, Window, div, px, rgb, uniform_list,
};
use viewer::bars::{FOOTER_HEIGHT, PADDING, STATUS_HEIGHT};
use viewer::gpui::{Status, faded, hint_row, note, ring, status_line};
use viewer::keys::{Key, LineOutcome};
use viewer::palette::{ACCENT, BACKGROUND, BAR, EDGE, MUTED, PROBLEM, SELECTED, TEXT};

use crate::board::{Board, Kind, ListKey, due_text};
use crate::card::{Card, Entered, FIELDS, Field};
use crate::changes::Changes;
use crate::config::Config;
use crate::draw::{self, Row};
use crate::entry::{Choosing, Entry, Part};
use crate::footer::{self, Context as Hints};
use crate::instance::Call;
use crate::keys::{Action, Input, Keys, input_of};
use crate::worker::{Reply, Request, Requests, Trouble};
use todoist::{Change, Problem, Task, task_address};

/// A load older than this is redone when the window comes back into focus.
const STALE: Duration = Duration::from_secs(60);
/// Below this width the lists down the side give their room to the tasks.
const SIDEBAR_FROM_WIDTH: f32 = 560.0;
const SIDEBAR_WIDTH: f32 = 220.0;
const LIST_ROW: f32 = 26.0;
const TASK_ROW: f32 = 48.0;
const INDENT: f32 = 20.0;
const ROW_PADDING: f32 = 12.0;
/// Above and below the task list, inside the view.
const LIST_MARGIN: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The lists and their tasks.
    Full,
    /// `--add`: a line for one new task, closed once it is added.
    AddOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Search,
    Password,
}

type TypedLine = viewer::keys::TypedLine<LineKind>;

enum Message {
    Note(String),
    Problem(String),
}

/// What to try again once Bitwarden is unlocked.
enum AfterUnlock {
    Load,
    Add(Entry),
}

/// A task as one row shows it.
#[derive(Clone)]
struct Shown {
    task: Task,
    depth: usize,
    place: String,
    due: Option<(String, bool)>,
    person: String,
}

/// The worker thread's two ends, and its wake-ups.
pub struct Worker {
    pub requests: Requests,
    pub replies: Receiver<Reply>,
    pub woken: async_channel::Receiver<()>,
}

pub struct TaskWindow {
    mode: Mode,
    config: Config,
    /// Read again when the window is shown, if it changed: the running copy
    /// may stay up for days.
    config_file: settings::Watched,
    requests: Requests,
    replies: Receiver<Reply>,
    board: Board,
    selected: Option<ListKey>,
    cursor: usize,
    scroll: UniformListScrollHandle,
    scroll_to_cursor: bool,
    /// The search kept after Enter; the list shows its results until Escape.
    query: String,
    line: Option<TypedLine>,
    /// A new task being typed.
    entry: Option<Entry>,
    /// The task being changed, in place of the list.
    card: Option<Card>,
    keys: Keys,
    loading: bool,
    loaded_at: Option<Instant>,
    /// Why the last load stopped.
    trouble: Option<Trouble>,
    message: Option<Message>,
    /// Ticks and changes to tasks not yet shown back by a load from Todoist.
    changes: Changes,
    /// A change Todoist accepted is still to be shown back by a load, which
    /// waits for the last answer of the run.
    load_owed: bool,
    after_unlock: Option<AfterUnlock>,
    /// `--task`: the task to show selected once it is among the tasks.
    wanted_task: Option<String>,
    rows_on_screen: usize,
    focus: FocusHandle,
}

impl TaskWindow {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        mode: Mode,
        (config, config_problem): (Config, Option<String>),
        board: Board,
        worker: Worker,
        (wanted_task, calls): (Option<String>, Option<async_channel::Receiver<Call>>),
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.read_config_again();
                this.refresh_if_stale(cx);
            }
        })
        .detach();
        let woken = worker.woken;
        cx.spawn_in(window, async move |this, cx| {
            while woken.recv().await.is_ok() {
                if this.update_in(cx, |this, window, cx| this.take_replies(window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        if let Some(calls) = calls {
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(call) = calls.recv().await {
                    if this.update_in(cx, |this, _, cx| this.take_call(call, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        let mut this = Self {
            mode,
            config,
            config_file: settings::Watched::new(crate::paths::config_file()),
            requests: worker.requests,
            replies: worker.replies,
            selected: board.lists.first().map(|list| list.key.clone()),
            board,
            cursor: 0,
            scroll: UniformListScrollHandle::new(),
            scroll_to_cursor: true,
            query: String::new(),
            line: None,
            entry: None,
            card: None,
            keys: Keys::default(),
            loading: false,
            loaded_at: None,
            trouble: None,
            message: config_problem.map(Message::Problem),
            changes: Changes::default(),
            load_owed: false,
            after_unlock: None,
            wanted_task,
            rows_on_screen: 10,
            focus,
        };
        this.go_to_wanted_task();
        match mode {
            Mode::Full => this.load(),
            Mode::AddOnly => {
                this.entry = Some(Entry::default());
                this.send(Request::Lists);
            }
        }
        this
    }

    fn load(&mut self) {
        self.load_owed = false;
        self.loading = true;
        self.send(Request::Load);
    }

    fn send(&self, request: Request) {
        // The worker only stops when the window does.
        let _ = self.requests.send(request);
    }

    // ── Replies ──────────────────────────────────────────────────────────

    fn take_replies(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Ok(reply) = self.replies.try_recv() {
            self.take_reply(reply, window);
        }
        cx.notify();
    }

    fn take_reply(&mut self, reply: Reply, window: &mut Window) {
        match reply {
            Reply::Resources(resources) => {
                self.board.take_resources(resources, &self.config.lists.hidden_projects);
                self.trouble = None;
                let known = self.selected.as_ref().is_some_and(|key| self.board.list(key).is_some());
                if !known {
                    self.selected = self.board.lists.first().map(|list| list.key.clone());
                }
            }
            Reply::Tasks(tasks) => {
                self.board.take_tasks(tasks);
                self.changes.tasks_loaded();
                self.show_pending_changes();
                self.go_to_wanted_task();
            }
            Reply::Filter { id, found } => {
                self.board.take_filter(&id, found);
                self.show_pending_changes();
            }
            Reply::Loaded => {
                self.loading = false;
                self.loaded_at = Some(Instant::now());
                if self.wanted_task.take().is_some() {
                    self.message = Some(Message::Problem("That task isn't in any list shown here".to_owned()));
                }
                if self.card.as_ref().is_some_and(|card| self.board.task(&card.task).is_none()) {
                    self.card = None;
                    self.message = Some(Message::Problem("The task was finished or deleted elsewhere".to_owned()));
                }
            }
            // The names from the last load will do; adding the task says what is wrong.
            Reply::LoadFailed(_) if self.mode == Mode::AddOnly => {}
            Reply::LoadFailed(trouble) => {
                self.loading = false;
                self.unlock_if_locked(&trouble, AfterUnlock::Load);
                self.trouble = Some(trouble);
            }
            Reply::Closed { id, result } => {
                self.changes.closed(&id, result.is_ok());
                match result {
                    Ok(()) => self.load_after_changes(true),
                    Err(trouble) => {
                        self.problem(format!("Couldn't tick the task off: {trouble}"), &trouble);
                        // An earlier change may have left its load to this answer.
                        self.load_after_changes(false);
                    }
                }
            }
            Reply::Changed { id, change, result } => {
                if let Some(task) = self.changes.answered(&id, result.is_ok()) {
                    self.board.set_task(&task);
                }
                if let Err(trouble) = &result {
                    let why = match &change {
                        Change::Due(Some(words)) if is_unreadable(trouble) => {
                            format!("Todoist can't read “{words}” as a date")
                        }
                        _ => format!("Couldn't change the {}: {trouble}", what_changed(&change)),
                    };
                    self.problem(why, trouble);
                }
                // Todoist's own answer, also to undo a change it refused.
                self.load_after_changes(true);
            }
            Reply::Added(Ok(task)) => {
                self.after_unlock = None;
                self.message = Some(Message::Note(self.added_text(&task)));
                match self.mode {
                    Mode::AddOnly => window.remove_window(),
                    Mode::Full => self.load(),
                }
            }
            Reply::Added(Err(trouble)) => {
                let entry = match self.after_unlock.take() {
                    Some(AfterUnlock::Add(entry)) => entry,
                    _ => Entry::default(),
                };
                if trouble.is_locked() {
                    self.unlock_if_locked(&trouble, AfterUnlock::Add(entry));
                } else {
                    let why = match entry.reading(&self.board.names).date {
                        Some(date) if is_unreadable(&trouble) => format!("Todoist can't read “{date}” as a date"),
                        _ => format!("Couldn't add the task: {trouble}"),
                    };
                    self.message = Some(Message::Problem(why));
                    self.entry = Some(entry);
                }
            }
            Reply::Unlocked(Ok(())) => {
                self.message = None;
                match self.after_unlock.take() {
                    Some(AfterUnlock::Add(entry)) => self.add(entry),
                    Some(AfterUnlock::Load) | None => self.load(),
                }
            }
            Reply::Unlocked(Err(trouble)) => {
                self.message = Some(Message::Problem(trouble.to_string()));
                self.line = Some(TypedLine::new(LineKind::Password));
            }
        }
    }

    /// Loads once the last of a run of changes is answered, rather than once
    /// for each: every load is the sync call, every task and every filter.
    /// `wanted` is whether this answer needs one; the load an earlier answer
    /// left to the last is owed even if this one does not.
    fn load_after_changes(&mut self, wanted: bool) {
        self.load_owed |= wanted;
        if self.load_owed && !self.changes.waiting() {
            self.load();
        }
    }

    fn problem(&mut self, text: String, trouble: &Trouble) {
        self.message = Some(Message::Problem(text));
        self.unlock_if_locked(trouble, AfterUnlock::Load);
    }

    /// A locked vault asks for the master password, unless a line is being
    /// typed: replacing it would lose a task half typed. That line's own
    /// Enter, or `r` after it, comes back here.
    fn unlock_if_locked(&mut self, trouble: &Trouble, then: AfterUnlock) {
        if !trouble.is_locked() {
            return;
        }
        match self.line.as_ref().map(|line| line.kind) {
            Some(LineKind::Password) => {}
            None if !self.typing() => {
                self.after_unlock = Some(then);
                self.line = Some(TypedLine::new(LineKind::Password));
            }
            _ => {
                self.message =
                    Some(Message::Problem("Bitwarden is locked: press r after this line to unlock it.".to_owned()))
            }
        }
    }

    /// Whether keys go into words rather than to the list or the card.
    fn typing(&self) -> bool {
        self.line.is_some() || self.entry.is_some() || self.card.as_ref().is_some_and(|card| card.editing.is_some())
    }

    /// Sends the task typed; one with no name stays open.
    fn add(&mut self, entry: Entry) {
        let Some(sending) = entry.sending(&self.board.names) else {
            self.message = Some(Message::Problem("A task needs a name.".to_owned()));
            self.entry = Some(entry);
            return;
        };
        self.message = Some(Message::Note("Adding…".to_owned()));
        self.after_unlock = Some(AfterUnlock::Add(entry));
        self.send(Request::Add(Box::new(sending)));
    }

    /// What was added as Todoist understood it, date and place included.
    fn added_text(&self, task: &Task) -> String {
        let mut parts = vec![format!("Added: {}", task.content)];
        parts.extend(task.due.as_ref().map(|due| self.due_text(due).0));
        parts.push(self.board.place(task, false));
        parts.retain(|part| !part.is_empty());
        parts.join("  ·  ")
    }

    fn due_text(&self, due: &todoist::Due) -> (String, bool) {
        let today = chrono::Local::now().date_naive();
        let tomorrow = today.succ_opt().unwrap_or(today);
        due_text(due, &today.format("%Y-%m-%d").to_string(), &tomorrow.format("%Y-%m-%d").to_string())
    }

    /// Makes `change` on screen at once and sends it.
    fn change(&mut self, task: &Task, change: Change) {
        let changed = self.changes.change(task, &change);
        self.board.set_task(&changed);
        self.send(Request::Change { id: task.id.clone(), change });
    }

    fn show_pending_changes(&mut self) {
        for task in self.changes.pending() {
            self.board.set_task(&task);
        }
    }

    /// The window came back into view: a stale load is redone.
    fn refresh_if_stale(&mut self, cx: &mut Context<Self>) {
        let stale = self.loaded_at.is_none_or(|at| at.elapsed() > STALE);
        if stale && !self.loading && self.mode == Mode::Full && !self.typing() {
            self.load();
            cx.notify();
        }
    }

    // ── What is on screen ────────────────────────────────────────────────

    fn searching(&self) -> Option<&str> {
        match &self.line {
            Some(line) if line.kind == LineKind::Search => Some(&line.text),
            _ => Some(self.query.as_str()).filter(|query| !query.is_empty()),
        }
    }

    /// The rows on screen, or why there are none.
    fn shown(&self) -> Result<Option<Vec<Shown>>, String> {
        let (tasks, in_own_project) = match self.searching() {
            Some(query) => (Some(self.board.search(query)), false),
            None => {
                let Some(list) = self.selected.as_ref().and_then(|key| self.board.list(key)) else { return Ok(None) };
                (self.board.tasks_of(list)?, matches!(list.key.kind, Kind::Inbox | Kind::Project))
            }
        };
        let Some(tasks) = tasks else { return Ok(None) };
        let parents: HashMap<&str, &str> =
            tasks.iter().filter_map(|task| Some((task.id.as_str(), task.parent_id.as_deref()?))).collect();
        let depth = |task: &Task| {
            let mut depth = 0;
            let mut at = task.id.as_str();
            while let Some(parent) = parents.get(at).filter(|_| in_own_project) {
                depth += 1;
                at = parent;
                if depth > 8 {
                    break;
                }
            }
            depth
        };
        Ok(Some(
            tasks
                .into_iter()
                .map(|task| Shown {
                    depth: depth(task),
                    place: self.board.place(task, in_own_project),
                    due: task.due.as_ref().map(|due| self.due_text(due)),
                    person: Field::Person.value(task, &self.board.names, chrono::NaiveDate::default()),
                    task: task.clone(),
                })
                .collect(),
        ))
    }

    fn rows(&self) -> Vec<Shown> {
        self.shown().ok().flatten().unwrap_or_default()
    }

    /// A later start, handed over by `instance`: its window is already shown.
    fn take_call(&mut self, call: Call, cx: &mut Context<Self>) {
        if let Call::Task(id) = call {
            self.wanted_task = Some(id);
            self.go_to_wanted_task();
            // Not among the tasks known yet: the next load may bring it.
            if self.wanted_task.is_some() && !self.loading {
                self.load();
            }
        }
        self.read_config_again();
        self.refresh_if_stale(cx);
        cx.notify();
    }

    /// An edited config applies at once: Bitwarden's item is read where it now
    /// says, the lists are loaded again to hide the projects it now names,
    /// and the status line says it was read.
    fn read_config_again(&mut self) {
        let Some((config, problem)) = self.config_file.read_again(crate::config::load) else { return };
        self.send(Request::Configure {
            bitwarden_port: config.bitwarden.port,
            bitwarden_item: config.bitwarden.item.clone(),
        });
        self.config = config;
        self.loaded_at = None;
        self.message = Some(match problem {
            Some(problem) => Message::Problem(problem),
            None => Message::Note("config.toml read again".to_owned()),
        });
    }

    /// Opens the list of the task `--task` asked for, with the task
    /// selected, once the cache or a load has brought it.
    fn go_to_wanted_task(&mut self) {
        let Some(id) = self.wanted_task.clone() else { return };
        let Some(key) = self.board.list_of_task(&id) else { return };
        self.selected = Some(key);
        self.query.clear();
        self.stop_typing();
        if let Some(index) = self.rows().iter().position(|row| row.task.id == id) {
            self.cursor = index;
            self.scroll_to_cursor = true;
            self.wanted_task = None;
        }
    }

    /// Another list is shown: whatever was open over the last one closes.
    fn stop_typing(&mut self) {
        self.line = None;
        self.entry = None;
        self.card = None;
    }

    fn list_index(&self) -> usize {
        self.selected.as_ref().and_then(|key| self.board.lists.iter().position(|list| &list.key == key)).unwrap_or(0)
    }

    fn select_list(&mut self, index: usize) {
        if let Some(list) = self.board.lists.get(index) {
            self.selected = Some(list.key.clone());
            self.query.clear();
            self.stop_typing();
            self.cursor = 0;
            self.scroll_to_cursor = true;
        }
    }

    // ── Keys ─────────────────────────────────────────────────────────────

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Delete and Ctrl with an arrow mean something only in words.
        if self.line.is_none() && self.edit_words(&event.keystroke) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let Some(input) = input_of(&event.keystroke) else { return };
        cx.stop_propagation();
        let shown = self.rows();
        if self.line.is_none() && self.entry.is_some() {
            self.type_into_entry(input, window, cx);
        } else if self.line.is_none() && self.card.is_some() {
            self.press_in_card(input, cx);
        } else if self.line.is_some() {
            self.type_into_line(input, &shown, window, cx);
        } else {
            let keys: Vec<Key> = match input {
                Input::Key(key) => vec![key],
                // Space is a key of its own, where Shift+Space can be told apart.
                Input::Text(text) => text.chars().filter(|character| *character != ' ').map(Key::Char).collect(),
                Input::Paste => Vec::new(),
            };
            for key in keys {
                if let Some(action) = self.keys.press(key) {
                    self.act(action, &shown, window);
                }
            }
        }
        cx.notify();
    }

    fn type_into_line(&mut self, input: Input, shown: &[Shown], window: &mut Window, cx: &mut Context<Self>) {
        // While searching, the list still moves under the line.
        let searching = self.line.as_ref().is_some_and(|line| line.kind == LineKind::Search);
        if searching {
            match input {
                Input::Key(Key::Ctrl('j' | 'n') | Key::Down) => return self.act(Action::Move(1), shown, window),
                Input::Key(Key::Ctrl('k' | 'p') | Key::Up) => return self.act(Action::Move(-1), shown, window),
                _ => {}
            }
        }
        let Some(line) = &mut self.line else { return };
        let outcome = line.take_input(input, || cx.read_from_clipboard().and_then(|item| item.text()));
        match outcome {
            LineOutcome::Typing => {
                if line.kind == LineKind::Search {
                    self.cursor = 0;
                    self.scroll_to_cursor = true;
                }
            }
            LineOutcome::Cancelled => {
                let line = self.line.take().expect("a line is open");
                match line.kind {
                    LineKind::Search => self.query.clear(),
                    LineKind::Password => self.after_unlock = None,
                }
            }
            LineOutcome::Entered => {
                let line = self.line.take().expect("a line is open");
                match line.kind {
                    LineKind::Search => self.query = line.text,
                    LineKind::Password => {
                        self.message = Some(Message::Note("Unlocking Bitwarden…".to_owned()));
                        self.send(Request::Unlock { password: line.text });
                    }
                }
            }
        }
    }

    /// Gives the words being typed a key only they use; true if it was one.
    fn edit_words(&mut self, stroke: &Keystroke) -> bool {
        if let Some(entry) = &mut self.entry {
            let taken = entry.line.take_stroke(stroke);
            entry.changed();
            return taken;
        }
        let editing = self.card.as_mut().and_then(|card| card.editing.as_mut());
        editing.is_some_and(|editing| editing.line.take_stroke(stroke))
    }

    fn type_into_entry(&mut self, input: Input, window: &mut Window, cx: &mut Context<Self>) {
        let names = &self.board.names;
        let Some(entry) = &mut self.entry else { return };
        if let Some(list) = entry.choosing(names) {
            let last = list.rows.len() - 1;
            let takes = list.rows[entry.row.min(last)].insert.is_some();
            match input {
                Input::Key(Key::Ctrl('j' | 'n') | Key::Down) => return entry.row = (entry.row + 1).min(last),
                Input::Key(Key::Ctrl('k' | 'p') | Key::Up) => return entry.row = entry.row.saturating_sub(1),
                Input::Key(Key::Escape) => return entry.close_list(&list),
                Input::Key(Key::Tab) if takes => return entry.choose(&list, entry.row, names),
                // A name typed whole needs no choosing: Enter adds the task.
                Input::Key(Key::Enter) if takes && !(list.complete && entry.row == 0) => {
                    return entry.choose(&list, entry.row, names);
                }
                _ => {}
            }
        }
        if input == Input::Key(Key::Ctrl('t')) {
            return entry.toggle_date(names);
        }
        let before = entry.line.text().to_owned();
        let outcome = entry.line.take_input(input, || cx.read_from_clipboard().and_then(|item| item.text()));
        if entry.line.text() != before {
            entry.changed();
            // Why the last try failed has been read by now.
            self.message = None;
        }
        match outcome {
            LineOutcome::Typing => {}
            LineOutcome::Cancelled => {
                self.entry = None;
                self.message = None;
                if self.mode == Mode::AddOnly {
                    window.remove_window();
                }
            }
            LineOutcome::Entered => {
                let entry = self.entry.take().expect("a task is being typed");
                if !entry.line.text().trim().is_empty() {
                    self.add(entry);
                } else if self.mode == Mode::AddOnly {
                    self.entry = Some(entry);
                }
            }
        }
    }

    fn choose_in_entry(&mut self, row: usize, _: &mut Window, _: &mut Context<Self>) {
        let names = &self.board.names;
        if let Some(entry) = &mut self.entry
            && let Some(list) = entry.choosing(names)
        {
            entry.choose(&list, row, names);
        }
    }

    fn press_in_card(&mut self, input: Input, cx: &mut Context<Self>) {
        let Some(card) = &mut self.card else { return };
        let Some(task) = self.board.task(&card.task).cloned() else { return self.card = None };
        let rows = card.choices(&task, &self.board.names).len();
        let at = card.at;
        let Some(editing) = &mut card.editing else {
            match input {
                Input::Key(Key::Down | Key::Tab | Key::Ctrl('j' | 'n')) => card.step(1),
                Input::Key(Key::Up | Key::ShiftTab | Key::Ctrl('k' | 'p')) => card.step(-1),
                Input::Key(Key::Enter | Key::Right) => self.edit_field(at),
                Input::Key(Key::Escape | Key::Left) => self.card = None,
                Input::Text(text) => match text.as_str() {
                    "j" => card.step(1),
                    "k" => card.step(-1),
                    "g" => card.at = 0,
                    "G" => card.at = FIELDS.len() - 1,
                    "e" | "i" | "l" => self.edit_field(at),
                    "h" | "q" => self.card = None,
                    "o" => open_address(&task_address(&task.id)),
                    _ => {}
                },
                _ => {}
            }
            return;
        };
        if rows > 0 {
            match input {
                Input::Key(Key::Ctrl('j' | 'n') | Key::Down) => return editing.row = (editing.row + 1).min(rows - 1),
                Input::Key(Key::Ctrl('k' | 'p') | Key::Up) => return editing.row = editing.row.saturating_sub(1),
                _ => {}
            }
        }
        let before = editing.line.text().to_owned();
        let outcome = editing.line.take_input(input, || cx.read_from_clipboard().and_then(|item| item.text()));
        if editing.line.text() != before {
            editing.row = 0;
        }
        match outcome {
            LineOutcome::Typing => {}
            LineOutcome::Cancelled => {
                card.editing = None;
                self.message = None;
            }
            LineOutcome::Entered => self.enter_in_card(None),
        }
    }

    fn edit_field(&mut self, at: usize) {
        let Some(card) = &mut self.card else { return };
        let Some(task) = self.board.task(&card.task) else { return };
        self.message = None;
        card.at = at;
        card.edit(task, &self.board.names);
    }

    /// Enter in the card's open row, or a click on row `clicked` of its list.
    fn enter_in_card(&mut self, clicked: Option<usize>) {
        let Some(card) = &mut self.card else { return };
        let Some(task) = self.board.task(&card.task).cloned() else { return };
        self.message = None;
        match card.enter(&task, &self.board.names, clicked) {
            Entered::Done(change) => {
                card.editing = None;
                if let Some(change) = change {
                    self.change(&task, change);
                }
            }
            Entered::More(change) => {
                if let Some(editing) = &mut card.editing {
                    // Back to every label, on the row it was on if none was typed.
                    let typed = !editing.line.text().is_empty();
                    editing.row = clicked.unwrap_or(if typed { 0 } else { editing.row });
                    editing.line = Default::default();
                }
                self.change(&task, change);
            }
            Entered::Refused(why) => self.message = Some(Message::Problem(format!("{why}."))),
        }
    }

    fn choose_in_card(&mut self, row: usize, _: &mut Window, _: &mut Context<Self>) {
        self.enter_in_card(Some(row));
    }

    fn act(&mut self, action: Action, shown: &[Shown], window: &mut Window) {
        let last = shown.len().saturating_sub(1);
        let move_to = |this: &mut Self, index: usize| {
            this.cursor = index.min(last);
            this.scroll_to_cursor = true;
        };
        let selected = shown.get(self.cursor).map(|row| &row.task);
        match action {
            Action::Move(step) => move_to(self, self.cursor.saturating_add_signed(step as isize)),
            Action::HalfPage(direction) => {
                let step = (self.rows_on_screen / 2).max(1) as isize * direction as isize;
                move_to(self, self.cursor.saturating_add_signed(step));
            }
            Action::First => move_to(self, 0),
            Action::Last => move_to(self, last),
            Action::Lists(step) => {
                let count = self.board.lists.len().max(1) as isize;
                self.select_list((self.list_index() as isize + step as isize).rem_euclid(count) as usize);
            }
            Action::GoToList(number) => self.select_list(number - 1),
            Action::Search => self.open_line(TypedLine { kind: LineKind::Search, text: self.query.clone() }),
            Action::Add => {
                self.message = None;
                self.entry = Some(Entry::default());
            }
            Action::Edit => {
                if let Some(task) = selected {
                    self.message = None;
                    self.card = Some(Card::new(&task.id));
                }
            }
            Action::Done => {
                if let Some(task) = selected
                    && self.changes.tick(&task.id)
                {
                    self.send(Request::Close { id: task.id.clone() });
                }
            }
            Action::ToggleLabel(number) => {
                if let (Some(task), Some(label)) = (selected, self.board.labels.get(number - 1)) {
                    let mut labels = task.labels.clone();
                    match labels.iter().position(|has| has == label) {
                        Some(at) => _ = labels.remove(at),
                        None => labels.push(label.clone()),
                    }
                    self.change(task, Change::Labels(labels));
                }
            }
            Action::Open => {
                if let Some(task) = selected {
                    open_address(&task_address(&task.id));
                }
            }
            Action::Refresh => {
                if !self.loading {
                    self.load();
                }
            }
            Action::Quit => window.remove_window(),
            Action::Clear => {
                self.query.clear();
                self.message = None;
            }
        }
    }

    /// A line opened by a key starts afresh, without an older line's problem.
    fn open_line(&mut self, line: TypedLine) {
        self.message = None;
        self.line = Some(line);
    }

    // ── Drawing ──────────────────────────────────────────────────────────

    fn lists(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut column = div()
            .id("lists")
            .flex_none()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .px(px(6.0))
            .py(px(8.0))
            .bg(rgb(BAR))
            .border_r_1()
            .border_color(rgb(EDGE));
        let mut last_kind = None;
        let active = self.searching().is_none().then_some(self.selected.as_ref()).flatten();
        for (index, list) in self.board.lists.iter().enumerate() {
            let heading = match list.key.kind {
                Kind::Project => "Projects",
                Kind::Label => "Labels",
                Kind::Filter => "Filters",
                Kind::Inbox => "",
            };
            if !heading.is_empty() && last_kind != Some(list.key.kind) {
                column = column.child(
                    div()
                        .flex_none()
                        .h(px(18.0))
                        .mt(px(10.0))
                        .pl(px(8.0))
                        .flex()
                        .items_center()
                        .text_size(px(11.0))
                        .text_color(rgb(MUTED))
                        .child(heading),
                );
            }
            last_kind = Some(list.key.kind);
            let is_active = active == Some(&list.key);
            let colour = list.colour.map_or(rgb(ACCENT), colour_of);
            let mark = match list.key.kind {
                Kind::Label => div().text_size(px(13.0)).text_color(colour).child("@"),
                Kind::Filter => ring(div().size(px(9.0)).rounded_full(), colour),
                _ => div().size(px(8.0)).rounded_full().bg(colour),
            };
            let count = match self.board.count_of(list, |task| !self.changes.is_ticked(&task.id)) {
                Ok(Some(count)) => count.to_string(),
                Ok(None) => "…".to_owned(),
                Err(_) => "!".to_owned(),
            };
            let number = if index < 9 { (index + 1).to_string() } else { String::new() };
            let name_colour = if is_active { rgb(TEXT) } else { faded(TEXT, 0.85) };
            column = column.child(
                div()
                    .id(("list", index))
                    .flex_none()
                    .h(px(LIST_ROW))
                    .flex()
                    .items_center()
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .when(is_active, |row| row.bg(rgb(SELECTED)))
                    .when(!is_active, |row| row.hover(|style| style.bg(faded(SELECTED, 0.5))))
                    .child(div().flex_none().w(px(12.0)).text_size(px(11.0)).text_color(rgb(MUTED)).child(number))
                    .child(div().flex_none().w(px(16.0)).flex().justify_center().child(mark))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .ml(px(6.0))
                            .truncate()
                            .text_size(px(13.5))
                            .text_color(name_colour)
                            .child(list.name.clone()),
                    )
                    .child(div().flex_none().ml(px(8.0)).text_size(px(12.0)).text_color(rgb(MUTED)).child(count))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.select_list(index);
                        cx.notify();
                    })),
            );
        }
        column
    }

    fn tasks(&self, count: usize, cx: &mut Context<Self>) -> impl IntoElement {
        uniform_list(
            "tasks",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| {
                let rows = this.rows();
                range.filter_map(|index| Some(this.task_row(index, rows.get(index)?, cx))).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .px(px(8.0))
        .py(px(LIST_MARGIN))
    }

    /// One task: the circle that ticks it off, its title, and under them when
    /// it is due, its labels and where it is.
    fn task_row(&self, index: usize, row: &Shown, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = index == self.cursor;
        let done = self.changes.is_ticked(&row.task.id);
        let colour = rgb(priority_colour(row.task.priority));
        let circle = ring(div().id(("tick", index)).flex_none().size(px(15.0)).rounded_full(), colour)
            .when(done, |circle| circle.bg(colour))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.cursor = index;
                let shown = this.rows();
                this.act(Action::Done, &shown, window);
                cx.notify();
            }));
        let mut second = div().flex().flex_row().items_center().gap(px(12.0)).pl(px(26.0)).overflow_hidden();
        if let Some((due, overdue)) = &row.due {
            let colour = if *overdue { PROBLEM } else { ACCENT };
            second = second.child(div().flex_none().text_color(rgb(colour)).child(due.clone()));
        }
        for label in &row.task.labels {
            let colour =
                self.board.list(&ListKey { kind: Kind::Label, id: label.clone() }).and_then(|list| list.colour);
            second = second.child(
                div()
                    .flex_none()
                    .px(px(5.0))
                    .rounded(px(4.0))
                    .bg(rgb(EDGE))
                    .text_color(colour.map_or(rgb(MUTED), colour_of))
                    .child(format!("@{label}")),
            );
        }
        if !row.person.is_empty() {
            let colour = draw::part_colour(Part::Person);
            second = second.child(div().flex_none().text_color(rgb(colour)).child(format!("+{}", row.person)));
        }
        if !row.place.is_empty() {
            second = second.child(div().flex_1().min_w_0().truncate().text_color(rgb(MUTED)).child(row.place.clone()));
        }
        div()
            .id(("task", index))
            .h(px(TASK_ROW))
            .w_full()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(3.0))
            .pl(px(ROW_PADDING + row.depth as f32 * INDENT))
            .pr(px(ROW_PADDING))
            .rounded(px(6.0))
            .when(selected, |task| task.bg(rgb(SELECTED)))
            .when(!selected, |task| task.hover(|style| style.bg(faded(SELECTED, 0.5))))
            .when(done, |task| task.opacity(0.4))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(11.0))
                    .child(circle)
                    .child(div().flex_1().min_w_0().truncate().text_size(px(14.5)).child(row.task.content.clone())),
            )
            .child(second.text_size(px(11.5)))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.cursor = index;
                if event.click_count() >= 2
                    && let Some(row) = this.rows().get(index)
                {
                    open_address(&task_address(&row.task.id));
                }
                cx.notify();
            }))
    }

    /// What the add window's line understands, while no list covers it.
    fn help(&self) -> Div {
        let rows = [
            ("tomorrow 5pm", "when it is due, in words", Part::Date),
            ("#", "a project, or one of its sections", Part::Project),
            ("/", "a section of that project", Part::Section),
            ("@", "a label", Part::Label),
            ("+", "a person in a shared project", Part::Person),
            ("p1", "to p4, the priority", Part::Priority(4)),
            ("//", "a description, up to the end", Part::Description),
        ];
        let rows = rows.map(|(sign, means, part)| {
            div()
                .flex()
                .flex_row()
                .gap(px(14.0))
                .child(div().w(px(110.0)).flex().justify_end().text_color(rgb(draw::part_colour(part))).child(sign))
                .child(div().text_color(rgb(MUTED)).child(means))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(6.0))
            .pl(px(60.0))
            .text_size(px(13.0))
            .children(rows)
    }

    /// The task's parts, a row for each, the open one with its list under it.
    fn card(&self, card: &Card, task: &Task, wide: bool, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        const TITLES: f32 = 96.0;
        let today = chrono::Local::now().date_naive();
        let side = if wide { SIDEBAR_WIDTH } else { 0.0 };
        let room = window.viewport_size().width.as_f32() - side - TITLES - 72.0;
        let mut rows = div().id("card").size_full().overflow_y_scroll().flex().flex_col().p(px(12.0)).gap(px(2.0));
        for (at, field) in FIELDS.into_iter().enumerate() {
            let selected = at == card.at;
            let editing = card.editing.as_ref().filter(|_| selected);
            let value = field.value(task, &self.board.names, today);
            let value = match editing {
                Some(editing) => {
                    // A date is coloured once it reads as one; Todoist takes others too.
                    let text = editing.line.text();
                    let date = (field == Field::Date).then(|| crate::dates::find(text, |_| false)).flatten();
                    let parts: Vec<_> = date.into_iter().map(|range| (range, Part::Date)).collect();
                    draw::typed_line(text, editing.line.cursor(), &parts, 14.5, room, window)
                }
                None => {
                    let (text, colour) = if value.is_empty() { ("—".to_owned(), MUTED) } else { (value, TEXT) };
                    div().flex_1().min_w_0().max_h(px(120.0)).overflow_hidden().text_color(rgb(colour)).child(text)
                }
            };
            rows = rows.child(
                div()
                    .id(("field", at))
                    .flex_none()
                    .min_h(px(34.0))
                    .flex()
                    .flex_row()
                    .gap(px(12.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .rounded(px(6.0))
                    .text_size(px(14.5))
                    .when(selected, |row| row.bg(rgb(SELECTED)))
                    .when(!selected, |row| row.hover(|style| style.bg(faded(SELECTED, 0.5))))
                    .child(div().flex_none().w(px(TITLES)).text_color(rgb(MUTED)).child(field.title()))
                    .child(value)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let open = this.card.as_ref().is_some_and(|card| card.at == at && card.editing.is_some());
                        if !open {
                            this.edit_field(at);
                        }
                        cx.notify();
                    })),
            );
            if let Some(editing) = editing {
                let choices = card.choices(task, &self.board.names);
                if !choices.is_empty() {
                    let choices = choices.into_iter().map(|choice| Row {
                        takes: choice.change.is_some(),
                        name: choice.name,
                        detail: choice.detail,
                        colour: choice.colour,
                        indented: choice.indented,
                        has: choice.has,
                    });
                    let list = draw::list(choices.collect(), editing.row, Self::choose_in_card, cx);
                    rows = rows.child(div().flex_none().pl(px(TITLES + 16.0)).pr(px(12.0)).child(list));
                }
            }
        }
        rows
    }

    /// The new task's line, in the status line's place.
    fn entry_line(&self, entry: &Entry, window: &mut Window) -> Div {
        let (before, colour) = match &self.message {
            Some(Message::Problem(problem)) => (problem.clone(), PROBLEM),
            _ => ("New task:".to_owned(), MUTED),
        };
        let run = window.text_style().to_run(before.len());
        let taken = window.text_system().shape_line(before.clone().into(), px(13.5), &[run], None).width.as_f32();
        let room = window.viewport_size().width.as_f32() - 2.0 * PADDING - taken - 8.0;
        let parts = entry.reading(&self.board.names).parts;
        div()
            .flex_none()
            .h(px(STATUS_HEIGHT))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(PADDING))
            .bg(rgb(BAR))
            .child(div().flex_none().text_size(px(13.5)).text_color(rgb(colour)).child(before))
            .child(draw::typed_line(entry.line.text(), entry.line.cursor(), &parts, 14.0, room, window))
    }

    /// The list open over the new task's line.
    fn entry_list(&self, entry: &Entry, list: Choosing, cx: &mut Context<Self>) -> Div {
        let row = entry.row.min(list.rows.len() - 1);
        let rows = list.rows.into_iter().map(|choice| Row {
            takes: choice.insert.is_some(),
            name: choice.name,
            detail: choice.detail,
            colour: choice.colour,
            indented: choice.indented,
            has: false,
        });
        div()
            .absolute()
            .left(px(8.0))
            .bottom(px(6.0))
            .w(px(420.0))
            .max_w(gpui::relative(0.97))
            .occlude()
            .child(draw::list(rows.collect(), row, Self::choose_in_entry, cx))
    }

    fn status(&self, shown: Option<&[Shown]>) -> Status {
        let right = match shown {
            Some(rows) if !rows.is_empty() => format!("{} / {}", (self.cursor + 1).min(rows.len()), rows.len()),
            _ => String::new(),
        };
        let right = if self.loading { format!("{right}  syncing…") } else { right };
        if let Some(line) = &self.line {
            // A failed add or a wrong password reopens the line; say why in front of it.
            let problem = match &self.message {
                Some(Message::Problem(problem)) => Some(problem),
                _ => None,
            };
            let left = match line.kind {
                LineKind::Search => format!("/{}", line.text),
                LineKind::Password => {
                    let again = match problem {
                        Some(problem) => format!("{problem} Try again: "),
                        None => "Bitwarden master password: ".to_owned(),
                    };
                    format!("{again}{}", "•".repeat(line.text.chars().count()))
                }
            };
            return Status { left, colour: TEXT, typing: true, right };
        }
        if let Some(message) = &self.message {
            let (left, colour) = match message {
                Message::Note(text) => (text.clone(), TEXT),
                Message::Problem(text) => (text.clone(), PROBLEM),
            };
            return Status { left, colour, typing: false, right };
        }
        if let Some(task) = self.card.as_ref().and_then(|card| self.board.task(&card.task)) {
            return Status {
                left: format!("Editing: {}", task.content),
                colour: MUTED,
                typing: false,
                right: String::new(),
            };
        }
        if self.keys.waiting() == "t" {
            let labels: Vec<String> =
                self.board.labels.iter().take(9).enumerate().map(|(at, name)| format!("{} {name}", at + 1)).collect();
            return Status { left: format!("Label: {}", labels.join("   ")), colour: ACCENT, typing: false, right };
        }
        // Why what is on screen may be out of date, until the next load works.
        // With nothing on screen the middle of the window says it already.
        if let Some(trouble) = &self.trouble
            && self.keys.waiting().is_empty()
            && !self.board.lists.is_empty()
        {
            return Status { left: trouble.to_string(), colour: PROBLEM, typing: false, right };
        }
        let left = match self.searching() {
            Some(query) => format!("Search: {query}"),
            None => self
                .selected
                .as_ref()
                .and_then(|key| self.board.list(key))
                .map(|list| list.name.clone())
                .unwrap_or_default(),
        };
        let left = format!("{left}{}", self.keys.waiting());
        Status { left, colour: MUTED, typing: false, right }
    }

    fn hints(&self, has_rows: bool) -> Hints {
        if self.line.is_none() {
            if let Some(entry) = &self.entry {
                return if entry.choosing(&self.board.names).is_some() { Hints::Choosing } else { Hints::Adding };
            }
            if let Some(card) = &self.card {
                return match (&card.editing, card.field()) {
                    (None, _) => Hints::Card,
                    (Some(_), Field::Name) => Hints::Changing,
                    (Some(_), Field::Description) => Hints::Describing,
                    (Some(_), Field::Labels) => Hints::Labelling,
                    (Some(_), _) => Hints::ChoosingInCard,
                };
            }
        }
        match self.line.as_ref().map(|line| line.kind) {
            Some(LineKind::Search) => Hints::Searching,
            Some(LineKind::Password) => Hints::Unlocking,
            None if has_rows => Hints::Tasks,
            None => Hints::Empty,
        }
    }

    /// The middle of the window, under which the bars sit.
    fn view(
        &self,
        shown: &Result<Option<Vec<Shown>>, String>,
        wide: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.mode == Mode::AddOnly {
            return self.help().into_any_element();
        }
        if self.board.lists.is_empty() {
            let (text, colour) = match (&self.trouble, self.loading) {
                (Some(trouble), _) if trouble.is_locked() => {
                    ("Bitwarden is locked: type its master password below to read the Todoist token.".to_owned(), TEXT)
                }
                (Some(trouble), _) => (trouble.to_string(), PROBLEM),
                (None, true) => ("Loading…".to_owned(), MUTED),
                (None, false) => ("No projects, labels or filters".to_owned(), MUTED),
            };
            return note(text, colour);
        }
        let open = self.card.as_ref().and_then(|card| Some((card, self.board.task(&card.task)?)));
        let tasks = match shown {
            _ if open.is_some() => {
                let (card, task) = open.expect("just checked");
                self.card(card, task, wide, window, cx).into_any_element()
            }
            Ok(Some(rows)) if !rows.is_empty() => self.tasks(rows.len(), cx).into_any_element(),
            Ok(Some(_)) if self.searching().is_some() => note("No tasks found", MUTED),
            Ok(Some(_)) => note("No tasks", MUTED),
            Ok(None) => note("Loading…", MUTED),
            Err(problem) => note(problem.clone(), PROBLEM),
        };
        div()
            .size_full()
            .flex()
            .flex_row()
            .when(wide, |view| view.child(self.lists(cx)))
            .child(div().flex_1().min_w_0().h_full().child(tasks))
            .into_any_element()
    }
}

impl Render for TaskWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.shown();
        let rows = shown.as_ref().ok().and_then(|rows| rows.as_deref());
        if let Some(rows) = rows {
            self.cursor = self.cursor.min(rows.len().saturating_sub(1));
        }
        let size = window.viewport_size();
        let view_height = size.height.as_f32() - STATUS_HEIGHT - FOOTER_HEIGHT - 2.0 * LIST_MARGIN;
        self.rows_on_screen = (view_height / TASK_ROW).floor().max(1.0) as usize;
        if self.scroll_to_cursor {
            self.scroll.scroll_to_item(self.cursor, ScrollStrategy::Nearest);
            self.scroll_to_cursor = false;
        }
        let status = self.status(rows);
        let hints = footer::hints(self.hints(rows.is_some_and(|rows| !rows.is_empty())));
        let view = self.view(&shown, size.width.as_f32() >= SIDEBAR_FROM_WIDTH, window, cx);
        // The password's line comes before a new task's, which waits under it.
        let entry = self.entry.as_ref().filter(|_| self.line.is_none());
        let list = entry.and_then(|entry| Some(self.entry_list(entry, entry.choosing(&self.board.names)?, cx)));
        let line = match entry {
            Some(entry) => self.entry_line(entry, window),
            None => status_line(status),
        };
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .child(div().relative().flex_1().min_h_0().child(view).children(list))
            .child(line)
            .child(hint_row(&hints, window))
    }
}

pub fn colour_of([red, green, blue]: [u8; 3]) -> Rgba {
    rgb(u32::from_be_bytes([0, red, green, blue]))
}

/// Todoist's priority colours: p1 red, p2 orange, p3 blue, none grey.
pub fn priority_colour(priority: u8) -> u32 {
    match priority {
        4 => 0xd1453b,
        3 => 0xeb8909,
        2 => 0x246fe0,
        _ => MUTED,
    }
}

/// Todoist turned down what it was sent, rather than the token or the task.
fn is_unreadable(trouble: &Trouble) -> bool {
    *trouble == Trouble::Todoist(Problem::Status(400))
}

fn what_changed(change: &Change) -> &'static str {
    match change {
        Change::Content(_) => "name",
        Change::Description(_) => "description",
        Change::Labels(_) => "labels",
        Change::Priority(_) => "priority",
        Change::Due(_) => "date",
        Change::Assignee(_) => "person",
        Change::Place { .. } => "project",
    }
}

/// Opens a web address in the default browser, or in the Todoist app where it
/// claims Todoist's addresses.
fn open_address(address: &str) {
    let mut command = Command::new("xdg-open");
    command.arg(address);
    // Nothing to do if no browser starts; the task is still in Todoist.
    let _ = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}
