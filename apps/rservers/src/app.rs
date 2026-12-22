//! The window: a row per server with its state, what each is doing under it,
//! and the viewers' status line and key hints along the bottom, drawn with
//! GPUI. It owns all state; the worker's threads ask the servers and run the
//! commands, and wake the window through a channel it awaits.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, AnyElement, ClickEvent, Context, Div, FocusHandle, FontWeight, KeyDownEvent, Rgba,
    ScrollHandle, Window, div, ease_in_out, pulsating_between, px, relative, rgb,
};
use viewer::bars::{FOOTER_HEIGHT, STATUS_HEIGHT};
use viewer::gpui::{Status, faded, hint_row, note, ring, status_line};
use viewer::keys::{Key, LineOutcome};
use viewer::palette::{ACCENT, BACKGROUND, EDGE, MUTED, PROBLEM, SELECTED, TEXT};

use crate::board::{self, Kind, Row, Server, State};
use crate::config::Config;
use crate::footer::{self, Context as Hints};
use crate::jobs;
use crate::keys::{Action, Input, Keys, input_of};
use crate::open::page_of;
use crate::servers::{Places, Servers};
use crate::worker::{Ask, Reply, Worker};

/// The palette's green, for a server that is on: the viewers have no green of
/// their own, as nothing in a PDF is "on".
const ON: u32 = 0x9ece6a;
/// An answer older than this is asked again when the window comes back.
const STALE: Duration = Duration::from_secs(5);
const SERVER_ROW: f32 = 54.0;
const ITEM_ROW: f32 = 44.0;
const HEADING: f32 = 26.0;
const LIST_MARGIN: f32 = 8.0;
const INDENT: f32 = 30.0;

type TypedLine = viewer::keys::TypedLine<()>;

enum Message {
    Note(String),
    Problem(String),
}

/// A command that is running, and the last line it printed.
struct Running {
    label: String,
    said: Option<String>,
}

/// The worker, and the channel its threads wake the window through.
pub struct Threads {
    pub worker: Worker,
    pub woken: async_channel::Receiver<()>,
    /// A later start, once its window has been shown (`resident::popup`).
    pub shown: Option<async_channel::Receiver<()>>,
}

pub struct ServerWindow {
    config: Config,
    /// Read again when the window is shown, if it changed: the running copy
    /// may stay up for days.
    config_file: settings::Watched,
    home: PathBuf,
    worker: Worker,
    servers: Option<Servers>,
    asking: bool,
    answered: Option<(Instant, String)>,
    cursor: usize,
    scroll: ScrollHandle,
    scroll_to_cursor: bool,
    /// The search kept after Enter; the rows show its results until Escape.
    query: String,
    line: Option<TypedLine>,
    keys: Keys,
    message: Option<Message>,
    running: Option<Running>,
    rows_on_screen: usize,
    focus: FocusHandle,
}

