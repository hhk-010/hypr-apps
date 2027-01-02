//! The window: a header with the plan's limits and the counts, one rounded row
//! per project with its branch and its counts, its Claude Code sessions on
//! thinner lines under it, and the viewers' status line and key hints along
//! the bottom, drawn with GPUI as rTasks is. It owns
//! all state through `Board`; the pool's threads run git, tmux and Hyprland
//! and answer through `Reply`, waking the window through a channel it awaits.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, AnyElement, ClickEvent, Context, Div, FocusHandle, FontWeight, KeyDownEvent, Rgba,
    ScrollHandle, Stateful, Window, div, ease_out_quint, px, relative, rgb,
};
use viewer::bars::{FOOTER_HEIGHT, PADDING, STATUS_HEIGHT};
use viewer::gpui::{Status, faded, hint_row, note, status_line};
use viewer::keys::{Key, LineOutcome, TypedLine};
use viewer::palette::{ACCENT, BACKGROUND, BAR, EDGE, Fixed, MUTED, PROBLEM, SELECTED, TEXT};

use crate::board::{self, Board, Line, Row, Subject};
use crate::footer::{self, Context as Hints};
use crate::keys::{Action, Input, Keys, input_of};
use crate::paths;
use crate::pool::{Pool, Reply, Request};
use agents::usage::{self, Level, Meter};
use agents::{Activity, Session};
use projects::config::Config;
use projects::open::Act;

/// A read older than this is redone when the window comes back into view.
const STALE: Duration = Duration::from_secs(15);
const HEADER_HEIGHT: f32 = 44.0;
const ROW: f32 = 60.0;
/// Between a row's card and the next.
const ROW_GAP: f32 = 4.0;
/// A session's line, and what is left under its card.
const SESSION: f32 = 30.0;
const SESSION_GAP: f32 = 2.0;
/// The heading over the sessions in no project.
const ELSEWHERE: f32 = 30.0;
const LIST_MARGIN: f32 = 8.0;
/// How often the ages and the meters are drawn again when nothing else is.
const AGES_EVERY: Duration = Duration::from_secs(15);
/// How long the selection takes to settle on a row.
const SELECTION_EASE: Duration = Duration::from_millis(160);

