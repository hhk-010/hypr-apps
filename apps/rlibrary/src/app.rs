//! The window: a grid of covers, a status line and the key hints, and the
//! glue between the keys, the records and the two threads, one for covers
//! and one for AniList. A change to a book, game, movie or series is
//! written into its note at once; an anime's or manga's goes to AniList first, and the card shows it
//! straight away while the note waits for AniList's answer.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align2, Color32, ColorImage, Context, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, TextFormat,
    TextureHandle, TextureOptions, Ui, ViewportCommand, pos2, vec2,
};
use viewer::bars::{self, ACCENT, Areas, BACKGROUND, BAR, MUTED, PROBLEM, SELECTED, TEXT};
use viewer::keys::{LineOutcome, TypedLine, keys_in};

use crate::anilist;
use crate::config::Config;
use crate::covers;
use crate::edit::{self, Edit, Entry};
use crate::footer;
use crate::keys::{self, Action, Keys};
use crate::menu;
use crate::status::{self, Left, StatusLine, record_spans, status_colour};
use crate::worker::{Reply, Request};
use library::frontmatter;
use library::record::{self, Kind, Record};
use library::shelf::{Shelf, Step, step};

/// A card's least width; cards grow to fill the row.
const CARD_WIDTH: f32 = 150.0;
/// A cover's height for its width, as the vault's Bases cards show them.
const COVER_RATIO: f32 = 1.45;
/// Room under a cover for its title and a line about it.
const CAPTION: f32 = 40.0;
const GAP: f32 = 14.0;
const MARGIN: f32 = 16.0;
/// Rows of covers asked for beyond those on screen, so scrolling finds them ready.
const ROWS_AHEAD: usize = 2;
/// Covers kept as textures, some 700 KB each, before those far from the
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
    Shown(TextureHandle),
    Failed,
}

pub struct Threads {
    pub covers: (Sender<Vec<String>>, Receiver<covers::Reply>),
    pub worker: (Sender<Request>, Receiver<Reply>),
}

pub struct Library {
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
    waiting: Option<(char, f64)>,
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
    focused: bool,
    /// The wheel's movement not yet a whole row.
    wheel: f32,
}