impl ServerWindow {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        (config, config_problem): (Config, Option<String>),
        home: PathBuf,
        threads: Threads,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Out of view, nobody reads the rounds, so the schedule waits for it.
        cx.observe_window_activation(window, |this, window, _| {
            if window.is_window_active() {
                this.read_config_again();
                this.worker.ask(Ask::Shown);
                this.ask_if_stale();
            } else {
                this.worker.ask(Ask::Hidden);
            }
        })
        .detach();
        if let Some(shown) = threads.shown {
            cx.spawn_in(window, async move |this, cx| {
                while shown.recv().await.is_ok() {
                    let shown = |this: &mut Self, _: &mut Context<Self>| {
                        this.read_config_again();
                        this.worker.ask(Ask::Shown);
                        this.ask_if_stale();
                    };
                    if this.update(cx, shown).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        let woken = threads.woken;
        cx.spawn_in(window, async move |this, cx| {
            while woken.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.take_replies(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            config,
            config_file: settings::Watched::new(crate::paths::config_file()),
            home,
            worker: threads.worker,
            servers: None,
            asking: true,
            answered: None,
            cursor: 0,
            scroll: ScrollHandle::new(),
            scroll_to_cursor: true,
            query: String::new(),
            line: None,
            keys: Keys::default(),
            message: config_problem.map(Message::Problem),
            running: None,
            rows_on_screen: 8,
            focus,
        }
    }

    /// An edited config applies at once: the servers are asked again where
    /// and as often as it now says, and the status line says it was read.
    fn read_config_again(&mut self) {
        let Some((config, problem)) = self.config_file.read_again(crate::config::load) else { return };
        self.worker.configure(Places::of(&config, &self.home), config.asking.every());
        self.asking = true;
        self.config = config;
        self.message = Some(match problem {
            Some(problem) => Message::Problem(problem),
            None => Message::Note("config.toml read again".to_owned()),
        });
    }

    /// The window came back into view: an old answer is asked again.
    fn ask_if_stale(&mut self) {
        let stale = self.answered.as_ref().is_none_or(|(at, _)| at.elapsed() > STALE);
        if stale && !self.asking {
            self.worker.ask(Ask::Now);
            self.asking = true;
        }
    }

    // ── Replies ──────────────────────────────────────────────────────────

    fn take_replies(&mut self, cx: &mut Context<Self>) {
        let replies: &Receiver<Reply> = &self.worker.replies;
        let replies: Vec<Reply> = replies.try_iter().collect();
        for reply in replies {
            self.take_reply(reply);
        }
        cx.notify();
    }

    fn take_reply(&mut self, reply: Reply) {
        match reply {
            Reply::Asking => self.asking = true,
            Reply::Answered(servers) => {
                // The cursor stays on its row while downloads come and go.
                let selected = self.shown().get(self.cursor).map(|row| (row.server, row.kind, row.title.clone()));
                self.servers = Some(*servers);
                self.asking = false;
                self.answered = Some((Instant::now(), chrono::Local::now().format("%H:%M:%S").to_string()));
                if let Some((server, kind, title)) = selected {
                    let rows = self.shown();
                    let same =
                        rows.iter().position(|row| row.server == server && row.kind == kind && row.title == title);
                    let its_server = || rows.iter().position(|row| row.server == server && row.kind == Kind::Server);
                    if let Some(index) = same.or_else(its_server) {
                        self.cursor = index;
                    }
                }
            }
            Reply::Said(line) => {
                if let Some(running) = &mut self.running {
                    running.said = Some(line);
                }
            }
            Reply::Finished { label, success, last } => {
                self.running = None;
                self.message = Some(match (success, last) {
                    (true, Some(last)) => Message::Note(format!("{label}: {last}")),
                    (true, None) => Message::Note(format!("{label}: done")),
                    (false, Some(last)) => Message::Problem(format!("{label} failed: {last}")),
                    (false, None) => Message::Problem(format!("{label} failed")),
                });
            }
            Reply::Refused(problem) => {
                self.running = None;
                self.message = Some(Message::Problem(problem));
            }
            Reply::Opened(Ok(())) => {}
            Reply::Opened(Err(problem)) => {
                self.message = Some(Message::Problem(format!("Couldn't open the page: {problem}")))
            }
        }
    }

    // ── What is on screen ────────────────────────────────────────────────

    fn searching(&self) -> &str {
        match &self.line {
            Some(line) => &line.text,
            None => &self.query,
        }
    }

    fn shown(&self) -> Vec<Row> {
        board::search(&board::rows(self.servers.as_ref()), self.searching())
    }

    // ── Keys ─────────────────────────────────────────────────────────────

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = input_of(&event.keystroke) else { return };
        cx.stop_propagation();
        let shown = self.shown();
        if self.line.is_some() {
            self.type_into_line(input, &shown, window, cx);
        } else {
            let keys: Vec<Key> = match input {
                Input::Key(key) => vec![key],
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

    fn type_into_line(&mut self, input: Input, shown: &[Row], window: &mut Window, cx: &mut Context<Self>) {
        // While searching, the rows still move under the line.
        if let Input::Key(Key::Ctrl(letter @ ('j' | 'k' | 'n' | 'p'))) = input {
            let step = if matches!(letter, 'j' | 'n') { 1 } else { -1 };
            return self.act(Action::Move(step), shown, window);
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
            LineOutcome::Entered => self.query = self.line.take().map(|line| line.text).unwrap_or_default(),
        }
    }

    fn move_to(&mut self, index: usize) {
        self.cursor = index;
        self.scroll_to_cursor = true;
    }

    fn act(&mut self, action: Action, shown: &[Row], window: &mut Window) {
        let last = shown.len().saturating_sub(1);
        let selected = shown.get(self.cursor);
        match action {
            Action::Move(step) => self.move_to(self.cursor.saturating_add_signed(step as isize).min(last)),
            Action::Server(step) => {
                let mut at = self.cursor;
                for _ in 0..step.unsigned_abs() {
                    let next = if step > 0 {
                        shown.iter().enumerate().skip(at + 1).find(|(_, row)| row.kind == Kind::Server)
                    } else {
                        shown.iter().enumerate().take(at).rev().find(|(_, row)| row.kind == Kind::Server)
                    };
                    match next {
                        Some((index, _)) => at = index,
                        None => break,
                    }
                }
                self.move_to(at);
            }
            Action::HalfPage(direction) => {
                let step = (self.rows_on_screen / 2).max(1) as isize * direction as isize;
                self.move_to(self.cursor.saturating_add_signed(step).min(last));
            }
            Action::First => self.move_to(0),
            Action::Last => self.move_to(last),
            Action::Search => {
                self.message = None;
                self.line = Some(TypedLine { kind: (), text: self.query.clone() });
            }
            Action::Open => {
                let Some(row) = selected else { return };
                match page_of(row.server, &self.config) {
                    Some(page) => {
                        self.message = None;
                        self.worker.open(page, self.config.clone());
                    }
                    None => {
                        let text = "Gluetun has no page: its control server only answers rServers and media-stack";
                        self.message = Some(Message::Note(text.to_owned()));
                    }
                }
            }
            Action::Run(verb) => {
                let Some(row) = selected else { return };
                if let Some(running) = &self.running {
                    self.message = Some(Message::Problem(format!("{} is still running", running.label)));
                    return;
                }
                match jobs::job(verb, row.server, &self.config, &self.home) {
                    Ok(job) => {
                        self.message = None;
                        self.running = Some(Running { label: job.label.clone(), said: None });
                        self.worker.run(job);
                    }
                    Err(problem) => self.message = Some(Message::Problem(problem)),
                }
            }
            Action::Cancel => match &mut self.running {
                Some(running) => {
                    running.said = Some("stopping".to_owned());
                    self.worker.cancel();
                }
                None => self.message = Some(Message::Note("No command is running".to_owned())),
            },
            Action::Refresh => {
                if !self.asking {
                    self.worker.ask(Ask::Now);
                    self.asking = true;
                }
            }
            Action::Escape if !self.query.is_empty() || self.message.is_some() => {
                self.query.clear();
                self.message = None;
                self.move_to(self.cursor.min(board::rows(self.servers.as_ref()).len().saturating_sub(1)));
            }
            Action::Escape | Action::Quit => window.remove_window(),
        }
    }

    // ── Drawing ──────────────────────────────────────────────────────────

    fn row(&self, index: usize, row: &Row, previous: Option<&Row>, cx: &mut Context<Self>) -> AnyElement {
        let selected = index == self.cursor;
        let body = match row.kind {
            Kind::Server => self.server_row(index, row),
            Kind::Item => item_row(row),
        };
        let body = body
            .id(("row", index))
            .rounded(px(8.0))
            .when(!selected, |body| body.hover(|style| style.bg(faded(SELECTED, 0.45))))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.move_to(index);
                if event.click_count() >= 2 {
                    let shown = this.shown();
                    this.act(Action::Open, &shown, window);
                }
                cx.notify();
            }));
        // The selection eases in, never so long that a key waits on it.
        let body = if selected {
            body.with_animation(
                ("selected", index),
                Animation::new(Duration::from_millis(140)).with_easing(ease_in_out),
                |body, delta| body.bg(faded(SELECTED, delta)),
            )
            .into_any_element()
        } else {
            body.into_any_element()
        };
        // A heading where the download stack starts, inside the row so the
        // rows and the scroll handle's children stay one to one.
        let first_of_stack = row.server.in_stack() && previous.is_none_or(|previous| !previous.server.in_stack());
        let first = previous.is_none() && !row.server.in_stack();
        let heading = if first_of_stack {
            Some("Download stack · behind Proton VPN")
        } else if first {
            Some("Servers")
        } else {
            None
        };
        div()
            .flex_none()
            .w_full()
            .when_some(heading, |column, heading| {
                column.child(
                    div()
                        .h(px(HEADING))
                        .pl(px(12.0))
                        .flex()
                        .items_end()
                        .pb(px(6.0))
                        .text_size(px(11.0))
                        .text_color(rgb(MUTED))
                        .child(heading),
                )
            })
            .child(body)
            .into_any_element()
    }

    /// A server: its state's dot, its name and what it is doing, and under
    /// them the facts that matter (addresses, ports, versions).
    fn server_row(&self, index: usize, row: &Row) -> Div {
        let unwanted = row.state == State::Unwanted;
        let name_colour = if unwanted { faded(TEXT, 0.45) } else { rgb(TEXT) };
        let facts = row.facts.join("  ·  ");
        div()
            .h(px(SERVER_ROW))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .px(px(14.0))
            .child(dot(index, row.state))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(14.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(name_colour)
                                    .child(row.title.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .text_color(status_colour(row.state))
                                    .child(row.status.clone()),
                            ),
                    )
                    .when(!facts.is_empty(), |column| {
                        column.child(div().truncate().text_size(px(11.5)).text_color(rgb(MUTED)).child(facts))
                    }),
            )
            .when(
                self.servers.is_some() && page_of(row.server, &self.config).is_some() && index == self.cursor,
                |row| {
                    row.child(
                        div().flex_none().text_size(px(11.0)).text_color(rgb(MUTED)).child("Enter opens its page"),
                    )
                },
            )
    }

    fn status(&self, shown: &[Row]) -> (String, u32, bool, String) {
        let place = if shown.is_empty() { String::new() } else { format!("{} / {}", self.cursor + 1, shown.len()) };
        let when = match (&self.answered, self.asking) {
            (_, true) => "asking…".to_owned(),
            (Some((_, clock)), false) => format!("as of {clock}"),
            (None, false) => String::new(),
        };
        let right = [place, when].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("   ");
        if let Some(line) = &self.line {
            return (format!("/{}", line.text), TEXT, true, right);
        }
        if let Some(running) = &self.running {
            let left = match &running.said {
                Some(said) => format!("{}: {said}", running.label),
                None => format!("{}…", running.label),
            };
            return (left, ACCENT, false, right);
        }
        match &self.message {
            Some(Message::Note(text)) => return (text.clone(), TEXT, false, right),
            Some(Message::Problem(text)) => return (text.clone(), PROBLEM, false, right),
            None => {}
        }
        if !self.query.is_empty() {
            return (format!("Search: {}{}", self.query, self.keys.waiting()), MUTED, false, right);
        }
        (format!("{}{}", summary(&board::rows(self.servers.as_ref())), self.keys.waiting()), MUTED, false, right)
    }

    fn hints(&self, shown: &[Row]) -> Hints {
        if self.line.is_some() {
            return Hints::Searching;
        }
        match shown.get(self.cursor).map(|row| row.server) {
            None => Hints::Empty,
            Some(server) if server.in_stack() => Hints::Stack,
            Some(Server::Sunshine) => Hints::Sunshine,
            Some(_) => Hints::Other,
        }
    }
}

impl Render for ServerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.shown();
        self.cursor = self.cursor.min(shown.len().saturating_sub(1));
        let size = window.viewport_size();
        let view_height = size.height.as_f32() - STATUS_HEIGHT - FOOTER_HEIGHT - 2.0 * LIST_MARGIN;
        self.rows_on_screen = (view_height / SERVER_ROW).floor().max(1.0) as usize;
        if self.scroll_to_cursor {
            self.scroll.scroll_to_item(self.cursor);
            self.scroll_to_cursor = false;
        }
        let (left, colour, typing, right) = self.status(&shown);
        let page = shown.get(self.cursor).is_none_or(|row| page_of(row.server, &self.config).is_some());
        let hints = footer::hints(self.hints(&shown), page, self.running.is_some());
        let view = if shown.is_empty() {
            note("Nothing matches the search", MUTED)
        } else {
            let rows: Vec<AnyElement> = shown
                .iter()
                .enumerate()
                .map(|(index, row)| self.row(index, row, index.checked_sub(1).and_then(|at| shown.get(at)), cx))
                .collect();
            div()
                .id("rows")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .flex()
                .flex_col()
                .gap(px(2.0))
                .px(px(10.0))
                .py(px(LIST_MARGIN))
                .children(rows)
                .into_any_element()
        };
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .child(div().flex_1().min_h_0().child(view))
            .child(status_line(Status { left, colour, typing, right }))
            .child(hint_row(&hints, window))
    }
}

/// A download or a queue entry: its name and how far along, a bar, and its
/// speed and time left.
fn item_row(row: &Row) -> Div {
    let colour = match row.state {
        State::Wrong => rgb(PROBLEM),
        State::Off => rgb(MUTED),
        _ => rgb(ACCENT),
    };
    let facts = row.facts.join("  ·  ");
    let bar = row.progress.map(|progress| {
        div()
            .flex_1()
            .h(px(4.0))
            .rounded_full()
            .bg(rgb(EDGE))
            .child(div().h_full().rounded_full().bg(colour).w(relative(progress.clamp(0.0, 1.0) as f32)))
    });
    div()
        .h(px(ITEM_ROW))
        .w_full()
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(5.0))
        .pl(px(INDENT + 14.0))
        .pr(px(14.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_baseline()
                .gap(px(10.0))
                .child(div().flex_1().min_w_0().truncate().text_size(px(13.0)).child(row.title.clone()))
                .child(div().flex_none().text_size(px(12.0)).text_color(rgb(MUTED)).child(row.status.clone())),
        )
        .child(
            div().flex().flex_row().items_center().gap(px(12.0)).children(bar).child(
                div()
                    .when(row.progress.is_none(), |facts| facts.flex_1())
                    .flex_none()
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(if row.state == State::Wrong { rgb(PROBLEM) } else { rgb(MUTED) })
                    .child(facts),
            ),
        )
}

/// The state as a dot: filled while it runs, a ring while it is off, and a
/// slow pulse while it is in use or being asked. The pulse is capped at a few
/// frames a second: each frame of it draws the whole window again.
fn dot(index: usize, state: State) -> AnyElement {
    let base = div().flex_none().size(px(10.0)).rounded_full();
    let pulse = |dot: Div, colour: u32| {
        dot.bg(rgb(colour))
            .with_animation(
                ("pulse", index),
                Animation::new(Duration::from_millis(2200))
                    .repeat()
                    .with_easing(pulsating_between(0.35, 1.0))
                    .with_max_fps(15.0),
                |dot, delta| dot.opacity(delta),
            )
            .into_any_element()
    };
    match state {
        State::Asking => pulse(base, MUTED),
        State::Busy => pulse(base, ACCENT),
        State::On => base.bg(rgb(ON)).into_any_element(),
        State::Wrong => base.bg(rgb(PROBLEM)).into_any_element(),
        State::Off => ring(base, rgb(MUTED)).into_any_element(),
        State::Unwanted => ring(base, faded(MUTED, 0.5)).into_any_element(),
    }
}

fn status_colour(state: State) -> Rgba {
    match state {
        State::On => rgb(ON),
        State::Busy => rgb(ACCENT),
        State::Wrong => rgb(PROBLEM),
        State::Off | State::Asking => rgb(MUTED),
        State::Unwanted => faded(MUTED, 0.7),
    }
}

/// How the servers stand, in a few words: "5 on, 1 wrong, 2 not here".
fn summary(rows: &[Row]) -> String {
    let servers: Vec<State> = rows.iter().filter(|row| row.kind == Kind::Server).map(|row| row.state).collect();
    if servers.iter().all(|state| *state == State::Asking) {
        return "Asking every server…".to_owned();
    }
    let count = |wanted: &[State]| servers.iter().filter(|state| wanted.contains(state)).count();
    [
        (count(&[State::On, State::Busy]), "on"),
        (count(&[State::Wrong]), "wrong"),
        (count(&[State::Off]), "off"),
        (count(&[State::Unwanted]), "not here"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, word)| format!("{count} {word}"))
    .collect::<Vec<_>>()
    .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_counts_servers_by_state_and_leaves_items_out() {
        let mut rows = board::rows(None);
        assert_eq!(summary(&rows), "Asking every server…");
        for (row, state) in rows.iter_mut().zip([State::On, State::Busy, State::Wrong, State::Unwanted]) {
            row.state = state;
        }
        rows.truncate(4);
        let mut item = rows[0].clone();
        item.kind = Kind::Item;
        rows.push(item);
        assert_eq!(summary(&rows), "2 on, 1 wrong, 1 not here");
    }
}