/// The colours the viewers' palette has no name for, from the same Tokyo
/// Night family.
const WAITING: Fixed = Fixed(0xff9e64);
const WORKING: Fixed = Fixed(0x9ece6a);
const CHANGED: Fixed = Fixed(0xe0af68);
const BEHIND: Fixed = Fixed(0xbb9af7);
const CLEAN: Fixed = Fixed(0x73daca);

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
    /// The place in the lines shown, not in the board.
    cursor: usize,
    /// Counts the cursor's moves, so each one eases the selection in anew.
    moves: usize,
    scroll: ScrollHandle,
    scroll_to_cursor: bool,
    message: Option<Message>,
    /// When the projects were last looked for, and whether that is under way.
    read_at: Option<Instant>,
    finding: bool,
    /// `F` is under way: the note when the last fetch answers.
    fetching_all: Option<Vec<String>>,
    /// The list's height, for the half pages.
    list_height: f32,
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
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(AGES_EVERY).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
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
            scroll: ScrollHandle::new(),
            scroll_to_cursor: true,
            message: config_problem.map(Message::Problem),
            read_at: None,
            finding: false,
            fetching_all: None,
            list_height: 480.0,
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
        let Some((config, problem)) = self.config_file.read_again(projects::config::load) else { return };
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
        // The selection stays on its project or session, wherever that is now:
        // sessions come and go by themselves while a key is on its way.
        let subject = self.selected().and_then(|line| self.board.subject(line));
        while let Ok(reply) = self.replies.try_recv() {
            self.take_reply(reply);
        }
        if let Some(subject) = subject {
            self.stay_on(&subject);
        }
        cx.notify();
    }

    fn take_reply(&mut self, reply: Reply) {
        match reply {
            Reply::Found(found) => {
                self.finding = false;
                self.board.take_found(found, &self.home);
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
            Reply::Agents(agents) => self.board.take_agents(agents),
        }
    }

    /// Puts the selection back on `subject` if its line moved. One that is
    /// gone leaves the selection on what took its place.
    fn stay_on(&mut self, subject: &Subject) {
        let lines = self.shown();
        let found = lines.iter().position(|&line| self.board.subject(line).as_ref() == Some(subject));
        let at = found.unwrap_or(self.cursor).min(lines.len().saturating_sub(1));
        if at != self.cursor {
            self.cursor = at;
            self.scroll_to_cursor = true;
        }
    }

    // ── What is on screen ────────────────────────────────────────────────

    fn searching(&self) -> &str {
        match &self.line {
            Some(line) => &line.text,
            None => &self.query,
        }
    }

    /// The board's lines the search lets through.
    fn shown(&self) -> Vec<Line> {
        self.board.lines(self.searching())
    }

    fn selected(&self) -> Option<Line> {
        self.shown().get(self.cursor).copied()
    }

    /// The project the selection is on or under.
    fn selected_row(&self) -> Option<&Row> {
        self.selected().and_then(|line| self.board.row_of(line)).map(|index| &self.board.rows[index])
    }

    /// The session the selection is on.
    fn selected_session(&self) -> Option<&Session> {
        self.selected().and_then(|line| self.board.session(line))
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
        let Some(line) = &mut self.line else { return };
        let outcome = line.take_input(input, || cx.read_from_clipboard().and_then(|item| item.text()));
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
                let lines = self.shown();
                let heights: Vec<f32> = (0..lines.len()).map(|at| height(&lines, at)).collect();
                let to = (0..direction.unsigned_abs().min(lines.len() as u32))
                    .fold(self.cursor, |at, _| board::half_page(&heights, at, direction, self.list_height));
                self.move_to(to);
            }
            Action::First => self.move_to(0),
            Action::Last => self.move_to(last),
            Action::GoTo(row) => self.move_to(row.saturating_sub(1)),
            Action::Search => {
                self.message = None;
                self.line = Some(TypedLine { kind: (), text: self.query.clone() });
            }
            Action::Open => {
                if let Some(session) = self.selected_session().cloned() {
                    self.go_to(session);
                } else if let Some(row) = self.selected_row() {
                    let (session, folder) = (row.project.session.clone(), row.project.folder.display().to_string());
                    self.message = Some(Message::Note(format!("Opening {session}…")));
                    self.pool.send(Request::Act(Act::Open { session, folder }));
                }
            }
            Action::Agent => {
                if let Some(session) = self.selected_session().cloned() {
                    self.go_to(session);
                } else if let Some(row) = self.selected_row() {
                    match row.agent().cloned() {
                        Some(session) => self.go_to(session),
                        None => {
                            let problem = format!("{} has no Claude Code session", row.project.name);
                            self.message = Some(Message::Problem(problem));
                        }
                    }
                }
            }
            Action::Forget => match self.selected_session().cloned() {
                Some(session) => {
                    self.message = Some(Message::Note(format!("Forgetting {}…", session.name)));
                    self.pool.send(Request::Act(Act::Forget(session)));
                }
                None => self.message = Some(Message::Note("x forgets a session: select one first".to_owned())),
            },
            Action::NextWaiting => match board::next_waiting(&self.board, &self.shown(), self.cursor) {
                Some(at) => self.move_to(at),
                None => self.message = Some(Message::Note("No session is waiting".to_owned())),
            },
            Action::Fetch => {
                if let Some(index) = self.selected().and_then(|line| self.board.row_of(line))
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

    fn go_to(&mut self, session: Session) {
        self.message = Some(Message::Note(format!("Going to {}…", session.name)));
        self.pool.send(Request::Act(Act::GoTo(session)));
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
            counts = counts.child(div().text_color(rgb(MUTED.get())).child(doing));
        }
        if summary.waiting > 0 {
            counts = counts.child(pill(format!("● {} waiting", summary.waiting), WAITING.get()));
        }
        if summary.with_work > 0 {
            counts = counts.child(pill(format!("{} with work", summary.with_work), CHANGED.get()));
        }
        if summary.behind > 0 {
            counts = counts.child(pill(format!("{} behind", summary.behind), BEHIND.get()));
        }
        let title = match summary.projects {
            0 => "Projects".to_owned(),
            1 => "1 project".to_owned(),
            count => format!("{count} projects"),
        };
        let meters = usage::meters(self.board.usage(), &chrono::Local::now());
        // In a narrow window the meters are cut short before the counts are.
        let meters = div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(18.0))
            .children(meters.iter().map(meter));
        div()
            .flex_none()
            .h(px(HEADER_HEIGHT))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(22.0))
            .px(px(PADDING + 8.0))
            .border_b_1()
            .border_color(rgb(EDGE.get()))
            .child(div().flex_none().text_size(px(15.0)).font_weight(FontWeight::SEMIBOLD).child(title))
            .child(meters)
            .child(counts.flex_none())
    }

    fn list(&self, lines: &[Line], cx: &mut Context<Self>) -> impl IntoElement {
        let mut children = Vec::with_capacity(lines.len());
        for (at, &line) in lines.iter().enumerate() {
            children.push(match line {
                Line::Project(row) => self.row(at, &self.board.rows[row], cx),
                Line::Session { row, .. } => {
                    let Some(session) = self.board.session(line) else { continue };
                    let session = self.session_line(at, session, row.is_none(), cx);
                    if heads_elsewhere(lines, at) {
                        let heading = div()
                            .h(px(ELSEWHERE))
                            .flex()
                            .items_end()
                            .pl(px(19.0))
                            .pb(px(5.0))
                            .text_size(px(11.5))
                            .text_color(rgb(MUTED.get()))
                            .child("Elsewhere");
                        div().flex_none().child(heading).child(session).into_any_element()
                    } else {
                        session
                    }
                }
            });
        }
        div()
            .id("projects")
            .size_full()
            .flex()
            .flex_col()
            .px(px(LIST_MARGIN))
            .py(px(LIST_MARGIN))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(children)
    }

    /// One Claude Code session, under its project: what it is doing, its name
    /// and its last prompt, or its folder when it is in no project.
    fn session_line(&self, at: usize, session: &Session, elsewhere: bool, cx: &mut Context<Self>) -> AnyElement {
        let (mark, colour) = match session.state {
            Activity::Waiting => ("●", WAITING.get()),
            Activity::Working => ("◐", WORKING.get()),
            Activity::Done => ("✓", ACCENT.get()),
            Activity::Idle => ("○", MUTED.get()),
        };
        let waiting = session.state == Activity::Waiting;
        let since = unix_now().saturating_sub(session.at / 1000);
        let state = div()
            .flex_none()
            .flex()
            .flex_row()
            .gap(px(8.0))
            .child(div().text_color(rgb(colour)).child(session.state.name()))
            .child(div().text_color(rgb(MUTED.get())).child(board::ago(since)));
        let mut line = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .text_size(px(12.0))
            .child(div().flex_none().w(px(14.0)).text_color(rgb(colour)).child(mark))
            .child(div().flex_none().max_w(px(260.0)).truncate().child(session.name.clone()));
        if elsewhere {
            let folder = self.board.shown_folder(session);
            line = line.child(div().flex_none().max_w(px(260.0)).truncate().text_color(rgb(MUTED.get())).child(folder));
        }
        let prompt = session.prompt.clone().unwrap_or_default();
        let line = line
            .child(div().flex_1().min_w_0().truncate().text_color(faded(TEXT.get(), 0.6)).child(prompt))
            .child(state);
        let edge =
            div().flex_none().w(px(3.0)).h(px(16.0)).rounded_full().when(waiting, |edge| edge.bg(rgb(WAITING.get())));
        let card = div()
            .id(("line", at))
            .h(px(SESSION - SESSION_GAP))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(24.0))
            .pl(px(6.0))
            .pr(px(14.0))
            .rounded(px(6.0))
            .child(edge)
            .child(line);
        div()
            .flex_none()
            .h(px(SESSION))
            .w_full()
            .pb(px(SESSION_GAP))
            .child(self.card(at, waiting, card, cx))
            .into_any_element()
    }

    /// What every line's card does alike: its tint when it waits, the click
    /// and double click, and the selection easing in.
    fn card(&self, at: usize, waiting: bool, card: Stateful<Div>, cx: &mut Context<Self>) -> AnyElement {
        let selected = at == self.cursor;
        let card = card
            .when(waiting && !selected, |card| card.bg(faded(WAITING.get(), 0.07)))
            .when(!selected, |card| card.hover(|style| style.bg(faded(SELECTED.get(), 0.5))))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.move_to(at);
                if event.click_count() >= 2 {
                    this.act(Action::Open, window);
                }
                cx.notify();
            }));
        if !selected {
            return card.into_any_element();
        }
        // The selection eases in on the line it moved to; no key waits for it.
        card.with_animation(
            ("selected", self.moves),
            Animation::new(SELECTION_EASE).with_easing(ease_out_quint()),
            move |card, delta| {
                let from = if waiting { faded(WAITING.get(), 0.07) } else { faded(SELECTED.get(), 0.0) };
                card.bg(mixed(from, rgb(SELECTED.get()), delta))
            },
        )
        .into_any_element()
    }

    /// One project: its name and branch, its counts on the right, and under
    /// them its folder and its last commit.
    fn row(&self, at: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let now = unix_now();
        let mut first = div().flex().flex_row().items_center().gap(px(8.0)).child(
            div().flex_none().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).child(row.project.name.clone()),
        );
        if let Some(state) = row.state() {
            first = first.child(
                div()
                    .flex_none()
                    .px(px(6.0))
                    .rounded(px(4.0))
                    .bg(faded(ACCENT.get(), 0.12))
                    .text_size(px(11.5))
                    .text_color(rgb(ACCENT.get()))
                    .child(state.branch.clone()),
            );
        }
        first = first.child(div().flex_1());
        let mut badges = div().flex_none().flex().flex_row().items_center().gap(px(10.0)).text_size(px(12.0));
        if row.fetching {
            badges = badges.child(div().text_color(rgb(MUTED.get())).child("fetching…"));
        }
        match &row.git {
            None => badges = badges.child(div().text_color(rgb(MUTED.get())).child("reading…")),
            Some(Err(_)) => badges = badges.child(div().text_color(rgb(PROBLEM.get())).child("can't read")),
            Some(Ok(state)) => {
                if state.changed > 0 {
                    badges =
                        badges.child(div().text_color(rgb(CHANGED.get())).child(format!("{} changed", state.changed)));
                }
                if state.unpushed > 0 {
                    badges = badges.child(div().text_color(rgb(ACCENT.get())).child(format!("↑{}", state.unpushed)));
                }
                if state.behind() > 0 {
                    badges = badges.child(div().text_color(rgb(BEHIND.get())).child(format!("↓{}", state.behind())));
                }
                if !state.has_work() && state.behind() == 0 {
                    badges = badges.child(div().text_color(faded(CLEAN.get(), 0.8)).child("clean"));
                }
            }
        }
        first = first.child(badges);

        let mut second = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .overflow_hidden()
            .text_size(px(11.5))
            .text_color(rgb(MUTED.get()))
            .child(div().flex_none().child(row.shown_folder.clone()));
        match &row.git {
            Some(Err(problem)) => {
                second = second
                    .child(div().flex_1().min_w_0().truncate().text_color(rgb(PROBLEM.get())).child(problem.clone()));
            }
            Some(Ok(state)) => match &state.last_commit {
                Some(commit) => {
                    let when = board::ago(now.saturating_sub(commit.at));
                    second = second.child(div().flex_none().child(when)).child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(faded(TEXT.get(), 0.6))
                            .child(commit.subject.clone()),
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
            second = second.child(
                div().flex_none().max_w(px(260.0)).truncate().text_color(rgb(PROBLEM.get())).child(problem.clone()),
            );
        }

        let card = div()
            .id(("line", at))
            .h(px(ROW - ROW_GAP))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .pl(px(19.0))
            .pr(px(14.0))
            .rounded(px(8.0))
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.0)).child(first).child(second));
        div().flex_none().h(px(ROW)).w_full().pb(px(ROW_GAP)).child(self.card(at, false, card, cx)).into_any_element()
    }

    fn status(&self, count: usize) -> Status {
        let right = if count > 0 { format!("{} / {count}", (self.cursor + 1).min(count)) } else { String::new() };
        if let Some(line) = &self.line {
            return Status { left: format!("/{}", line.text), colour: TEXT.get(), typing: true, right };
        }
        if let Some(message) = &self.message {
            let (left, colour) = match message {
                Message::Note(text) => (text.clone(), TEXT.get()),
                Message::Problem(text) => (text.clone(), PROBLEM.get()),
            };
            return Status { left, colour, typing: false, right };
        }
        if let Some(problem) = self.board.agents_problem() {
            return Status { left: problem, colour: PROBLEM.get(), typing: false, right };
        }
        let left = match self.query.as_str() {
            "" => match (self.selected_session(), self.selected_row()) {
                (Some(session), _) => format!("Claude Code in {}", self.board.shown_folder(session)),
                (None, Some(row)) => format!("tmux session {}", row.project.session),
                (None, None) => String::new(),
            },
            query => format!("Search: {query}"),
        };
        Status { left: format!("{left}{}", self.keys.waiting()), colour: MUTED.get(), typing: false, right }
    }

    fn hints(&self, count: usize) -> Hints {
        if self.line.is_some() {
            Hints::Searching
        } else if count == 0 {
            Hints::Empty
        } else if self.selected_session().is_some() {
            Hints::Session
        } else if self.selected_row().is_some_and(|row| row.agent().is_some()) {
            Hints::WithSession
        } else {
            Hints::Projects
        }
    }

    /// The middle of the window, under which the bars sit.
    fn view(&self, lines: &[Line], cx: &mut Context<Self>) -> AnyElement {
        if !lines.is_empty() {
            return self.list(lines, cx).into_any_element();
        }
        if !self.board.found {
            return note("Looking for projects…", MUTED.get());
        }
        if self.board.rows.is_empty() {
            let roots = self.config.projects.roots.join(", ");
            return note(format!("No git repositories in {roots}"), MUTED.get());
        }
        note("No project matches", MUTED.get())
    }
}

