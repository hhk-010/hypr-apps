//! The window: the lists down the side, the chosen list's tasks, and the
//! viewers' status line and key hints along the bottom. It owns all state;
//! the worker thread does every network call and answers through `Reply`.
//!
//! The same window, started with `--add`, is only a line to type a new task
//! into: it adds the task and closes.

use std::collections::{HashMap, HashSet};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align2, Color32, Context, CornerRadius, Event, FontId, Galley, Rect, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, ViewportCommand, pos2, vec2,
};
use viewer::bars::{self, ACCENT, Areas, BACKGROUND, EDGE, MUTED, PROBLEM, SELECTED, Status, TEXT};
use viewer::keys::{Key, LineOutcome, key_from, keys_in};

use crate::board::{Board, Kind, ListKey, due_text};
use crate::config::Config;
use crate::footer::{self, Context as Hints};
use crate::keys::{Action, Keys};
use crate::todoist::{Task, task_address};
use crate::worker::{Reply, Request, Trouble};

/// A load older than this is redone when the window comes back into focus.
const STALE: Duration = Duration::from_secs(60);
/// Below this width the lists down the side give their room to the tasks.
const SIDEBAR_FROM_WIDTH: f32 = 560.0;
const SIDEBAR_WIDTH: f32 = 220.0;
const LIST_ROW: f32 = 26.0;
const TASK_ROW: f32 = 48.0;
const INDENT: f32 = 20.0;
const PADDING: f32 = 12.0;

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
    Add,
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
    Add(String),
}

/// A task as one row shows it.
struct Shown {
    task: Task,
    depth: usize,
    place: String,
    due: Option<(String, bool)>,
}

