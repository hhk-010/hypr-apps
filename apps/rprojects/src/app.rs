//! The window: a header with the counts, one rounded row per project with its
//! branch, its counts and its Claude Code sessions, and the viewers' status
//! line and key hints along the bottom, drawn with GPUI as rTasks is. It owns
//! all state through `Board`; the pool's threads run git, tmux and Hyprland
//! and answer through `Reply`, waking the window through a channel it awaits.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, AnyElement, ClickEvent, Context, Div, FocusHandle, FontWeight, KeyDownEvent, Rgba,
    ScrollStrategy, UniformListScrollHandle, Window, div, ease_out_quint, px, rgb, uniform_list,
};
use viewer::bars::{FOOTER_HEIGHT, PADDING, STATUS_HEIGHT};
use viewer::gpui::{Status, faded, hint_row, note, status_line};
use viewer::keys::{Key, LineOutcome, TypedLine};
use viewer::palette::{ACCENT, BACKGROUND, BAR, EDGE, MUTED, PROBLEM, SELECTED, TEXT};

use crate::agents::Activity;
use crate::board::{self, Board, Row};
use crate::config::Config;
use crate::footer::{self, Context as Hints};
use crate::keys::{Action, Input, Keys, input_of};
use crate::open::Act;
use crate::paths;
use crate::pool::{Pool, Reply, Request};

/// A read older than this is redone when the window comes back into view.
const STALE: Duration = Duration::from_secs(15);
const HEADER_HEIGHT: f32 = 44.0;
const ROW: f32 = 60.0;
/// Between a row's card and the next.
const ROW_GAP: f32 = 4.0;
const LIST_MARGIN: f32 = 8.0;
/// How long the selection takes to settle on a row.
const SELECTION_EASE: Duration = Duration::from_millis(160);

/// The colours the viewers' palette has no name for, from the same Tokyo
/// Night family.
const WAITING: u32 = 0xff9e64;
const WORKING: u32 = 0x9ece6a;
const CHANGED: u32 = 0xe0af68;
const BEHIND: u32 = 0xbb9af7;
const CLEAN: u32 = 0x73daca;

enum Message {
    Note(String),
    Problem(String),
}

/// The pool's two ends, and its wake-ups.
pub struct Threads {
    pub pool: Pool,
    pub replies: Receiver<Reply>,
    pub woken: async_channel::Receiver<()>,
}

pub struct ProjectsWindow {
    config: Config,
    /// Read again when the window is shown, if it changed: the running copy
    /// may stay up for days.
    config_file: settings::Watched,
    pool: Pool,
    replies: Receiver<Reply>,
    board: Board,
    home: PathBuf,
    /// The search kept after Enter; the list shows its results until Escape.
    query: String,
    line: Option<TypedLine<()>>,
    keys: Keys,
    /// The place in the rows shown, not in the board.
    cursor: usize,
    /// Counts the cursor's moves, so each one eases the selection in anew.
    moves: usize,
    scroll: UniformListScrollHandle,
    scroll_to_cursor: bool,
    message: Option<Message>,
    /// When the projects were last looked for, and whether that is under way.
    read_at: Option<Instant>,
    finding: bool,
    /// `F` is under way: the note when the last fetch answers.
    fetching_all: Option<Vec<String>>,
    rows_on_screen: usize,
    focus: FocusHandle,
}

