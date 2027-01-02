//! The window: a grid of covers, a status line and the key hints, and the
//! glue between the keys, the records and the two threads, one for covers
//! and one for AniList, which wake the window through channels it awaits. It is
//! drawn with GPUI. A change to a book, game, movie or series is
//! written into its note at once; an anime's or manga's goes to AniList first, and the card shows it
//! straight away while the note waits for AniList's answer.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, FocusHandle, ImageSource, KeyDownEvent, ObjectFit, RenderImage,
    ScrollEvent, Window, div, img, px, rgb, rgba,
};
use viewer::bars::{FOOTER_HEIGHT, STATUS_HEIGHT};
use viewer::gpui::{Input, hint_row, input_of, note};
use viewer::keys::{Key, LineOutcome, TypedLine};
use viewer::palette::{ACCENT, BACKGROUND, BAR, MUTED, PROBLEM, SELECTED, TEXT};

use crate::anilist;
use crate::config::Config;
use crate::covers::{self, COVER_RATIO};
use crate::edit::{self, Edit, Entry};
use crate::footer;
use crate::keys::{self, Action, Keys};
use crate::menu;
use crate::status::{self, Left, Span, StatusLine, record_spans, status_colour};
use crate::worker::{Reply, Request};
use library::frontmatter;
use library::record::{self, Kind, Record};
use library::shelf::{Shelf, Step, step};

/// A card's least width; cards grow to fill the row.
const CARD_WIDTH: f32 = 150.0;
/// Room under a cover for its title and a line about it.
const CAPTION: f32 = 40.0;
const GAP: f32 = 14.0;
const MARGIN: f32 = 16.0;
const COVER_RADIUS: f32 = 6.0;
/// What a notch of the wheel moves for each of its lines, as in GPUI's own lists.
const WHEEL_LINE: f32 = 20.0;
/// Rows of covers asked for beyond those on screen, so scrolling finds them ready.
const ROWS_AHEAD: usize = 2;
/// Covers kept as pictures, some 700 KB each, before those far from the
/// screen are let go; one let go comes back from the disk cache.
const MOST_COVERS: usize = 150;
/// Rows each side of the screen whose covers are kept when some are let go.
const ROWS_KEPT: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Search,
    Score,
    Command,
}

enum Message {
    Note(String),
    Problem(String),
}

enum CoverState {
    Shown(Arc<RenderImage>),
    Failed,
}

pub struct Threads {
    pub covers: (Sender<Vec<String>>, Receiver<covers::Reply>),
    pub worker: (Sender<Request>, Receiver<Reply>),
    /// A message each time one of the two has a reply.
    pub woken: async_channel::Receiver<()>,
}

pub struct Library {
    focus: FocusHandle,
    vault: PathBuf,
    records: Vec<Record>,
    /// The notes as last read, so a reload reads only those that changed.
    seen: record::Seen,
    shelf: Shelf,
    /// The records shown, as indices into `records`, in order.
    shown: Vec<usize>,
    /// The selected card, as an index into `shown`.
    selected: usize,
    top_row: usize,
    /// The grid's shape at the last frame, for the keys that move by rows.
    columns: usize,
    rows_on_screen: usize,
    keys: Keys,
    /// The key that waits for a letter and when it was typed, for the menu's delay.
    waiting: Option<(char, Instant)>,
    line: Option<TypedLine<Line>>,
    /// The search as it was when `/` was pressed, for Escape to go back to.
    search_before: String,
    message: Option<Message>,
    covers: HashMap<String, CoverState>,
    asked: Vec<String>,
    threads: Threads,
    /// Anime and manga changes AniList has not answered yet, by note: how many, and
    /// the entry the last one leaves, which a reload must not undo.
    saving: HashMap<PathBuf, (usize, Entry)>,
    /// The syncs still running, and what the finished ones said.
    syncing: usize,
    synced: Vec<Result<String, String>>,
    /// The wheel's movement not yet a whole row.
    wheel: f32,
}