impl Library {
    pub fn new(cc: &eframe::CreationContext<'_>, config: &Config, problem: Option<String>, threads: Threads) -> Self {
        cc.egui_ctx.options_mut(|options| options.zoom_with_keyboard = false);
        let mut library = Self {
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
            focused: true,
            wheel: 0.0,
        };
        library.reload();
        if let Some(problem) = problem {
            library.message = Some(Message::Problem(problem));
        }
        library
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

    fn take_replies(&mut self, ctx: &Context) {
        while let Ok(reply) = self.threads.covers.1.try_recv() {
            let state = match reply.cover {
                Ok(cover) => {
                    let image = ColorImage::from_rgba_unmultiplied(cover.size, &cover.rgba);
                    CoverState::Shown(ctx.load_texture(reply.url.clone(), image, TextureOptions::LINEAR))
                }
                Err(_) => CoverState::Failed,
            };
            self.covers.insert(reply.url, state);
        }
        while let Ok(reply) = self.threads.worker.1.try_recv() {
            self.worker_replied(reply);
        }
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

    /// Turns this frame's keys into actions; a line, once open, takes them.
    fn read_keys(&mut self, ctx: &Context) -> Vec<Action> {
        let events = ctx.input(|input| input.events.clone());
        let mut actions = Vec::new();
        for event in events {
            if let Some(line) = &mut self.line {
                let outcome = line.take(&event);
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
                        actions.extend(self.enter_line(entered));
                    }
                }
                continue;
            }
            for key in keys_in(&event) {
                // Characters typed in the same frame after `/`, `:` or `s` belong to the line.
                if let (Some(line), viewer::keys::Key::Char(character)) = (&mut self.line, key) {
                    line.type_text(&character.to_string());
                    if line.kind == Line::Search {
                        let text = line.text.clone();
                        self.search(text);
                    }
                    continue;
                }
                match self.keys.press(key) {
                    // A line opens at once, so the keys after it are typed into it.
                    Some(action @ (Action::Search | Action::CommandLine | Action::Score(None))) => {
                        self.act(action, ctx)
                    }
                    Some(action) => actions.push(action),
                    None => {}
                }
            }
        }
        actions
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

    fn act(&mut self, action: Action, ctx: &Context) {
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
            Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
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

    /// The grid's shape for the view, and the top row moved to keep the selection on screen.
    fn lay_out(&mut self, view: Rect) -> Grid {
        let room = (view.width() - 2.0 * MARGIN).max(CARD_WIDTH);
        let columns = (((room + GAP) / (CARD_WIDTH + GAP)).floor() as usize).max(1);
        let card = (room - GAP * (columns - 1) as f32) / columns as f32;
        let row = card * COVER_RATIO + CAPTION + GAP;
        let rows_on_screen = (((view.height() - MARGIN) / row).floor() as usize).max(1);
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
        Grid { origin: view.min + vec2(MARGIN, MARGIN), columns, card, row }
    }

    /// The wheel scrolls by rows and takes the selection along, so it stays on screen.
    fn use_mouse(&mut self, ui: &Ui, view: Rect, grid: &Grid) {
        let response = ui.interact(view, egui::Id::unique("grid"), Sense::click());
        if response.hovered() {
            self.wheel -= ui.input(|input| input.smooth_scroll_delta.y);
            let rows = (self.wheel / grid.row).trunc();
            if rows != 0.0 {
                self.wheel -= rows * grid.row;
                let most = self.shown.len().div_ceil(grid.columns).saturating_sub(self.rows_on_screen);
                self.top_row = (self.top_row as i64 + rows as i64).clamp(0, most as i64) as usize;
                let first = self.top_row * grid.columns;
                let last =
                    ((self.top_row + self.rows_on_screen) * grid.columns).min(self.shown.len()).saturating_sub(1);
                self.selected = self.selected.clamp(first, last.max(first));
            }
        }
        if response.clicked() && self.keys.menu_open() {
            self.keys.close_menu();
            return;
        }
        if let Some(pointer) =
            response.interact_pointer_pos().filter(|_| response.clicked() || response.double_clicked())
        {
            let card = (0..self.shown.len())
                .find(|&card| grid.cover(card, self.top_row).union(grid.caption(card, self.top_row)).contains(pointer));
            if let Some(card) = card {
                self.selected = card;
                if response.double_clicked() {
                    self.open_in_obsidian();
                }
            }
        }
    }

    /// Asks for the covers on screen and just past it, nearest first.
    fn ask_for_covers(&mut self) {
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
            keep_near(&mut self.covers, &near);
        }
    }

    fn paint_grid(&self, ui: &Ui, view: Rect, grid: &Grid) {
        let painter = ui.painter().with_clip_rect(view);
        if self.shown.is_empty() {
            let text = if self.records.is_empty() {
                "No records"
            } else {
                "Nothing here: Esc clears the search, tt ff show everything"
            };
            painter.text(view.center(), Align2::CENTER_CENTER, text, FontId::proportional(16.0), MUTED.get());
            return;
        }
        let first = self.top_row * grid.columns;
        let last = ((self.top_row + self.rows_on_screen + 1) * grid.columns).min(self.shown.len());
        for card in first..last {
            let record = &self.records[self.shown[card]];
            let cover = grid.cover(card, self.top_row);
            let selected = card == self.selected;
            match record.cover.as_ref().and_then(|url| self.covers.get(url)) {
                Some(CoverState::Shown(texture)) => {
                    painter.image(texture.id(), cover, filling(texture.size_vec2(), cover.size()), Color32::WHITE);
                }
                _ => {
                    painter.rect_filled(cover, CornerRadius::same(4), SELECTED.get());
                    let job = wrapped(&record.title, FontId::proportional(14.0), MUTED.get(), cover.width() - 16.0, 5);
                    let galley = painter.layout_job(job);
                    painter.galley(cover.center() - galley.size() / 2.0, galley, MUTED.get());
                }
            }
            if let Some(score) = record.score {
                paint_badge(&painter, cover, &edit::score_text(score));
            }
            if self.saving.contains_key(&record.path) {
                painter.rect_filled(cover, CornerRadius::same(4), Color32::from_black_alpha(90));
            }
            let stroke = if selected { Stroke::new(2.5, ACCENT.get()) } else { Stroke::new(1.0, BAR.get()) };
            painter.rect_stroke(cover, CornerRadius::same(4), stroke, StrokeKind::Outside);
            let caption = grid.caption(card, self.top_row);
            let title = painter.layout_job(wrapped(
                &record.title,
                FontId::proportional(13.5),
                if selected { TEXT.get() } else { MUTED.get() },
                caption.width(),
                1,
            ));
            painter.galley(caption.min + vec2(0.0, 5.0), title, TEXT.get());
            let about = painter.layout_job(card_job(record, caption.width()));
            painter.galley(caption.min + vec2(0.0, 23.0), about, MUTED.get());
        }
    }

    fn paint_status(&self, ui: &Ui, bar: Rect) {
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
        status::paint(ui, bar, &StatusLine { page: self.shelf.kind, filter: self.shelf.status, sort, left, right });
    }

    /// The key menu: at once when Space opened it, and a moment after a key
    /// that waits for a letter.
    fn paint_menu(&mut self, ui: &Ui, view: Rect) {
        let prefix = self.keys.prefix();
        let now = ui.input(|input| input.time);
        self.waiting = prefix.map(|prefix| match self.waiting {
            Some((before, since)) if before == prefix => (prefix, since),
            _ => (prefix, now),
        });
        if !self.keys.menu_open() {
            let Some((_, since)) = self.waiting else { return };
            let left = since + menu::DELAY - now;
            if left > 0.0 {
                ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
                return;
            }
        }
        let selected = self.selected_record().map(|record| menu::Selected {
            kind: record.kind,
            status: record.status,
            plays: play_address(record).is_some(),
        });
        menu::paint(ui, view, prefix, &menu::rows(prefix, selected, &self.shelf));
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

impl eframe::App for Library {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        viewer::palette::refresh();
        let ctx = ui.ctx().clone();
        self.take_replies(&ctx);
        // Back in the window after Obsidian or a sync elsewhere: the notes may have changed.
        let focused = ctx.input(|input| input.focused);
        if focused && !self.focused && self.saving.is_empty() && self.syncing == 0 {
            let message = self.message.take();
            self.reload();
            self.message = self.message.take().or(message);
        }
        self.focused = focused;
        for action in self.read_keys(&ctx) {
            self.act(action, &ctx);
        }
        let areas = Areas::of(ctx.content_rect());
        let grid = self.lay_out(areas.view);
        self.use_mouse(ui, areas.view, &grid);
        self.ask_for_covers();
        self.paint_grid(ui, areas.view, &grid);
        self.paint_menu(ui, areas.view);
        self.paint_status(ui, areas.status);
        bars::paint_hints(ui, areas.footer, &footer::hints(self.footer_context()));
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BACKGROUND.get().to_normalized_gamma_f32()
    }
}

/// Where each card goes.
struct Grid {
    origin: egui::Pos2,
    columns: usize,
    card: f32,
    row: f32,
}

impl Grid {
    fn place(&self, card: usize, top_row: usize) -> egui::Pos2 {
        let row = card / self.columns;
        let column = card % self.columns;
        self.origin + vec2(column as f32 * (self.card + GAP), (row as f32 - top_row as f32) * self.row)
    }

    fn cover(&self, card: usize, top_row: usize) -> Rect {
        Rect::from_min_size(self.place(card, top_row), vec2(self.card, self.card * COVER_RATIO))
    }

    fn caption(&self, card: usize, top_row: usize) -> Rect {
        let cover = self.cover(card, top_row);
        Rect::from_min_size(cover.left_bottom(), vec2(self.card, CAPTION))
    }
}

/// The part of a picture `size` big that fills `room` without stretching, from its middle.
fn filling(size: egui::Vec2, room: egui::Vec2) -> Rect {
    let (picture, wanted) = (size.x / size.y.max(1.0), room.x / room.y.max(1.0));
    if picture > wanted {
        let width = wanted / picture;
        Rect::from_min_max(pos2((1.0 - width) / 2.0, 0.0), pos2((1.0 + width) / 2.0, 1.0))
    } else {
        let height = picture / wanted;
        Rect::from_min_max(pos2(0.0, (1.0 - height) / 2.0), pos2(1.0, (1.0 + height) / 2.0))
    }
}

fn wrapped(text: &str, font: FontId, colour: Color32, width: f32, rows: usize) -> LayoutJob {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, colour));
    job.wrap = TextWrapping {
        max_width: width.max(1.0),
        max_rows: rows,
        break_anywhere: rows == 1,
        overflow_character: Some('…'),
    };
    job
}