impl ProjectsWindow {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        (config, config_problem): (Config, Option<String>),
        threads: Threads,
        shows: Option<async_channel::Receiver<()>>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.read_config_again();
                this.refresh_if_stale(STALE);
                cx.notify();
            }
        })
        .detach();
        let woken = threads.woken;
        cx.spawn_in(window, async move |this, cx| {
            while woken.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.take_replies(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        if let Some(shows) = shows {
            cx.spawn_in(window, async move |this, cx| {
                while shows.recv().await.is_ok() {
                    // A start asked for the window: what it shows should be now's.
                    let shown = this.update(cx, |this, cx| {
                        this.read_config_again();
                        this.refresh_if_stale(Duration::from_secs(2));
                        cx.notify();
                    });
                    if shown.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        let mut this = Self {
            config,
            config_file: settings::Watched::new(paths::config_file()),
            pool: threads.pool,
            replies: threads.replies,
            board: Board::default(),
            home: paths::home(),
            query: String::new(),
            line: None,
            keys: Keys::default(),
            cursor: 0,
            moves: 0,
            scroll: UniformListScrollHandle::new(),
            scroll_to_cursor: true,
            message: config_problem.map(Message::Problem),
            read_at: None,
            finding: false,
            fetching_all: None,
            rows_on_screen: 8,
            focus,
        };
        this.refresh();
        this
    }

    /// Looks for the projects again; each is read once found.
    fn refresh(&mut self) {
        if !self.finding {
            self.finding = true;
            self.read_at = Some(Instant::now());
            self.pool.send(Request::Find);
        }
    }

    /// An edited config applies at once: the projects are looked for again
    /// under its roots, and the status line says it was read. Only the number
    /// of threads waits for the next start.
    fn read_config_again(&mut self) {
        let Some((config, problem)) = self.config_file.read_again(crate::config::load) else { return };
        self.pool.configure(crate::pool::Setup::of(&config));
        self.config = config;
        self.message = Some(match problem {
            Some(problem) => Message::Problem(problem),
            None => Message::Note("config.toml read again".to_owned()),
        });
        self.read_at = None;
        self.refresh();
    }

    fn refresh_if_stale(&mut self, stale: Duration) {
        if self.read_at.is_none_or(|at| at.elapsed() > stale) {
            self.refresh();
        }
    }

    // ── Replies ──────────────────────────────────────────────────────────

    fn take_replies(&mut self, cx: &mut Context<Self>) {
        while let Ok(reply) = self.replies.try_recv() {
            self.take_reply(reply);
        }
        cx.notify();
    }

    fn take_reply(&mut self, reply: Reply) {
        match reply {
            Reply::Found(found) => {
                self.finding = false;
                // The selection stays on its project, wherever that is now.
                let selected = self.selected().map(|row| row.project.folder.clone());
                self.board.take_found(found, &self.home);
                if let Some(folder) = selected
                    && let Some(at) =
                        self.shown().iter().position(|&index| self.board.rows[index].project.folder == folder)
                {
                    self.cursor = at;
                }
                for (folder, generation) in self.board.start_reads() {
                    self.pool.send(Request::Read { folder, generation });
                }
            }
            Reply::Read { folder, generation, result } => {
                if let Some((folder, generation)) = self.board.take_read(&folder, generation, result) {
                    self.pool.send(Request::Read { folder, generation });
                }
            }
            Reply::Fetched { folder, result } => {
                let name =
                    self.board.rows.iter().find(|row| row.project.folder == folder).map(|row| row.project.name.clone());
                let failed = result.as_ref().err().cloned();
                if let Some(index) = self.board.take_fetched(&folder, result)
                    && let Some((folder, generation)) = self.board.start_read(index)
                {
                    self.pool.send(Request::Read { folder, generation });
                }
                let name = name.unwrap_or_default();
                match &mut self.fetching_all {
                    Some(failures) => {
                        if failed.is_some() {
                            failures.push(name);
                        }
                        if self.board.summary().fetching == 0 {
                            let failures = self.fetching_all.take().unwrap_or_default();
                            self.message = Some(match failures.len() {
                                0 => Message::Note("Fetched every project".to_owned()),
                                _ => Message::Problem(format!("Could not fetch {}", failures.join(", "))),
                            });
                        }
                    }
                    None => {
                        self.message = Some(match failed {
                            Some(problem) => Message::Problem(format!("Could not fetch {name}: {problem}")),
                            None => Message::Note(format!("Fetched {name}")),
                        });
                    }
                }
            }
            Reply::Acted(Ok(note)) => self.message = Some(Message::Note(note)),
            Reply::Acted(Err(problem)) => self.message = Some(Message::Problem(problem)),
            Reply::Agents(sessions) => self.board.take_sessions(sessions),
        }
    }

    // ── What is on screen ────────────────────────────────────────────────

    fn searching(&self) -> &str {
        match &self.line {
            Some(line) => &line.text,
            None => &self.query,
        }
    }

    /// The board's rows the search lets through.
    fn shown(&self) -> Vec<usize> {
        self.board.matching(self.searching())
    }

    fn selected(&self) -> Option<&Row> {
        self.shown().get(self.cursor).map(|&index| &self.board.rows[index])
    }

    fn selected_index(&self) -> Option<usize> {
        self.shown().get(self.cursor).copied()
    }

    // ── Keys ─────────────────────────────────────────────────────────────

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = input_of(&event.keystroke) else { return };
        cx.stop_propagation();
        if self.line.is_some() {
            self.type_into_line(input, cx);
        } else {
            let keys: Vec<Key> = match input {
                Input::Key(key) => vec![key],
                // Space is a key of its own, where Shift+Space can be told apart.
                Input::Text(text) => text.chars().filter(|character| *character != ' ').map(Key::Char).collect(),
                Input::Paste => Vec::new(),
            };
            for key in keys {
                if let Some(action) = self.keys.press(key) {
                    self.act(action, window);
                }
            }
        }
        cx.notify();
    }

    fn type_into_line(&mut self, input: Input, cx: &mut Context<Self>) {
        // While searching, the list still moves under the line.
        let step = match &input {
            Input::Key(Key::Ctrl('j' | 'n') | Key::Down) => Some(1),
            Input::Key(Key::Ctrl('k' | 'p') | Key::Up) => Some(-1),
            _ => None,
        };
        if let Some(step) = step {
            return self.move_to(self.cursor.saturating_add_signed(step));
        }
        let pasted = match input {
            Input::Paste => cx.read_from_clipboard().and_then(|item| item.text()),
            _ => None,
        };
        let Some(line) = &mut self.line else { return };
        let outcome = match input {
            Input::Text(text) => {
                line.type_text(&text);
                LineOutcome::Typing
            }
            Input::Key(Key::Space | Key::ShiftSpace) => {
                line.type_text(" ");
                LineOutcome::Typing
            }
            Input::Paste => {
                line.type_text(&pasted.unwrap_or_default().replace(['\r', '\n'], " "));
                LineOutcome::Typing
            }
            Input::Key(key) => line.press(key),
        };
        match outcome {
            LineOutcome::Typing => self.move_to(0),
            LineOutcome::Cancelled => {
                self.line = None;
                self.query.clear();
                self.move_to(0);
            }
            LineOutcome::Entered => {
                self.query = self.line.take().map(|line| line.text).unwrap_or_default();
            }
        }
    }

    fn move_to(&mut self, at: usize) {
        let at = at.min(self.shown().len().saturating_sub(1));
        if at != self.cursor {
            self.moves += 1;
        }
        self.cursor = at;
        self.scroll_to_cursor = true;
    }

    fn act(&mut self, action: Action, window: &mut Window) {
        let last = self.shown().len().saturating_sub(1);
        match action {
            Action::Move(step) => self.move_to(self.cursor.saturating_add_signed(step as isize)),
            Action::HalfPage(direction) => {
                let step = (self.rows_on_screen / 2).max(1) as isize * direction as isize;
                self.move_to(self.cursor.saturating_add_signed(step));
            }
            Action::First => self.move_to(0),
            Action::Last => self.move_to(last),
            Action::GoTo(row) => self.move_to(row.saturating_sub(1)),
            Action::Search => {
                self.message = None;
                self.line = Some(TypedLine { kind: (), text: self.query.clone() });
            }
            Action::Open => {
                if let Some(row) = self.selected() {
                    let (session, folder) = (row.project.session.clone(), row.project.folder.display().to_string());
                    self.message = Some(Message::Note(format!("Opening {session}…")));
                    self.pool.send(Request::Act(Act::Open { session, folder }));
                }
            }
            Action::Agent => {
                let Some(row) = self.selected() else { return };
                let (name, session) = (row.project.name.clone(), row.agent().cloned());
                match session {
                    Some(session) => {
                        self.message = Some(Message::Note(format!("Going to {}…", session.name)));
                        self.pool.send(Request::Act(Act::GoTo(session)));
                    }
                    None => self.message = Some(Message::Problem(format!("{name} has no Claude Code session"))),
                }
            }
            Action::NextWaiting => match board::next_waiting(&self.board, &self.shown(), self.cursor) {
                Some(at) => self.move_to(at),
                None => self.message = Some(Message::Note("No session is waiting".to_owned())),
            },
            Action::Fetch => {
                if let Some(index) = self.selected_index()
                    && let Some(folder) = self.board.start_fetch(index)
                {
                    self.message = Some(Message::Note(format!("Fetching {}…", self.board.rows[index].project.name)));
                    self.pool.send(Request::Fetch { folder });
                }
            }
            Action::FetchAll => {
                let folders: Vec<PathBuf> =
                    (0..self.board.rows.len()).filter_map(|index| self.board.start_fetch(index)).collect();
                if !folders.is_empty() {
                    self.fetching_all = Some(self.fetching_all.take().unwrap_or_default());
                    self.message = Some(Message::Note(format!("Fetching {} projects…", folders.len())));
                }
                for folder in folders {
                    self.pool.send(Request::Fetch { folder });
                }
            }
            Action::Refresh => {
                self.message = None;
                self.refresh();
            }
            Action::Quit => window.remove_window(),
            Action::Escape => {
                if self.query.is_empty() && self.message.is_none() {
                    window.remove_window();
                } else {
                    self.query.clear();
                    self.message = None;
                    self.move_to(0);
                }
            }
        }
    }

    // ── Drawing ──────────────────────────────────────────────────────────

    fn header(&self) -> Div {
        let summary = self.board.summary();
        let mut counts = div().flex().flex_row().items_center().gap(px(8.0)).text_size(px(12.0));
        let busy = summary.reading + summary.fetching;
        if self.finding || busy > 0 {
            let doing = match (summary.fetching, summary.reading) {
                (0, _) if self.finding && busy == 0 => "looking…".to_owned(),
                (0, reading) => format!("reading {reading}…"),
                (fetching, _) => format!("fetching {fetching}…"),
            };
            counts = counts.child(div().text_color(rgb(MUTED)).child(doing));
        }
        if summary.waiting > 0 {
            counts = counts.child(pill(format!("● {} waiting", summary.waiting), WAITING));
        }
        if summary.with_work > 0 {
            counts = counts.child(pill(format!("{} with work", summary.with_work), CHANGED));
        }
        if summary.behind > 0 {
            counts = counts.child(pill(format!("{} behind", summary.behind), BEHIND));
        }
        let noun = if summary.projects == 1 { "project" } else { "projects" };
        counts = counts.child(div().text_color(rgb(MUTED)).child(format!("{} {noun}", summary.projects)));
        div()
            .flex_none()
            .h(px(HEADER_HEIGHT))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px(px(PADDING + 8.0))
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(div().text_size(px(15.0)).font_weight(FontWeight::SEMIBOLD).child("Projects"))
            .child(counts)
    }

    fn list(&self, count: usize, cx: &mut Context<Self>) -> impl IntoElement {
        uniform_list(
            "projects",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| {
                let shown = this.shown();
                range.filter_map(|at| Some(this.row(at, &this.board.rows[*shown.get(at)?], cx))).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .px(px(LIST_MARGIN))
        .py(px(LIST_MARGIN))
    }

    /// One project: its name and branch, its counts and its sessions on the
    /// right, and under them its folder and its last commit.
    fn row(&self, at: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let selected = at == self.cursor;
        let waiting = row.waiting();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());

        let mut first = div().flex().flex_row().items_center().gap(px(8.0)).child(
            div().flex_none().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).child(row.project.name.clone()),
        );
        if let Some(state) = row.state() {
            first = first.child(
                div()
                    .flex_none()
                    .px(px(6.0))
                    .rounded(px(4.0))
                    .bg(faded(ACCENT, 0.12))
                    .text_size(px(11.5))
                    .text_color(rgb(ACCENT))
                    .child(state.branch.clone()),
            );
        }
        first = first.child(div().flex_1());
        let mut badges = div().flex_none().flex().flex_row().items_center().gap(px(10.0)).text_size(px(12.0));
        if row.fetching {
            badges = badges.child(div().text_color(rgb(MUTED)).child("fetching…"));
        }
        match &row.git {
            None => badges = badges.child(div().text_color(rgb(MUTED)).child("reading…")),
            Some(Err(_)) => badges = badges.child(div().text_color(rgb(PROBLEM)).child("can't read")),
            Some(Ok(state)) => {
                if state.changed > 0 {
                    badges = badges.child(div().text_color(rgb(CHANGED)).child(format!("{} changed", state.changed)));
                }
                if state.unpushed > 0 {
                    badges = badges.child(div().text_color(rgb(ACCENT)).child(format!("↑{}", state.unpushed)));
                }
                if state.behind() > 0 {
                    badges = badges.child(div().text_color(rgb(BEHIND)).child(format!("↓{}", state.behind())));
                }
                if !state.has_work() && state.behind() == 0 {
                    badges = badges.child(div().text_color(faded(CLEAN, 0.8)).child("clean"));
                }
            }
        }
        if let Some(activity) = row.activity() {
            let colour = match activity {
                Activity::Waiting => WAITING,
                Activity::Working => WORKING,
                Activity::Done => ACCENT,
                Activity::Idle => MUTED,
            };
            let more = match row.sessions.len() {
                1 => String::new(),
                count => format!(" +{}", count - 1),
            };
            badges = badges.child(pill(format!("● Claude {}{more}", activity.name()), colour));
        }
        first = first.child(badges);

        let mut second = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .overflow_hidden()
            .text_size(px(11.5))
            .text_color(rgb(MUTED))
            .child(div().flex_none().child(row.shown_folder.clone()));
        match &row.git {
            Some(Err(problem)) => {
                second =
                    second.child(div().flex_1().min_w_0().truncate().text_color(rgb(PROBLEM)).child(problem.clone()));
            }
            Some(Ok(state)) => match &state.last_commit {
                Some(commit) => {
                    let when = board::ago(now.saturating_sub(commit.at));
                    second = second.child(div().flex_none().child(when)).child(
                        div().flex_1().min_w_0().truncate().text_color(faded(TEXT, 0.6)).child(commit.subject.clone()),
                    );
                }
                // A repository just made with `git init`.
                None => second = second.child(div().flex_none().child("no commits yet")),
            },
            None => {}
        }
        // A repository git cannot read fails its fetch for the same reason, said once.
        let read_problem = row.git.as_ref().and_then(|git| git.as_ref().err());
        if let Some(problem) = row.fetch_problem.as_ref().filter(|&problem| Some(problem) != read_problem) {
            second = second
                .child(div().flex_none().max_w(px(260.0)).truncate().text_color(rgb(PROBLEM)).child(problem.clone()));
        }

        // A waiting session's project keeps a bar of its colour down its left.
        let edge = div().flex_none().w(px(3.0)).h(px(32.0)).rounded_full().when(waiting, |edge| edge.bg(rgb(WAITING)));
        let card = div()
            .id(("card", at))
            .h(px(ROW - ROW_GAP))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .pl(px(6.0))
            .pr(px(14.0))
            .rounded(px(8.0))
            .when(waiting && !selected, |card| card.bg(faded(WAITING, 0.07)))
            .when(!selected, |card| card.hover(|style| style.bg(faded(SELECTED, 0.5))))
            .child(edge)
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.0)).child(first).child(second))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.move_to(at);
                if event.click_count() >= 2 {
                    this.act(Action::Open, window);
                }
                cx.notify();
            }));
        let card = if selected {
            // The selection eases in on the row it moved to; no key waits for it.
            card.with_animation(
                ("selected", self.moves),
                Animation::new(SELECTION_EASE).with_easing(ease_out_quint()),
                move |card, delta| {
                    card.bg(mixed(
                        if waiting { faded(WAITING, 0.07) } else { faded(SELECTED, 0.0) },
                        rgb(SELECTED),
                        delta,
                    ))
                },
            )
            .into_any_element()
        } else {
            card.into_any_element()
        };
        div().h(px(ROW)).w_full().pb(px(ROW_GAP)).child(card).into_any_element()
    }

    fn status(&self, count: usize) -> Status {
        let right = if count > 0 { format!("{} / {count}", (self.cursor + 1).min(count)) } else { String::new() };
        if let Some(line) = &self.line {
            return Status { left: format!("/{}", line.text), colour: TEXT, typing: true, right };
        }
        if let Some(message) = &self.message {
            let (left, colour) = match message {
                Message::Note(text) => (text.clone(), TEXT),
                Message::Problem(text) => (text.clone(), PROBLEM),
            };
            return Status { left, colour, typing: false, right };
        }
        if let Some(problem) = &self.board.agents_problem {
            return Status { left: problem.clone(), colour: PROBLEM, typing: false, right };
        }
        let left = match self.query.as_str() {
            "" => self.selected().map(|row| format!("tmux session {}", row.project.session)).unwrap_or_default(),
            query => format!("Search: {query}"),
        };
        Status { left: format!("{left}{}", self.keys.waiting()), colour: MUTED, typing: false, right }
    }

    fn hints(&self, count: usize) -> Hints {
        if self.line.is_some() {
            Hints::Searching
        } else if count == 0 {
            Hints::Empty
        } else if self.selected().is_some_and(|row| row.agent().is_some()) {
            Hints::WithSession
        } else {
            Hints::Projects
        }
    }

    /// The middle of the window, under which the bars sit.
    fn view(&self, count: usize, cx: &mut Context<Self>) -> AnyElement {
        if count > 0 {
            return self.list(count, cx).into_any_element();
        }
        if !self.board.found {
            return note("Looking for projects…", MUTED);
        }
        if self.board.rows.is_empty() {
            let roots = self.config.projects.roots.join(", ");
            return note(format!("No git repositories in {roots}"), MUTED);
        }
        note("No project matches", MUTED)
    }
}