impl Library {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        config: &Config,
        problem: Option<String>,
        threads: Threads,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.observe_window_activation(window, |library, window, cx| {
            if window.is_window_active() {
                library.back_in_view();
                cx.notify();
            }
        })
        .detach();
        let woken = threads.woken.clone();
        cx.spawn_in(window, async move |library, cx| {
            while woken.recv().await.is_ok() {
                if library.update_in(cx, |library, window, cx| library.take_replies(window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut library = Self {
            focus,
            vault: config.vault_folder(),
            records: Vec::new(),
            seen: record::Seen::default(),
            shelf: Shelf::default(),
            shown: Vec::new(),
            selected: 0,
            top_row: 0,
            columns: 1,
            rows_on_screen: 1,
            keys: Keys::default(),
            waiting: None,
            line: None,
            search_before: String::new(),
            message: None,
            covers: HashMap::new(),
            asked: Vec::new(),
            threads,
            saving: HashMap::new(),
            syncing: 0,
            synced: Vec::new(),
            wheel: 0.0,
        };
        library.reload();
        if let Some(problem) = problem {
            library.message = Some(Message::Problem(problem));
        }
        library
    }

    /// Back in the window after Obsidian or a sync elsewhere: the notes may have changed.
    fn back_in_view(&mut self) {
        if self.saving.is_empty() && self.syncing == 0 {
            let message = self.message.take();
            self.reload();
            self.message = self.message.take().or(message);
        }
    }

    /// Reads every record again, keeping the selection on the same note.
    fn reload(&mut self) {
        let (records, problems) = record::library(&self.vault, &mut self.seen);
        let selected = self.selected_record().map(|record| record.path.clone());
        self.records = records;
        // Changes AniList has not answered keep showing until it does.
        pending_shown(&mut self.records, &self.saving);
        self.message = match (self.records.is_empty(), problems.len()) {
            (true, _) if !self.vault.join("02 Library").is_dir() => Some(Message::Problem(format!(
                "No library at {}; set vault in rLibrary's config.toml",
                self.vault.join("02 Library").display()
            ))),
            (_, 0) => None,
            (_, count) => Some(Message::Problem(format!("{count} notes could not be read: {}", problems[0]))),
        };
        self.refresh(selected.as_deref());
    }

    /// Works out the cards shown again, and puts the selection back on `keep`
    /// if it is still shown.
    fn refresh(&mut self, keep: Option<&Path>) {
        self.shown = self.shelf.shown(&self.records);
        self.selected =
            keep.and_then(|path| self.shown.iter().position(|&index| self.records[index].path == path)).unwrap_or(0);
    }

    fn selected_record(&self) -> Option<&Record> {
        self.shown.get(self.selected).map(|&index| &self.records[index])
    }

    fn take_replies(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Ok(reply) = self.threads.covers.1.try_recv() {
            let state = reply.cover.map_or(CoverState::Failed, |cover| CoverState::Shown(render_image(cover)));
            if let Some(CoverState::Shown(old)) = self.covers.insert(reply.url, state) {
                cx.drop_image(old, Some(window));
            }
        }
        while let Ok(reply) = self.threads.worker.1.try_recv() {
            self.worker_replied(reply);
        }
        cx.notify();
    }

    fn worker_replied(&mut self, reply: Reply) {
        match reply {
            Reply::Saved { path, outcome } => {
                if let Some((waiting, _)) = self.saving.get_mut(&path) {
                    *waiting -= 1;
                    if *waiting == 0 {
                        self.saving.remove(&path);
                    }
                }
                match outcome {
                    Ok(()) if self.saving.contains_key(&path) => {}
                    Ok(()) => {
                        self.read_again(&path);
                        if matches!(self.message, Some(Message::Note(_))) {
                            self.message = Some(Message::Note("Saved to AniList".to_owned()));
                        }
                    }
                    Err(problem) => {
                        self.saving.remove(&path);
                        self.read_again(&path);
                        self.message = Some(Message::Problem(format!("Not saved: {problem}")));
                    }
                }
            }
            Reply::Synced(outcome) => {
                self.syncing = self.syncing.saturating_sub(1);
                self.synced.push(outcome);
                self.reload();
                let (said, failed) = said_together(&self.synced);
                self.message = Some(if failed { Message::Problem(said) } else { Message::Note(said) });
            }
        }
    }

    /// Reads one note again, as it is on disk now.
    fn read_again(&mut self, path: &Path) {
        let Some(index) = self.records.iter().position(|record| record.path == path) else { return };
        match Record::read(path) {
            Ok(record) => self.records[index] = record,
            Err(problem) => self.message = Some(Message::Problem(problem)),
        }
        let selected = self.selected_record().map(|record| record.path.clone());
        self.refresh(selected.as_deref());
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = input_of(&event.keystroke) else { return };
        cx.stop_propagation();
        if self.line.is_some() {
            self.type_into_line(input, window, cx);
        } else {
            let keys: Vec<Key> = match input {
                Input::Key(key) => vec![key],
                Input::Text(text) => text.chars().filter(|character| *character != ' ').map(Key::Char).collect(),
                Input::Paste => Vec::new(),
            };
            for key in keys {
                // Characters that came together with `/`, `:` or `s` belong to the line it opened.
                if let (true, Key::Char(character)) = (self.line.is_some(), key) {
                    self.type_into_line(Input::Text(character.to_string()), window, cx);
                } else if let Some(action) = self.keys.press(key) {
                    self.act(action, window);
                }
            }
        }
        self.note_waiting(cx);
        cx.notify();
    }

    fn type_into_line(&mut self, input: Input, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = &mut self.line else { return };
        let outcome = line.take_input(input, || cx.read_from_clipboard().and_then(|item| item.text()));
        let kind = line.kind;
        if kind == Line::Search {
            let text = line.text.clone();
            self.search(text);
        }
        match outcome {
            LineOutcome::Typing => {}
            LineOutcome::Cancelled => self.cancel_line(kind),
            LineOutcome::Entered => {
                let entered = self.line.take().expect("the line is open");
                if let Some(action) = self.enter_line(entered) {
                    self.act(action, window);
                }
            }
        }
    }

    /// Notes when a key began to wait for a letter, and draws again once its menu is due.
    fn note_waiting(&mut self, cx: &mut Context<Self>) {
        let prefix = self.keys.prefix();
        if prefix == self.waiting.map(|(before, _)| before) {
            return;
        }
        self.waiting = prefix.map(|prefix| (prefix, Instant::now()));
        if prefix.is_some() {
            cx.spawn(async move |library, cx| {
                cx.background_executor().timer(menu::DELAY).await;
                let _ = library.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    fn search(&mut self, text: String) {
        if self.shelf.query != text {
            let selected = self.selected_record().map(|record| record.path.clone());
            self.shelf.query = text;
            self.refresh(selected.as_deref());
        }
    }

    fn cancel_line(&mut self, kind: Line) {
        self.line = None;
        match kind {
            Line::Search => self.search(self.search_before.clone()),
            Line::Score | Line::Command => {}
        }
    }

    fn enter_line(&mut self, line: TypedLine<Line>) -> Option<Action> {
        match line.kind {
            Line::Search => None,
            Line::Score => {
                match edit::parse_score(&line.text) {
                    Ok(score) => self.change(Edit::Score(score)),
                    Err(problem) => self.message = Some(Message::Problem(problem)),
                }
                None
            }
            Line::Command => match keys::command(&line.text) {
                Ok(action) => action,
                Err(problem) => {
                    self.message = Some(Message::Problem(problem));
                    None
                }
            },
        }
    }

    fn act(&mut self, action: Action, window: &mut Window) {
        let count = self.shown.len();
        let columns = self.columns;
        let go = |library: &mut Self, to: Step| library.selected = step(library.selected, to, columns, count);
        match action {
            Action::Move(to) => go(self, to),
            Action::HalfPage(pages) => go(self, Step::Rows(pages * (self.rows_on_screen as i64 / 2).max(1))),
            Action::Page(pages) => go(self, Step::Rows(pages * self.rows_on_screen.max(1) as i64)),
            Action::GoTo(number) => self.selected = (number - 1).min(count.saturating_sub(1)),
            Action::Kind(kind) => self.reshelve(|shelf| shelf.kind = kind),
            Action::Filter(status) => self.reshelve(|shelf| shelf.status = status),
            Action::Sort(sort) => self.reshelve(|shelf| shelf.sort_by(sort)),
            Action::Mark(status) => self.change(Edit::Status(status)),
            Action::Progress(steps) => self.change(Edit::Progress(steps)),
            Action::Score(Some(score)) => match edit::parse_score(&score.to_string()) {
                Ok(score) => self.change(Edit::Score(score)),
                Err(problem) => self.message = Some(Message::Problem(problem)),
            },
            Action::Score(None) => {
                if self.selected_record().is_some() {
                    let mut line = TypedLine::new(Line::Score);
                    line.text = self
                        .selected_record()
                        .and_then(|record| record.score)
                        .map(edit::score_text)
                        .unwrap_or_default();
                    self.line = Some(line);
                }
            }
            Action::Search => {
                self.search_before = self.shelf.query.clone();
                let mut line = TypedLine::new(Line::Search);
                line.text = self.shelf.query.clone();
                self.line = Some(line);
            }
            Action::CommandLine => self.line = Some(TypedLine::new(Line::Command)),
            Action::Open => self.open_in_obsidian(),
            Action::Play => self.play(),
            Action::Sync => self.sync(),
            Action::Reload => {
                self.reload();
                if self.message.is_none() {
                    self.message = Some(Message::Note(format!("{} records", self.records.len())));
                }
            }
            Action::Quit => window.remove_window(),
            Action::Clear => {
                self.message = None;
                self.search(String::new());
            }
        }
    }

    fn reshelve(&mut self, change: impl FnOnce(&mut Shelf)) {
        let selected = self.selected_record().map(|record| record.path.clone());
        change(&mut self.shelf);
        self.refresh(selected.as_deref());
    }

    /// Changes the selected record: in its note now, or through AniList for an anime or manga.
    fn change(&mut self, edit: Edit) {
        let Some(&index) = self.shown.get(self.selected) else { return };
        let path = self.records[index].path.clone();
        // A change AniList has not answered yet is only in memory, so build on that.
        if !self.saving.contains_key(&path) {
            match Record::read(&path) {
                Ok(record) => self.records[index] = record,
                Err(problem) => return self.message = Some(Message::Problem(problem)),
            }
        }
        let record = &self.records[index];
        let before = Entry::of(record);
        let after = match edit::apply(record, edit, today()) {
            Ok(after) => after,
            Err(problem) => return self.message = Some(Message::Problem(problem)),
        };
        if after == before {
            let why = match edit {
                Edit::Progress(steps) if steps > 0 => "is at its end already",
                Edit::Progress(_) => "has no progress to take back",
                Edit::Status(_) => "has that status already",
                Edit::Score(_) => "has that score already",
            };
            return self.message = Some(Message::Note(format!("{} {why}", record.title)));
        }
        let told = describe(record, &before, &after);
        if record.kind.on_anilist() {
            let Some(anilist_id) = record.anilist_id else {
                return self.message = Some(Message::Problem(format!("{} has no anilist_id to save to", record.title)));
            };
            let request =
                Request::Save { path: path.clone(), kind: record.kind, anilist_id, before, entry: after.clone() };
            if self.threads.worker.0.send(request).is_err() {
                return self.message = Some(Message::Problem("The AniList thread has stopped".into()));
            }
            let waiting = self.saving.entry(path.clone()).or_insert((0, after.clone()));
            *waiting = (waiting.0 + 1, after.clone());
            put(&mut self.records[index], &after);
            self.message = Some(Message::Note(format!("{told}, saving to AniList…")));
        } else {
            match write_fields(&path, &after.fields(&before)) {
                Ok(()) => {
                    self.read_again(&path);
                    self.message = Some(Message::Note(told));
                }
                Err(problem) => self.message = Some(Message::Problem(problem)),
            }
        }
        let keep = Some(path);
        self.refresh(keep.as_deref());
    }

    fn sync(&mut self) {
        if self.syncing > 0 {
            return self.message = Some(Message::Note("Already syncing…".into()));
        }
        self.synced.clear();
        for request in [Request::Sync(Kind::Anime), Request::Sync(Kind::Manga), Request::SyncSteam] {
            if self.threads.worker.0.send(request).is_ok() {
                self.syncing += 1;
            }
        }
        self.message = Some(Message::Note("Syncing with AniList and Steam…".into()));
    }

    fn open_in_obsidian(&mut self) {
        let Some(record) = self.selected_record() else { return };
        self.open_address(&format!("obsidian://open?path={}", percent_encoded(&record.path.to_string_lossy())));
    }

    /// Starts the selected game through Steam, which opens first if it must.
    fn play(&mut self) {
        let Some(record) = self.selected_record() else { return };
        let Some(address) = play_address(record) else {
            return self.message = Some(Message::Note(format!("{} is not a Steam game", record.title)));
        };
        self.message = Some(Message::Note(format!("Starting {} in Steam…", record.title)));
        self.open_address(&address);
    }

    fn open_address(&mut self, address: &str) {
        let opened = Command::new("xdg-open")
            .arg(address)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Err(error) = opened {
            self.message = Some(Message::Problem(format!("Could not run xdg-open: {error}")));
        }
    }

    /// The grid's shape for a view this big, and the top row moved to keep the
    /// selection on screen; how wide a card is.
    fn lay_out(&mut self, width: f32, height: f32) -> f32 {
        let (columns, card) = shape(width);
        let rows_on_screen = (((height - MARGIN) / row_height(card)).floor() as usize).max(1);
        self.columns = columns;
        self.rows_on_screen = rows_on_screen;
        let selected_row = self.selected / columns;
        if selected_row < self.top_row {
            self.top_row = selected_row;
        } else if selected_row >= self.top_row + rows_on_screen {
            self.top_row = selected_row + 1 - rows_on_screen;
        }
        let rows = self.shown.len().div_ceil(columns);
        self.top_row = self.top_row.min(rows.saturating_sub(rows_on_screen));
        card
    }

    /// The wheel scrolls by rows and takes the selection along, so it stays on screen.
    fn turn_wheel(&mut self, by: f32, row: f32) {
        self.wheel -= by;
        let rows = (self.wheel / row).trunc();
        if rows != 0.0 {
            self.wheel -= rows * row;
            let most = self.shown.len().div_ceil(self.columns).saturating_sub(self.rows_on_screen);
            self.top_row = (self.top_row as i64 + rows as i64).clamp(0, most as i64) as usize;
            let first = self.top_row * self.columns;
            let last = ((self.top_row + self.rows_on_screen) * self.columns).min(self.shown.len()).saturating_sub(1);
            self.selected = self.selected.clamp(first, last.max(first));
        }
    }

    /// A click anywhere closes the menu, and then does nothing else.
    fn click_closed_menu(&mut self) -> bool {
        let open = self.keys.menu_open();
        if open {
            self.keys.close_menu();
            self.waiting = None;
        }
        open
    }

    fn click_card(&mut self, card: usize, clicks: usize) {
        if self.click_closed_menu() || card >= self.shown.len() {
            return;
        }
        self.selected = card;
        if clicks == 2 {
            self.open_in_obsidian();
        }
    }

    /// Asks for the covers on screen and just past it, nearest first.
    fn ask_for_covers(&mut self, window: &mut Window, cx: &mut App) {
        let first = self.top_row.saturating_sub(1) * self.columns;
        let last = ((self.top_row + self.rows_on_screen + ROWS_AHEAD) * self.columns).min(self.shown.len());
        let on_screen =
            self.top_row * self.columns..((self.top_row + self.rows_on_screen) * self.columns).min(self.shown.len());
        let mut wanted: Vec<String> = Vec::new();
        for card in on_screen.clone().chain(first..last) {
            let Some(url) = self.records[self.shown[card]].cover.clone() else { continue };
            if !self.covers.contains_key(&url) && !wanted.contains(&url) {
                wanted.push(url);
            }
        }
        if wanted != self.asked {
            let _ = self.threads.covers.0.send(wanted.clone());
            self.asked = wanted;
        }
        if self.covers.len() > MOST_COVERS {
            let first = self.top_row.saturating_sub(ROWS_KEPT) * self.columns;
            let last = ((self.top_row + self.rows_on_screen + ROWS_KEPT) * self.columns).min(self.shown.len());
            let near: HashSet<&str> =
                self.shown[first..last].iter().filter_map(|&index| self.records[index].cover.as_deref()).collect();
            for cover in keep_near(&mut self.covers, &near) {
                cx.drop_image(cover, Some(window));
            }
        }
    }

    fn grid(&self, card_width: f32, cx: &mut Context<Self>) -> AnyElement {
        if self.shown.is_empty() {
            let text = if self.records.is_empty() {
                "No records"
            } else {
                "Nothing here: Esc clears the search, tt ff show everything"
            };
            return note(text, MUTED.get());
        }
        let last_row = (self.top_row + self.rows_on_screen + 1).min(self.shown.len().div_ceil(self.columns));
        let rows = (self.top_row..last_row).map(|row| {
            let cards = row * self.columns..((row + 1) * self.columns).min(self.shown.len());
            div()
                .flex_none()
                .flex()
                .flex_row()
                .gap(px(GAP))
                .children(cards.map(|card| self.card(card, card_width, cx)).collect::<Vec<_>>())
        });
        div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .p(px(MARGIN))
            .children(rows.collect::<Vec<_>>())
            .into_any_element()
    }

    fn card(&self, card: usize, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let record = &self.records[self.shown[card]];
        let selected = card == self.selected;
        let height = width * COVER_RATIO;
        let cover = match record.cover.as_ref().and_then(|url| self.covers.get(url)) {
            Some(CoverState::Shown(image)) => img(ImageSource::Render(image.clone()))
                .w(px(width))
                .h(px(height))
                .rounded(px(COVER_RADIUS))
                .object_fit(ObjectFit::Fill)
                .into_any_element(),
            _ => div()
                .size_full()
                .rounded(px(COVER_RADIUS))
                .bg(rgb(SELECTED.get()))
                .flex()
                .items_center()
                .justify_center()
                .p(px(8.0))
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_size(px(14.0))
                        .text_color(rgb(MUTED.get()))
                        .line_clamp(5)
                        .child(record.title.clone()),
                )
                .into_any_element(),
        };
        // Around the cover, not over it, so nothing of the picture is hidden.
        let edge = if selected { 2.5 } else { 1.0 };
        let outline = div()
            .absolute()
            .top(px(-edge))
            .left(px(-edge))
            .w(px(width + 2.0 * edge))
            .h(px(height + 2.0 * edge))
            .rounded(px(COVER_RADIUS + edge))
            .border(px(edge))
            .border_color(rgb(if selected { ACCENT.get() } else { BAR.get() }));
        let saving = self.saving.contains_key(&record.path);
        let cover = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(cover)
            .children(record.score.map(|score| badge(edit::score_text(score))))
            .when(saving, |cover| {
                cover.child(div().absolute().inset_0().rounded(px(COVER_RADIUS)).bg(rgba(0x0000_005a)))
            })
            .child(outline);
        div()
            .id(("card", card))
            .flex_none()
            .w(px(width))
            .child(cover)
            .child(
                div()
                    .h(px(CAPTION))
                    .pt(px(4.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.5))
                            .line_height(px(19.0))
                            .text_color(rgb(if selected { TEXT.get() } else { MUTED.get() }))
                            .child(record.title.clone()),
                    )
                    .child(status::coloured(&card_spans(record), "").text_size(px(12.0)).line_height(px(16.0))),
            )
            .on_click(cx.listener(move |library, event: &ClickEvent, _, cx| {
                library.click_card(card, event.click_count());
                cx.notify();
            }))
            .into_any_element()
    }

    fn status(&self) -> StatusLine {
        let left = match (&self.line, &self.message) {
            (Some(line), _) => Left::Typed(line_text(line)),
            (None, Some(Message::Problem(problem))) => Left::Said(problem.clone(), PROBLEM.get()),
            (None, Some(Message::Note(note))) => Left::Said(note.clone(), TEXT.get()),
            (None, None) => Left::Record(
                self.selected_record()
                    .map(|record| record_spans(record, self.shelf.kind, self.shelf.status))
                    .unwrap_or_default(),
            ),
        };
        let mut right = Vec::new();
        if !self.shelf.query.is_empty() && !matches!(self.line, Some(TypedLine { kind: Line::Search, .. })) {
            right.push((format!("/{}", self.shelf.query), ACCENT.get()));
        }
        if self.syncing > 0 {
            right.push(("syncing…".to_owned(), ACCENT.get()));
        } else if !self.saving.is_empty() {
            right.push(("AniList…".to_owned(), ACCENT.get()));
        }
        let pending = self.keys.pending();
        if !pending.is_empty() {
            right.push((pending, TEXT.get()));
        }
        let place = if self.shown.is_empty() { 0 } else { self.selected + 1 };
        right.push((format!("{place} / {}", self.shown.len()), TEXT.get()));
        let sort = self.shelf.sort_words();
        StatusLine { page: self.shelf.kind, filter: self.shelf.status, sort, left, right }
    }

    /// The key menu: at once when Space opened it, and a moment after a key
    /// that waits for a letter.
    fn menu(&self, height: f32) -> Option<Div> {
        let due = self.waiting.is_some_and(|(_, since)| since.elapsed() >= menu::DELAY);
        if !self.keys.menu_open() && !due {
            return None;
        }
        let prefix = self.keys.prefix();
        let selected = self.selected_record().map(|record| menu::Selected {
            kind: record.kind,
            status: record.status,
            plays: play_address(record).is_some(),
        });
        Some(menu::draw(height, prefix, &menu::rows(prefix, selected, &self.shelf)))
    }

    fn footer_context(&self) -> footer::Context {
        match self.line.as_ref().map(|line| line.kind) {
            Some(Line::Search) => footer::Context::Searching,
            Some(Line::Score) => footer::Context::Scoring,
            Some(Line::Command) => footer::Context::Command,
            None if self.records.is_empty() => footer::Context::Empty,
            None => match self.selected_record() {
                Some(record) => footer::Context::Grid {
                    kind: record.kind,
                    plays: play_address(record).is_some(),
                    filtered: self.shelf.status.is_some(),
                },
                None => footer::Context::Nothing,
            },
        }
    }
}

impl Render for Library {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        viewer::palette::refresh();
        let size = window.viewport_size();
        let (width, height) = (size.width.as_f32(), size.height.as_f32() - STATUS_HEIGHT - FOOTER_HEIGHT);
        let card = self.lay_out(width, height);
        self.ask_for_covers(window, cx);
        let status = status::draw(self.status(), width, window);
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BACKGROUND.get()))
            .font_family(viewer::gpui::font_family())
            .text_color(rgb(TEXT.get()))
            .child(
                div()
                    .id("grid")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .on_click(cx.listener(|library, _: &ClickEvent, _, cx| {
                        library.click_closed_menu();
                        cx.notify();
                    }))
                    .on_scroll(cx.listener(move |library, event: &ScrollEvent, _, cx| {
                        library.turn_wheel(event.delta.pixel_delta(px(WHEEL_LINE)).y.as_f32(), row_height(card));
                        cx.notify();
                    }))
                    .child(self.grid(card, cx))
                    .children(self.menu(height)),
            )
            .child(status)
            .child(hint_row(&footer::hints(self.footer_context()), window))
    }
}

/// How many cards go across a grid `width` wide, and how wide each is.
fn shape(width: f32) -> (usize, f32) {
    let room = (width - 2.0 * MARGIN).max(CARD_WIDTH);
    let columns = (((room + GAP) / (CARD_WIDTH + GAP)).floor() as usize).max(1);
    (columns, (room - GAP * (columns - 1) as f32) / columns as f32)
}

/// A row of cards with the gap under it.
fn row_height(card: f32) -> f32 {
    card * COVER_RATIO + CAPTION + GAP
}

fn render_image(cover: covers::Cover) -> Arc<RenderImage> {
    let [width, height] = cover.size;
    let buffer = image::RgbaImage::from_raw(width, height, cover.bgra)
        .unwrap_or_else(|| image::RgbaImage::new(width.max(1), height.max(1)));
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

/// Light on black whatever the palette, as it lies on a cover.
fn badge(text: String) -> Div {
    div()
        .absolute()
        .top(px(6.0))
        .right(px(6.0))
        .px(px(5.0))
        .rounded(px(4.0))
        .bg(rgba(0x0000_00be))
        .text_size(px(12.5))
        .line_height(px(19.0))
        .text_color(rgb(0xe6e6e6))
        .child(text)
}

/// What the syncs that have ended said, on one line, and whether one failed.
fn said_together(synced: &[Result<String, String>]) -> (String, bool) {
    let said: Vec<&str> =
        synced.iter().map(|outcome| outcome.as_ref().unwrap_or_else(|problem| problem)).map(String::as_str).collect();
    (said.join("  ·  "), synced.iter().any(Result::is_err))
}

/// The address that starts a game in Steam; `None` for a record Steam does not have.
fn play_address(record: &Record) -> Option<String> {
    record.steam_appid.map(|appid| format!("steam://rungameid/{appid}"))
}

/// The line under a card's title: its status and how far along it is.
fn card_line(record: &Record) -> String {
    let mut parts = vec![record.status.map_or("no status", |status| status.name()).to_owned()];
    match (record.progress, record.total) {
        (Some(progress), Some(total)) => parts.push(format!("{progress}/{total}")),
        (Some(progress), None) => parts.push(progress.to_string()),
        (None, Some(total)) if matches!(record.kind, Kind::Anime | Kind::Series) => parts.push(format!("{total} eps")),
        (None, Some(total)) if record.kind == Kind::Manga => parts.push(format!("{total} ch")),
        _ => {}
    }
    if let Some(year) = record.year {
        parts.push(year.to_string());
    }
    parts.join(" · ")
}

/// The card's line with its status in the status's own colour, the rest muted.
fn card_spans(record: &Record) -> [Span; 2] {
    let line = card_line(record);
    let (status, rest) = line.split_at(line.find(" · ").unwrap_or(line.len()));
    [(status.to_owned(), status_colour(record.status)), (rest.to_owned(), MUTED.get())]
}

fn line_text(line: &TypedLine<Line>) -> String {
    match line.kind {
        Line::Search => format!("/{}", line.text),
        Line::Score => format!("Score: {}", line.text),
        Line::Command => format!(":{}", line.text),
    }
}

/// What a change did, in words, for the status line.
fn describe(record: &Record, before: &Entry, after: &Entry) -> String {
    let mut said = Vec::new();
    if after.status != before.status
        && let Some(status) = after.status
    {
        said.push(status.name().to_owned());
    }
    if after.progress != before.progress && after.progress.is_some() {
        let of = record.total.map(|total| format!(" of {total}")).unwrap_or_default();
        said.push(format!("{}{of} {}", after.progress.unwrap_or(0), record.kind.unit()));
    }
    if after.score != before.score {
        said.push(after.score.map_or("unscored".to_owned(), |score| format!("score {}", edit::score_text(score))));
    }
    if after.started != before.started {
        said.push("started today".to_owned());
    }
    if after.finished != before.finished {
        said.push("finished today".to_owned());
    }
    if after.repeat != before.repeat {
        said.push(format!("{}× again", after.repeat.unwrap_or(0)));
    }
    format!("{}: {}", record.title, said.join(", "))
}

/// Takes out the covers shown far from the screen, for GPUI to let go of. A
/// cover that failed is kept, so it is not fetched again and again.
fn keep_near(covers: &mut HashMap<String, CoverState>, near: &HashSet<&str>) -> Vec<Arc<RenderImage>> {
    let far = covers.extract_if(|url, state| matches!(state, CoverState::Shown(_)) && !near.contains(url.as_str()));
    far.filter_map(|(_, state)| match state {
        CoverState::Shown(image) => Some(image),
        CoverState::Failed => None,
    })
    .collect()
}

/// Puts the changes AniList has not answered yet back on cards just read
/// from disk, so they keep showing and the next change builds on them.
fn pending_shown(records: &mut [Record], saving: &HashMap<PathBuf, (usize, Entry)>) {
    for record in records {
        if let Some((_, entry)) = saving.get(&record.path) {
            put(record, entry);
        }
    }
}

/// Shows a change on the card before AniList has answered.
fn put(record: &mut Record, entry: &Entry) {
    record.status = entry.status;
    record.score = entry.score;
    record.progress = entry.progress;
    record.started = entry.started;
    record.finished = entry.finished;
    record.repeat = entry.repeat;
}

/// Merges `fields` into the note at `path`, keeping every other byte.
fn write_fields(path: &Path, fields: &[frontmatter::Field]) -> Result<(), String> {
    let text = fs::read_to_string(path).map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let (Some(old), body) = frontmatter::split(&text) else {
        return Err(format!("{} has no frontmatter", path.display()));
    };
    anilist::write(path, &frontmatter::note(&frontmatter::merge(old, fields), body))
}

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// `text` safe in a URL's query: everything but letters, digits and `-_.~/` as `%XX`.
fn percent_encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => (byte as char).to_string(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use library::record::Status;
    use library::testing::{BOOK, vault};

    #[test]
    fn a_note_path_is_sent_to_obsidian_with_its_spaces_and_accents_encoded() {
        assert_eq!(percent_encoded("/v/02 Library/Pokémon.md"), "/v/02%20Library/Pok%C3%A9mon.md");
    }

    #[test]
    fn cards_fill_the_width_and_never_get_too_narrow() {
        let (columns, card) = shape(1200.0);
        assert_eq!(columns, 7);
        assert!((columns as f32 * (card + GAP) - GAP + 2.0 * MARGIN - 1200.0).abs() < 0.01 && card >= CARD_WIDTH);
        assert_eq!(shape(100.0), (1, CARD_WIDTH));
    }

    #[test]
    fn a_change_to_a_book_is_merged_into_its_note_and_said_in_words() {
        let vault = vault();
        let path = vault.path().join("02 Library/Books/Dune.md");
        let record = Record::read(&path).unwrap();
        let before = Entry::of(&record);
        let after = edit::apply(
            &record,
            Edit::Status(Status::Completed),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(),
        )
        .unwrap();
        write_fields(&path, &after.fields(&before)).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "---\ntype: book\ntitle: Dune\nauthor:\n  - Frank Herbert\nstatus: completed\npages: 412\nfinished: 2026-12-21\n---\n"
        );
        assert_eq!(describe(&record, &before, &after), "Dune: completed, finished today");
    }

    #[test]
    fn a_card_says_its_status_and_how_far_along_it_is() {
        let record = Record::parse(Path::new("/v/Dune.md"), BOOK).unwrap();
        assert_eq!(card_line(&record), "current · 120/412");
    }

    #[test]
    fn only_the_status_on_a_card_has_a_colour() {
        let record = Record::parse(Path::new("/v/Dune.md"), BOOK).unwrap();
        let current = ("current".to_owned(), status_colour(Some(Status::Current)));
        assert_eq!(card_spans(&record), [current, (" · 120/412".to_owned(), MUTED.get())]);
    }

    #[test]
    fn an_anime_not_begun_shows_its_episodes() {
        let mut record =
            Record::parse(Path::new("/v/x.md"), "---\ntype: anime\nepisodes: 12\nstatus: planning\n---\n").unwrap();
        assert_eq!(card_line(&record), "planning · 12 eps");
        record.status = None;
        assert_eq!(card_line(&record), "no status · 12 eps");
    }

    #[test]
    fn a_steam_game_is_started_by_its_id_and_another_record_is_not() {
        let game = Record::parse(Path::new("/v/x.md"), "---\ntype: game\nsteam_appid: 1145350\n---\n").unwrap();
        assert_eq!(play_address(&game).as_deref(), Some("steam://rungameid/1145350"));
        assert_eq!(play_address(&Record::parse(Path::new("/v/Dune.md"), BOOK).unwrap()), None);
    }

    #[test]
    fn the_syncs_share_the_status_line_and_one_failure_marks_it() {
        let mut synced = vec![Ok("Anime: 568 unchanged".to_owned()), Ok("Manga: 92 new".to_owned())];
        assert_eq!(said_together(&synced), ("Anime: 568 unchanged  ·  Manga: 92 new".to_owned(), false));
        synced.push(Err("Steam: no key".to_owned()));
        let (said, failed) = said_together(&synced);
        assert!(said.ends_with("Steam: no key") && failed);
    }

    #[test]
    fn a_change_anilist_has_not_answered_stays_on_its_card_after_a_reload() {
        let vault = vault();
        let (mut records, _) = record::library(vault.path(), &mut record::Seen::default());
        let lion = records.iter().find(|record| record.kind == Kind::Anime).unwrap().path.clone();
        let mut pending = Entry::of(&records[0]);
        pending.progress = Some(6);
        let saving = HashMap::from([(lion.clone(), (1, pending))]);
        pending_shown(&mut records, &saving);
        let shown = records.iter().find(|record| record.path == lion).unwrap();
        assert_eq!(shown.progress, Some(6));
        assert_eq!(records.iter().find(|record| record.kind == Kind::Book).unwrap().progress, Some(120));
    }

    #[test]
    fn covers_far_from_the_screen_are_let_go_and_failed_ones_kept() {
        let picture = || CoverState::Shown(render_image(covers::Cover { size: [1, 1], bgra: vec![0; 4] }));
        let mut covers = HashMap::from([
            ("near".to_owned(), picture()),
            ("far".to_owned(), picture()),
            ("bad".to_owned(), CoverState::Failed),
        ]);
        assert_eq!(keep_near(&mut covers, &HashSet::from(["near"])).len(), 1);
        let mut kept: Vec<&str> = covers.keys().map(String::as_str).collect();
        kept.sort();
        assert_eq!(kept, ["bad", "near"]);
    }
}