impl Render for ProjectsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        viewer::palette::refresh();
        let lines = self.shown();
        let count = lines.len();
        self.cursor = self.cursor.min(count.saturating_sub(1));
        let size = window.viewport_size();
        self.list_height = size.height.as_f32() - HEADER_HEIGHT - STATUS_HEIGHT - FOOTER_HEIGHT - 2.0 * LIST_MARGIN;
        if self.scroll_to_cursor {
            self.scroll.scroll_to_item(self.cursor);
            self.scroll_to_cursor = false;
        }
        let status = self.status(count);
        let hints = footer::hints(self.hints(count));
        let view = self.view(&lines, cx);
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BACKGROUND.get()))
            .font_family(viewer::gpui::font_family())
            .text_color(rgb(TEXT.get()))
            .child(self.header())
            .child(div().flex_1().min_h_0().child(view))
            .child(status_line(status))
            .child(hint_row(&hints, window).bg(rgb(BAR.get())))
    }
}

/// Whether the line at `at` is the first of the sessions in no project, which
/// has their heading over it.
fn heads_elsewhere(lines: &[Line], at: usize) -> bool {
    let elsewhere = |line: Option<&Line>| matches!(line, Some(Line::Session { row: None, .. }));
    elsewhere(lines.get(at)) && !(at > 0 && elsewhere(lines.get(at - 1)))
}

fn height(lines: &[Line], at: usize) -> f32 {
    match lines[at] {
        Line::Project(_) => ROW,
        Line::Session { .. } if heads_elsewhere(lines, at) => ELSEWHERE + SESSION,
        Line::Session { .. } => SESSION,
    }
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// One of the plan's limits: its name, how full it is, and when it resets.
fn meter(meter: &Meter) -> Div {
    let colour = match meter.level {
        Level::Calm => ACCENT.get(),
        Level::High => CHANGED.get(),
        Level::Full => PROBLEM.get(),
    };
    let filled = div().h_full().rounded_full().bg(rgb(colour)).w(relative(meter.percent as f32 / 100.0));
    div()
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .text_size(px(12.0))
        .child(div().text_color(rgb(MUTED.get())).child(meter.name))
        .child(div().w(px(44.0)).h(px(4.0)).rounded_full().overflow_hidden().bg(rgb(EDGE.get())).child(filled))
        .child(div().text_color(rgb(colour)).child(format!("{}%", meter.percent)))
        .child(div().text_color(rgb(MUTED.get())).child(format!("resets {}", meter.resets)))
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