/// Light on black whatever the palette, as it lies on a cover.
fn paint_badge(painter: &egui::Painter, cover: Rect, text: &str) {
    const BADGE_TEXT: Color32 = Color32::from_gray(230);
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(12.5), BADGE_TEXT);
    let size = galley.size() + vec2(10.0, 4.0);
    let badge = Rect::from_min_size(pos2(cover.right() - size.x - 6.0, cover.top() + 6.0), size);
    painter.rect_filled(badge, CornerRadius::same(4), Color32::from_black_alpha(190));
    painter.galley(badge.min + vec2(5.0, 2.0), galley, BADGE_TEXT);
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
fn card_job(record: &Record, width: f32) -> LayoutJob {
    let font = FontId::proportional(12.0);
    let line = card_line(record);
    let (status, rest) = line.split_at(line.find(" · ").unwrap_or(line.len()));
    let mut job = wrapped(status, font.clone(), status_colour(record.status), width, 1);
    job.append(rest, 0.0, TextFormat::simple(font, MUTED.get()));
    job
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

/// Lets go of the covers shown far from the screen. A cover that failed is
/// kept, so it is not fetched again and again.
fn keep_near(covers: &mut HashMap<String, CoverState>, near: &HashSet<&str>) {
    covers.retain(|url, state| matches!(state, CoverState::Failed) || near.contains(url.as_str()));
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
    fn a_wide_cover_is_cut_at_the_sides_and_a_tall_one_at_the_top_and_bottom() {
        let wide = filling(vec2(200.0, 100.0), vec2(100.0, 100.0));
        assert_eq!((wide.left(), wide.right(), wide.top(), wide.bottom()), (0.25, 0.75, 0.0, 1.0));
        let tall = filling(vec2(100.0, 400.0), vec2(100.0, 200.0));
        assert_eq!((tall.left(), tall.top(), tall.bottom()), (0.0, 0.25, 0.75));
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
        let job = card_job(&record, 150.0);
        assert_eq!(job.text, card_line(&record));
        let parts: Vec<_> = job
            .sections
            .iter()
            .map(|part| (&job.text[part.byte_range.start.0..part.byte_range.end.0], part.format.color))
            .collect();
        assert_eq!(parts, [("current", status_colour(Some(Status::Current))), (" · 120/412", MUTED.get())]);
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
        let ctx = Context::default();
        let texture =
            |name: &str| CoverState::Shown(ctx.load_texture(name, ColorImage::example(), TextureOptions::LINEAR));
        let mut covers = HashMap::from([
            ("near".to_owned(), texture("near")),
            ("far".to_owned(), texture("far")),
            ("bad".to_owned(), CoverState::Failed),
        ]);
        keep_near(&mut covers, &HashSet::from(["near"]));
        let mut kept: Vec<&str> = covers.keys().map(String::as_str).collect();
        kept.sort();
        assert_eq!(kept, ["bad", "near"]);
    }
}