pub struct App {
    mode: Mode,
    config: Config,
    requests: Sender<Request>,
    replies: Receiver<Reply>,
    board: Board,
    selected: Option<ListKey>,
    cursor: usize,
    scroll_to_cursor: bool,
    /// The search kept after Enter; the list shows its results until Escape.
    query: String,
    line: Option<TypedLine>,
    keys: Keys,
    loading: bool,
    loaded_at: Option<Instant>,
    /// Why the last load stopped.
    trouble: Option<Trouble>,
    message: Option<Message>,
    /// Ticked off here, and not yet gone in a load from Todoist.
    done: HashSet<String>,
    /// A task's labels before a change Todoist has not answered yet, to put
    /// back if it refuses.
    labels_before: HashMap<String, Vec<String>>,
    after_unlock: Option<AfterUnlock>,
    focused: bool,
    rows_on_screen: usize,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        mode: Mode,
        config: Config,
        config_problem: Option<String>,
        board: Board,
        (requests, replies): (Sender<Request>, Receiver<Reply>),
    ) -> Self {
        // Ctrl with + and - would scale the whole interface.
        cc.egui_ctx.options_mut(|options| options.zoom_with_keyboard = false);
        let mut app = Self {
            mode,
            config,
            requests,
            replies,
            selected: board.lists.first().map(|list| list.key.clone()),
            board,
            cursor: 0,
            scroll_to_cursor: true,
            query: String::new(),
            line: None,
            keys: Keys::default(),
            loading: false,
            loaded_at: None,
            trouble: None,
            message: config_problem.map(Message::Problem),
            done: HashSet::new(),
            labels_before: HashMap::new(),
            after_unlock: None,
            focused: true,
            rows_on_screen: 10,
        };
        match mode {
            Mode::Full => app.load(),
            Mode::AddOnly => app.line = Some(TypedLine::new(LineKind::Add)),
        }
        app
    }

    fn load(&mut self) {
        self.loading = true;
        self.send(Request::Load);
    }

    fn send(&self, request: Request) {
        // The worker only stops when the window does.
        let _ = self.requests.send(request);
    }

    // ── Replies ──────────────────────────────────────────────────────────

    fn take_replies(&mut self, ctx: &Context) {
        while let Ok(reply) = self.replies.try_recv() {
            self.take_reply(reply, ctx);
        }
    }

    fn take_reply(&mut self, reply: Reply, ctx: &Context) {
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
                self.done.clear();
            }
            Reply::Filter { id, found } => self.board.take_filter(&id, found),
            Reply::Loaded => {
                self.loading = false;
                self.loaded_at = Some(Instant::now());
            }
            Reply::LoadFailed(trouble) => {
                self.loading = false;
                self.unlock_if_locked(&trouble, AfterUnlock::Load);
                self.trouble = Some(trouble);
            }
            Reply::Closed { id, result } => match result {
                Ok(()) => self.load(),
                Err(trouble) => {
                    self.done.remove(&id);
                    self.problem(format!("Couldn't tick the task off: {trouble}"), &trouble);
                }
            },
            Reply::Labelled { id, result } => {
                let before = self.labels_before.remove(&id);
                if let Err(trouble) = &result {
                    if let Some(before) = before {
                        self.board.set_labels(&id, &before);
                    }
                    self.problem(format!("Couldn't change the labels: {trouble}"), trouble);
                }
                // Todoist's own answer, also to undo a change it refused.
                self.load();
            }
            Reply::Added(Ok(task)) => {
                self.after_unlock = None;
                self.message = Some(Message::Note(format!("Added: {}", task.content)));
                match self.mode {
                    Mode::AddOnly => ctx.send_viewport_cmd(ViewportCommand::Close),
                    Mode::Full => self.load(),
                }
            }
            Reply::Added(Err(trouble)) => {
                let text = match self.after_unlock.take() {
                    Some(AfterUnlock::Add(text)) => text,
                    _ => String::new(),
                };
                if trouble.is_locked() {
                    self.unlock_if_locked(&trouble, AfterUnlock::Add(text));
                } else {
                    self.message = Some(Message::Problem(format!("Couldn't add the task: {trouble}")));
                    self.line = Some(TypedLine { kind: LineKind::Add, text });
                }
            }
            Reply::Unlocked(Ok(())) => {
                self.message = None;
                match self.after_unlock.take() {
                    Some(AfterUnlock::Add(text)) => self.add(text),
                    Some(AfterUnlock::Load) | None => self.load(),
                }
            }
            Reply::Unlocked(Err(trouble)) => {
                self.message = Some(Message::Problem(trouble.to_string()));
                self.line = Some(TypedLine::new(LineKind::Password));
            }
        }
    }

    fn problem(&mut self, text: String, trouble: &Trouble) {
        self.message = Some(Message::Problem(text));
        self.unlock_if_locked(trouble, AfterUnlock::Load);
    }

    /// A locked vault asks for the master password, unless a line is being typed.
    fn unlock_if_locked(&mut self, trouble: &Trouble, then: AfterUnlock) {
        if trouble.is_locked() && self.line.as_ref().is_none_or(|line| line.kind != LineKind::Password) {
            self.after_unlock = Some(then);
            self.line = Some(TypedLine::new(LineKind::Password));
        }
    }

    fn add(&mut self, text: String) {
        self.message = Some(Message::Note("Adding…".to_owned()));
        self.after_unlock = Some(AfterUnlock::Add(text.clone()));
        self.send(Request::Add { text });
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
        let today = chrono::Local::now().date_naive();
        let tomorrow = today.succ_opt().unwrap_or(today);
        let (today, tomorrow) = (today.format("%Y-%m-%d").to_string(), tomorrow.format("%Y-%m-%d").to_string());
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
                    due: task.due.as_ref().map(|due| due_text(due, &today, &tomorrow)),
                    task: task.clone(),
                })
                .collect(),
        ))
    }

    fn list_index(&self) -> usize {
        self.selected.as_ref().and_then(|key| self.board.lists.iter().position(|list| &list.key == key)).unwrap_or(0)
    }

    fn select_list(&mut self, index: usize) {
        if let Some(list) = self.board.lists.get(index) {
            self.selected = Some(list.key.clone());
            self.query.clear();
            self.line = None;
            self.cursor = 0;
            self.scroll_to_cursor = true;
        }
    }

    // ── Keys ─────────────────────────────────────────────────────────────

    fn read_keys(&mut self, ctx: &Context, shown: &[Shown]) {
        let events = ctx.input(|input| input.events.clone());
        for event in &events {
            if self.line.is_some() {
                self.type_into_line(event, ctx, shown);
                continue;
            }
            for key in keys_in(event) {
                if let Some(action) = self.keys.press(key) {
                    self.act(action, ctx, shown);
                }
            }
        }
    }

    fn type_into_line(&mut self, event: &Event, ctx: &Context, shown: &[Shown]) {
        let Some(line) = &mut self.line else { return };
        // While searching, the list still moves under the line.
        if line.kind == LineKind::Search
            && let Event::Key { key, pressed: true, modifiers, .. } = event
            && let Some(Key::Ctrl(letter @ ('j' | 'k' | 'n' | 'p'))) = key_from(*key, *modifiers)
        {
            let step = if matches!(letter, 'j' | 'n') { 1 } else { -1 };
            return self.act(Action::Move(step), ctx, shown);
        }
        match line.take(event) {
            LineOutcome::Typing => {
                if line.kind == LineKind::Search {
                    self.cursor = 0;
                }
            }
            LineOutcome::Cancelled => {
                let line = self.line.take().expect("a line is open");
                match line.kind {
                    LineKind::Search => self.query.clear(),
                    LineKind::Add if self.mode == Mode::AddOnly => ctx.send_viewport_cmd(ViewportCommand::Close),
                    LineKind::Add => {}
                    LineKind::Password => self.after_unlock = None,
                }
            }
            LineOutcome::Entered => {
                let line = self.line.take().expect("a line is open");
                match line.kind {
                    LineKind::Search => self.query = line.text,
                    LineKind::Add if line.text.trim().is_empty() => {}
                    LineKind::Add => self.add(line.text),
                    LineKind::Password => {
                        self.message = Some(Message::Note("Unlocking Bitwarden…".to_owned()));
                        self.send(Request::Unlock { password: line.text });
                    }
                }
            }
        }
    }

    fn act(&mut self, action: Action, ctx: &Context, shown: &[Shown]) {
        let last = shown.len().saturating_sub(1);
        let move_to = |app: &mut Self, index: usize| {
            app.cursor = index.min(last);
            app.scroll_to_cursor = true;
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
            Action::Search => self.line = Some(TypedLine { kind: LineKind::Search, text: self.query.clone() }),
            Action::Add => self.line = Some(TypedLine::new(LineKind::Add)),
            Action::Done => {
                if let Some(task) = selected
                    && self.done.insert(task.id.clone())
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
                    let id = task.id.clone();
                    self.labels_before.entry(id.clone()).or_insert_with(|| task.labels.clone());
                    self.board.set_labels(&id, &labels);
                    self.send(Request::SetLabels { id, labels });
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
            Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Action::Clear => {
                self.query.clear();
                self.message = None;
            }
        }
    }

    // ── Drawing ──────────────────────────────────────────────────────────

    fn paint_lists(&mut self, ui: &mut Ui, area: Rect) {
        ui.painter().rect_filled(area, 0.0, bars::BAR);
        ui.painter().vline(area.right(), area.y_range(), Stroke::new(1.0, EDGE));
        let mut child = ui.new_child(UiBuilder::new().max_rect(area.shrink2(vec2(6.0, 8.0))));
        let mut clicked = None;
        ScrollArea::vertical().id_salt("lists").auto_shrink(false).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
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
                    ui.add_space(10.0);
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                    ui.painter().text(
                        rect.left_center() + vec2(8.0, 0.0),
                        Align2::LEFT_CENTER,
                        heading,
                        FontId::proportional(11.0),
                        MUTED,
                    );
                }
                last_kind = Some(list.key.kind);
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), LIST_ROW), Sense::click());
                let is_active = active == Some(&list.key);
                if is_active {
                    ui.painter().rect_filled(rect, CornerRadius::same(6), SELECTED);
                } else if response.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(6), SELECTED.gamma_multiply(0.5));
                }
                let painter = ui.painter();
                if index < 9 {
                    let number = (index + 1).to_string();
                    painter.text(
                        rect.left_center() + vec2(8.0, 0.0),
                        Align2::LEFT_CENTER,
                        number,
                        FontId::proportional(11.0),
                        MUTED,
                    );
                }
                let colour = list.colour.map_or(ACCENT, |[r, g, b]| Color32::from_rgb(r, g, b));
                let mark = rect.left_center() + vec2(28.0, 0.0);
                match list.key.kind {
                    Kind::Label => {
                        _ = painter.text(mark, Align2::CENTER_CENTER, "@", FontId::proportional(13.0), colour)
                    }
                    Kind::Filter => _ = painter.circle_stroke(mark, 4.0, Stroke::new(1.5, colour)),
                    _ => _ = painter.circle_filled(mark, 4.0, colour),
                }
                let count = match self.board.tasks_of(list) {
                    Ok(Some(tasks)) => tasks.iter().filter(|task| !self.done.contains(&task.id)).count().to_string(),
                    Ok(None) => "…".to_owned(),
                    Err(_) => "!".to_owned(),
                };
                let count = painter.text(
                    rect.right_center() - vec2(8.0, 0.0),
                    Align2::RIGHT_CENTER,
                    count,
                    FontId::proportional(12.0),
                    MUTED,
                );
                let name_left = rect.left() + 42.0;
                let colour = if is_active { TEXT } else { TEXT.gamma_multiply(0.85) };
                let name = elided(ui, &list.name, FontId::proportional(13.5), colour, count.left() - 8.0 - name_left);
                ui.painter().galley(pos2(name_left, rect.center().y - name.size().y / 2.0), name, colour);
                if response.clicked() {
                    clicked = Some(index);
                }
            }
        });
        if let Some(index) = clicked {
            self.select_list(index);
        }
    }

    fn paint_tasks(&mut self, ui: &mut Ui, area: Rect, shown: &[Shown]) {
        self.rows_on_screen = (area.height() / TASK_ROW).floor().max(1.0) as usize;
        let mut child = ui.new_child(UiBuilder::new().max_rect(area.shrink2(vec2(8.0, 6.0))));
        let mut clicked = None;
        let mut ticked = None;
        let id_salt = format!("tasks-{:?}-{}", self.selected, self.searching().is_some());
        ScrollArea::vertical().id_salt(id_salt).auto_shrink(false).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (index, row) in shown.iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), TASK_ROW), Sense::click());
                if index == self.cursor && self.scroll_to_cursor {
                    response.scroll_to_me(None);
                }
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let circle = self.paint_task(ui, rect, row, index == self.cursor, response.hovered());
                if response.clicked() {
                    let on_circle = response.interact_pointer_pos().is_some_and(|at| circle.contains(at));
                    if on_circle { ticked = Some(index) } else { clicked = Some(index) }
                }
                if response.double_clicked() {
                    open_address(&task_address(&row.task.id));
                }
            }
        });
        self.scroll_to_cursor = false;
        if let Some(index) = clicked.or(ticked) {
            self.cursor = index;
        }
        if ticked.is_some() {
            self.act(Action::Done, ui.ctx(), shown);
        }
    }

    /// Draws one task and gives back where its tick-off circle is.
    fn paint_task(&self, ui: &Ui, rect: Rect, row: &Shown, selected: bool, hovered: bool) -> Rect {
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, CornerRadius::same(6), SELECTED);
        } else if hovered {
            painter.rect_filled(rect, CornerRadius::same(6), SELECTED.gamma_multiply(0.5));
        }
        let done = self.done.contains(&row.task.id);
        let fade = |colour: Color32| if done { colour.gamma_multiply(0.4) } else { colour };
        let left = rect.left() + PADDING + row.depth as f32 * INDENT;
        let centre = pos2(left + 8.0, rect.top() + 16.0);
        let colour = fade(priority_colour(row.task.priority));
        if done {
            painter.circle_filled(centre, 7.5, colour);
        } else {
            painter.circle_stroke(centre, 7.5, Stroke::new(1.5, colour));
        }
        let text_left = left + 26.0;
        let room = rect.right() - PADDING - text_left;
        let title = elided(ui, &row.task.content, FontId::proportional(14.5), fade(TEXT), room);
        painter.galley(pos2(text_left, centre.y - title.size().y / 2.0), title, TEXT);

        // The second line: where it is, when it is due, its labels.
        let font = FontId::proportional(11.5);
        let mut x = text_left;
        let y = rect.top() + 34.0;
        if let Some((due, overdue)) = &row.due {
            let colour = fade(if *overdue { PROBLEM } else { ACCENT });
            x = painter.text(pos2(x, y), Align2::LEFT_CENTER, due, font.clone(), colour).right() + 12.0;
        }
        for label in &row.task.labels {
            let colour =
                self.board.list(&ListKey { kind: Kind::Label, id: label.clone() }).and_then(|list| list.colour);
            let colour = colour.map_or(MUTED, |[r, g, b]| Color32::from_rgb(r, g, b));
            let galley = painter.layout_no_wrap(format!("@{label}"), font.clone(), fade(colour));
            if x + galley.size().x > rect.right() - PADDING {
                break;
            }
            let chip = Rect::from_min_size(pos2(x, y - galley.size().y / 2.0), galley.size()).expand2(vec2(5.0, 1.0));
            painter.rect_filled(chip.translate(vec2(5.0, 0.0)), CornerRadius::same(4), EDGE);
            painter.galley(pos2(x + 5.0, y - galley.size().y / 2.0), galley, colour);
            x = chip.right() + 12.0;
        }
        if !row.place.is_empty() && x < rect.right() - PADDING - 40.0 {
            let place = elided(ui, &row.place, font, fade(MUTED), rect.right() - PADDING - x);
            painter.galley(pos2(x, y - place.size().y / 2.0), place, MUTED);
        }
        Rect::from_center_size(centre, vec2(24.0, 24.0))
    }

    fn paint_note(&self, ui: &Ui, area: Rect, text: &str, colour: Color32) {
        let job = {
            let mut job =
                LayoutJob::simple(text.to_owned(), FontId::proportional(14.0), colour, (area.width() - 40.0).max(80.0));
            job.halign = egui::Align::Center;
            job
        };
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(area.center() - vec2(0.0, galley.size().y / 2.0), galley, colour);
    }

    fn status(&self, shown: Option<&[Shown]>) -> Status {
        let right = match shown {
            Some(rows) if !rows.is_empty() => format!("{} / {}", (self.cursor + 1).min(rows.len()), rows.len()),
            _ => String::new(),
        };
        let right = if self.loading { format!("{right}  syncing…") } else { right };
        if let Some(line) = &self.line {
            let left = match line.kind {
                LineKind::Search => format!("/{}", line.text),
                LineKind::Add => format!("New task: {}", line.text),
                LineKind::Password => {
                    // A wrong password reopens the line; say so in front of it.
                    let again = match &self.message {
                        Some(Message::Problem(problem)) => format!("{problem} Try again: "),
                        _ => "Bitwarden master password: ".to_owned(),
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
        match self.line.as_ref().map(|line| line.kind) {
            Some(LineKind::Search) => Hints::Searching,
            Some(LineKind::Add) => Hints::Adding,
            Some(LineKind::Password) => Hints::Unlocking,
            None if has_rows => Hints::Tasks,
            None => Hints::Empty,
        }
    }

    /// The window came back into view: a stale load is redone.
    fn refresh_on_focus(&mut self, ctx: &Context) {
        let focused = ctx.input(|input| input.focused);
        let returned = focused && !self.focused;
        self.focused = focused;
        let stale = self.loaded_at.is_none_or(|at| at.elapsed() > STALE);
        if returned && stale && !self.loading && self.mode == Mode::Full && self.line.is_none() {
            self.load();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.take_replies(&ctx);
        self.refresh_on_focus(&ctx);
        let shown = self.shown();
        let rows = shown.as_ref().ok().and_then(|rows| rows.as_deref()).unwrap_or_default();
        self.read_keys(&ctx, rows);
        // Keys may have changed the list or the search.
        let shown = self.shown();
        let rows = shown.as_ref().ok().and_then(|rows| rows.as_deref());
        if let Some(rows) = rows {
            self.cursor = self.cursor.min(rows.len().saturating_sub(1));
        }

        let areas = Areas::of(ctx.content_rect());
        if self.mode == Mode::AddOnly {
            self.paint_note(ui, areas.view, "A new task for Todoist, in Quick Add's words", MUTED);
        } else if self.board.lists.is_empty() {
            let (text, colour) = match (&self.trouble, self.loading) {
                (Some(trouble), _) if trouble.is_locked() => {
                    ("Bitwarden is locked: type its master password below to read the Todoist token.".to_owned(), TEXT)
                }
                (Some(trouble), _) => (trouble.to_string(), PROBLEM),
                (None, true) => ("Loading…".to_owned(), MUTED),
                (None, false) => ("No projects, labels or filters".to_owned(), MUTED),
            };
            self.paint_note(ui, areas.view, &text, colour);
        } else {
            let mut tasks = areas.view;
            if areas.view.width() >= SIDEBAR_FROM_WIDTH {
                let lists =
                    Rect::from_min_max(areas.view.min, pos2(areas.view.left() + SIDEBAR_WIDTH, areas.view.bottom()));
                self.paint_lists(ui, lists);
                tasks.min.x = lists.right();
            }
            match &shown {
                Ok(Some(rows)) if !rows.is_empty() => self.paint_tasks(ui, tasks, rows),
                Ok(Some(_)) if self.searching().is_some() => self.paint_note(ui, tasks, "No tasks found", MUTED),
                Ok(Some(_)) => self.paint_note(ui, tasks, "No tasks", MUTED),
                Ok(None) => self.paint_note(ui, tasks, "Loading…", MUTED),
                Err(problem) => self.paint_note(ui, tasks, problem, PROBLEM),
            }
        }
        bars::paint_status(ui, areas.status, self.status(rows));
        bars::paint_hints(ui, areas.footer, &footer::hints(self.hints(rows.is_some_and(|rows| !rows.is_empty()))));
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BACKGROUND.to_normalized_gamma_f32()
    }
}

/// Todoist's priority colours: p1 red, p2 orange, p3 blue, none grey.
fn priority_colour(priority: u8) -> Color32 {
    match priority {
        4 => Color32::from_rgb(0xd1, 0x45, 0x3b),
        3 => Color32::from_rgb(0xeb, 0x89, 0x09),
        2 => Color32::from_rgb(0x24, 0x6f, 0xe0),
        _ => MUTED,
    }
}

/// One line of text cut to `max_width`, ending in an ellipsis when cut.
fn elided(ui: &Ui, text: &str, font: FontId, colour: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, colour);
    job.wrap = TextWrapping {
        max_width: max_width.max(0.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.painter().layout_job(job)
}

/// Opens a web address in the default browser, or in the Todoist app where it
/// claims Todoist's addresses.
fn open_address(address: &str) {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("rundll32");
        command.args(["url.dll,FileProtocolHandler", address]);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(address);
        command
    };
    // Nothing to do if no browser starts; the task is still in Todoist.
    let _ = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}