impl Render for ProjectsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.shown().len();
        self.cursor = self.cursor.min(count.saturating_sub(1));
        let size = window.viewport_size();
        let view_height = size.height.as_f32() - HEADER_HEIGHT - STATUS_HEIGHT - FOOTER_HEIGHT - 2.0 * LIST_MARGIN;
        self.rows_on_screen = (view_height / ROW).floor().max(1.0) as usize;
        if self.scroll_to_cursor {
            self.scroll.scroll_to_item(self.cursor, ScrollStrategy::Nearest);
            self.scroll_to_cursor = false;
        }
        let status = self.status(count);
        let hints = footer::hints(self.hints(count));
        let view = self.view(count, cx);
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .child(self.header())
            .child(div().flex_1().min_h_0().child(view))
            .child(status_line(status))
            .child(hint_row(&hints, window).bg(rgb(BAR)))
    }
}

/// A count or a state in a rounded tint of its colour.
fn pill(text: String, colour: u32) -> Div {
    div()
        .flex_none()
        .px(px(7.0))
        .py(px(1.0))
        .rounded(px(9.0))
        .bg(faded(colour, 0.14))
        .text_size(px(11.5))
        .text_color(rgb(colour))
        .child(text)
}

/// The colour `delta` of the way from `from` to `to`.
fn mixed(from: Rgba, to: Rgba, delta: f32) -> Rgba {
    let delta = delta.clamp(0.0, 1.0);
    let mix = |a: f32, b: f32| a + (b - a) * delta;
    Rgba { r: mix(from.r, to.r), g: mix(from.g, to.g), b: mix(from.b, to.b), a: mix(from.a, to.a) }
}
