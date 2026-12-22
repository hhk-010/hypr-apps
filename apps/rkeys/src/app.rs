//! The window: a header naming the places, the sheet of keys under their
//! headers, and the viewers' status line and key hints along the bottom,
//! drawn with GPUI. It owns all state; the loader thread reads the sheet and
//! wakes the window through a channel it awaits.

use std::ops::Range;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AbsoluteLength, Animation, AnimationExt, AnyElement, ClickEvent, Context, Div, EdgesRefinement, FocusHandle,
    FontWeight, KeyDownEvent, ScrollStrategy, SharedString, UniformListScrollHandle, Window, div, ease_out_quint, px,
    rgb, uniform_list,
};
use viewer::bars::{FOOTER_HEIGHT, STATUS_HEIGHT};
use viewer::gpui::{Status, faded, hint_row, note, status_line};
use viewer::keys::{Key, LineOutcome};
use viewer::palette::{ACCENT, BACKGROUND, BAR, EDGE, MUTED, PROBLEM, SELECTED, TEXT};

use crate::footer::{self, Context as Hints};
use crate::keys::{Action, Input, Keys, input_of};
use crate::loader::Request;
use crate::sheet::{self, Bind, Chord, Item, Sheet};

/// A sheet older than this is read again when the window comes back into
/// view, as the dotfiles' popup key brings it back.
const STALE: Duration = Duration::from_secs(2);
const ROW: f32 = 34.0;
const HEADER: f32 = 46.0;
/// Above and below the sheet, inside the view.
const LIST_MARGIN: f32 = 6.0;
const CAP_HEIGHT: f32 = 22.0;
/// How long a newly selected row takes to light up.
const EASE_IN: Duration = Duration::from_millis(140);

// Tokyo Night, which the shared palette is taken from, for the modifier caps.
const CAP: u32 = 0x24283b;
const CAP_EDGE: u32 = 0x414868;
const PURPLE: u32 = 0xbb9af7;
const GREEN: u32 = 0x9ece6a;
const ORANGE: u32 = 0xff9e64;
const CYAN: u32 = 0x7dcfff;

type TypedLine = viewer::keys::TypedLine<()>;

/// The loader thread's two ends, and its wake-ups.
pub struct Loader {
    pub requests: Sender<Request>,
    pub sheets: Receiver<Sheet>,
    pub woken: async_channel::Receiver<()>,
    /// A unit for each later start, once its window has been shown
    /// (`resident::popup`); none when this copy runs alone.
    pub shows: Option<async_channel::Receiver<()>>,
}

pub struct KeySheet {
    requests: Sender<Request>,
    sheets: Receiver<Sheet>,
    sheet: Sheet,
    /// Whether a sheet has come at all, so "Reading…" is not "Nothing".
    read_once: bool,
    loading: bool,
    loaded_at: Option<Instant>,
    /// The rows on screen for the search, kept in step with `sheet`.
    items: Vec<Item>,
    cursor: usize,
    /// Counts the cursor's moves, so the row it lands on eases in afresh.
    moves: usize,
    scroll: UniformListScrollHandle,
    /// The row to bring into view next frame, and how.
    scroll_to: Option<(usize, ScrollStrategy)>,
    /// The search kept after Enter; the sheet shows its results until Escape.
    query: String,
    line: Option<TypedLine>,
    keys: Keys,
    problem: Option<String>,
    rows_on_screen: usize,
    focus: FocusHandle,
}

impl KeySheet {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, loader: Loader, problem: Option<String>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.reload_if_stale();
                cx.notify();
            }
        })
        .detach();
        let woken = loader.woken;
        cx.spawn_in(window, async move |this, cx| {
            while woken.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.take_sheets(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        if let Some(shows) = loader.shows {
            cx.spawn_in(window, async move |this, cx| {
                while shows.recv().await.is_ok() {
                    let shown = this.update(cx, |this, cx| {
                        this.reload_if_stale();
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
            requests: loader.requests,
            sheets: loader.sheets,
            sheet: Sheet::default(),
            read_once: false,
            loading: false,
            loaded_at: None,
            items: Vec::new(),
            cursor: 0,
            moves: 0,
            scroll: UniformListScrollHandle::new(),
            scroll_to: None,
            query: String::new(),
            line: None,
            keys: Keys::default(),
            problem,
            rows_on_screen: 10,
            focus,
        };
        this.load();
        this
    }

    fn load(&mut self) {
        self.loading = true;
        // The loader only stops when the window does.
        let _ = self.requests.send(Request::Load);
    }

    fn reload_if_stale(&mut self) {
        if !self.loading && self.loaded_at.is_none_or(|at| at.elapsed() > STALE) {
            self.load();
        }
    }

    fn take_sheets(&mut self, cx: &mut Context<Self>) {
        while let Ok(sheet) = self.sheets.try_recv() {
            self.sheet = sheet;
            self.read_once = true;
            self.loading = false;
            self.loaded_at = Some(Instant::now());
            self.refresh(true);
        }
        cx.notify();
    }

    /// What is being searched for: the line being typed, or the search kept.
    fn searched(&self) -> &str {
        self.line.as_ref().map_or(self.query.as_str(), |line| line.text.as_str())
    }

    /// Works out the rows again. With `keep`, the cursor stays on the bind it
    /// was on where that bind is still shown; otherwise it goes to the first.
    fn refresh(&mut self, keep: bool) {
        let was = self.items.get(self.cursor).copied();
        self.items = self.sheet.items(self.searched());
        let kept = was.filter(|_| keep).and_then(|was| self.items.iter().position(|item| *item == was));
        let at = kept.unwrap_or_else(|| self.sheet.best(&self.items, self.searched()));
        self.move_to(at);
    }

    fn move_to(&mut self, at: usize) {
        let up = at < self.cursor;
        if at != self.cursor {
            self.moves += 1;
        }
        self.cursor = at;
        // Going up, the headers above the row come into view with it.
        self.scroll_to = Some(if up || at == sheet::first(&self.items) {
            (sheet::shown_from(&self.items, at), ScrollStrategy::Nearest)
        } else {
            (at, ScrollStrategy::Nearest)
        });
    }

    /// A jump to a section or a place puts its headers at the top, so what
    /// it holds is below them rather than off the bottom.
    fn jump_to(&mut self, at: usize) {
        self.move_to(at);
        self.scroll_to = Some((sheet::shown_from(&self.items, at), ScrollStrategy::Top));
    }

    // ── Keys ─────────────────────────────────────────────────────────────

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
                if let Some(action) = self.keys.press(key) {
                    self.act(action, window);
                }
            }
        }
        cx.notify();
    }

    fn type_into_line(&mut self, input: Input, window: &mut Window, cx: &mut Context<Self>) {
        // While searching, the cursor still moves through the results.
        match input {
            Input::Key(Key::Ctrl('j' | 'n') | Key::Down) => return self.act(Action::Move(1), window),
            Input::Key(Key::Ctrl('k' | 'p') | Key::Up) => return self.act(Action::Move(-1), window),
            _ => {}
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
            LineOutcome::Typing => self.refresh(false),
            LineOutcome::Cancelled => {
                self.line = None;
                self.query.clear();
                self.refresh(false);
            }
            LineOutcome::Entered => {
                let line = self.line.take().expect("a line is open");
                self.query = line.text.trim().to_owned();
                self.refresh(true);
            }
        }
    }

    fn act(&mut self, action: Action, window: &mut Window) {
        let items = &self.items;
        let at = match action {
            Action::Move(step) => sheet::step(items, self.cursor, step as isize),
            Action::HalfPage(direction) => {
                let step = (self.rows_on_screen / 2).max(1) as isize * direction as isize;
                sheet::step(items, self.cursor, step)
            }
            Action::First => sheet::first(items),
            Action::Last => sheet::last(items),
            Action::Section(forward) => return self.jump_to(sheet::jump(items, self.cursor, forward, false)),
            Action::Place(forward) => return self.jump_to(sheet::jump(items, self.cursor, forward, true)),
            Action::Search => {
                self.line = Some(TypedLine { kind: (), text: self.query.clone() });
                return;
            }
            Action::Reload => {
                if !self.loading {
                    self.load();
                }
                return;
            }
            Action::Escape if !self.query.is_empty() => {
                self.query.clear();
                self.refresh(true);
                return;
            }
            Action::Quit | Action::Escape => return window.remove_window(),
        };
        self.move_to(at);
    }

    // ── Drawing ──────────────────────────────────────────────────────────

    /// The places along the top, each with how many keys it has (or matches),
    /// the one the cursor is in lit.
    fn header(&self) -> Div {
        let current = self.items.get(self.cursor).and_then(|&item| self.sheet.part(item)).map(|part| part.place);
        let searched = !self.searched().trim().is_empty();
        let mut row = div()
            .flex_none()
            .h(px(HEADER))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(14.0))
            .bg(rgb(BAR))
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(div().flex_none().mr(px(8.0)).text_size(px(15.0)).font_weight(FontWeight::BOLD).child("Keys"));
        for (at, part) in self.sheet.parts.iter().enumerate() {
            let shown = if searched {
                self.items.iter().filter(|item| matches!(item, Item::Bind { part, .. } if *part == at)).count()
            } else {
                part.count()
            };
            let lit = current == Some(part.place);
            let count =
                if part.trouble.is_some() && part.sections.is_empty() { "!".to_owned() } else { shown.to_string() };
            row = row.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .h(px(26.0))
                    .px(px(10.0))
                    .rounded(px(13.0))
                    .when(lit, |chip| chip.bg(rgb(SELECTED)))
                    .text_size(px(13.0))
                    .child(div().text_color(rgb(if lit { TEXT } else { MUTED })).child(part.place.name()))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(if part.trouble.is_some() { PROBLEM } else { MUTED }))
                            .child(count),
                    ),
            );
        }
        row
    }

    fn sheet_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        uniform_list(
            "sheet",
            self.items.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.filter_map(|at| Some(this.item(at, *this.items.get(at)?, cx))).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .px(px(10.0))
        .py(px(LIST_MARGIN))
    }

    fn item(&self, at: usize, item: Item, cx: &mut Context<Self>) -> AnyElement {
        match item {
            Item::Place { part } => {
                let Some(part) = self.sheet.parts.get(part) else { return div().into_any_element() };
                let mut row = div()
                    .id(("place", at))
                    .h(px(ROW))
                    .flex()
                    .flex_row()
                    .items_end()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .pb(px(5.0))
                    .child(
                        div().flex_none().text_size(px(16.0)).font_weight(FontWeight::BOLD).child(part.place.name()),
                    );
                if let Some(trouble) = &part.trouble {
                    row = row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.0))
                            .text_color(rgb(PROBLEM))
                            .child(trouble.clone()),
                    );
                }
                row.into_any_element()
            }
            Item::Section { .. } => {
                let title = self.sheet.section(item).map(|section| section.title.clone()).unwrap_or_default();
                div()
                    .id(("section", at))
                    .h(px(ROW))
                    .flex()
                    .flex_row()
                    .items_end()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .pb(px(7.0))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(ACCENT))
                            .child(title),
                    )
                    .child(div().flex_1().h(px(1.0)).mb(px(6.0)).bg(rgb(EDGE)))
                    .into_any_element()
            }
            Item::Bind { .. } => {
                let Some(bind) = self.sheet.bind(item) else { return div().into_any_element() };
                self.bind_row(at, bind, cx)
            }
        }
    }

    /// One bind: what it does, and on the right every way to press it as key
    /// caps.
    fn bind_row(&self, at: usize, bind: &Bind, cx: &mut Context<Self>) -> AnyElement {
        let selected = at == self.cursor;
        let row = div()
            .id(("bind", at))
            .h(px(ROW))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(16.0))
            .pl(px(10.0))
            .pr(px(8.0))
            .rounded(px(7.0))
            .border_l_2()
            .border_color(rgb(BACKGROUND))
            .when(!selected, |row| row.hover(|style| style.bg(faded(SELECTED, 0.5))))
            .child(div().flex_1().min_w_0().truncate().text_size(px(14.0)).child(bind.desc.clone()))
            .child(caps(bind))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.move_to(at);
                cx.notify();
            }));
        if !selected {
            return row.into_any_element();
        }
        // The selection eases in where the cursor lands; a key never waits on it.
        row.border_color(rgb(ACCENT))
            .with_animation(
                ("picked", self.moves),
                Animation::new(EASE_IN).with_easing(ease_out_quint()),
                |row, done| row.bg(faded(SELECTED, 0.35 + 0.65 * done)),
            )
            .into_any_element()
    }

    fn status(&self) -> Status {
        let binds = self.items.iter().filter(|item| item.is_bind()).count();
        let place = self.items[..self.cursor.min(self.items.len())].iter().filter(|item| item.is_bind()).count() + 1;
        let mut right = if binds > 0 { format!("{} / {binds}", place.min(binds)) } else { String::new() };
        if self.loading {
            right = format!("{right}  reading…");
        }
        if let Some(line) = &self.line {
            return Status { left: format!("/{}", line.text), colour: TEXT, typing: true, right };
        }
        if let Some(problem) = &self.problem {
            return Status { left: problem.clone(), colour: PROBLEM, typing: false, right };
        }
        let item = self.items.get(self.cursor).copied();
        let place_name = item.and_then(|item| self.sheet.part(item)).map(|part| part.place.name()).unwrap_or_default();
        let section = item.and_then(|item| self.sheet.section(item)).map(|section| section.title.as_str());
        let mut left = match section {
            Some(section) => format!("{place_name} › {section}"),
            None => place_name.to_owned(),
        };
        if !self.query.is_empty() {
            left = format!("Search: {}   {left}", self.query);
        }
        Status { left: format!("{left}{}", self.keys.waiting()), colour: MUTED, typing: false, right }
    }

    fn hints(&self) -> Hints {
        if self.line.is_some() {
            Hints::Searching
        } else if !self.query.is_empty() {
            Hints::Results
        } else if self.items.iter().any(|item| item.is_bind()) {
            Hints::Sheet
        } else {
            Hints::Empty
        }
    }

    /// The middle of the window, under which the bars sit.
    fn view(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.items.is_empty() {
            return self.sheet_list(cx).into_any_element();
        }
        let searched = self.searched().trim();
        if !searched.is_empty() {
            return note(format!("No key matches “{searched}”"), MUTED);
        }
        if !self.read_once {
            return note("Reading the keys…", MUTED);
        }
        note("No places to list: see places in config.toml", MUTED)
    }
}

impl Render for KeySheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let view_height = size.height.as_f32() - HEADER - STATUS_HEIGHT - FOOTER_HEIGHT - 2.0 * LIST_MARGIN;
        self.rows_on_screen = (view_height / ROW).floor().max(1.0) as usize;
        if let Some((at, strategy)) = self.scroll_to.take() {
            // GPUI's plain scroll_to_item leaves an item that is already on screen where it is, Top or not, so a
            // jump to a section whose header shows would not bring it to the top.
            if strategy == ScrollStrategy::Top {
                self.scroll.scroll_to_item_strict(at, strategy);
            } else {
                self.scroll.scroll_to_item(at, strategy);
            }
        }
        let status = self.status();
        let hints = footer::hints(self.hints());
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .child(self.header())
            .child(div().flex_1().min_h_0().child(self.view(cx)))
            .child(status_line(status))
            .child(hint_row(&hints, window))
    }
}

/// Every way to press a bind: the chords of a sequence side by side, a
/// family of keys (`H J K L`) as caps in a row, and the ways apart from each
/// other with "or", or with "/" where the modifiers are the same.
fn caps(bind: &Bind) -> Div {
    let mut row = div().flex_none().flex().flex_row().items_center().gap(px(4.0));
    let mut previous: Option<&[Chord]> = None;
    for sequence in &bind.keys {
        let same_lead = previous.is_some_and(|previous| same_but_last_key(previous, sequence));
        match (previous, same_lead) {
            (Some(_), true) => row = row.child(separator("/")),
            (Some(_), false) => row = row.child(separator("or")),
            (None, _) => {}
        }
        // Where only the last key differs, only it is drawn again.
        let skip = if same_lead { sequence.len() - 1 } else { 0 };
        for (step, chord) in sequence.iter().enumerate().skip(skip) {
            let mut group = div().flex_none().flex().flex_row().items_center().gap(px(3.0));
            if step > skip {
                row = row.child(div().w(px(4.0)));
            }
            if !(same_lead && step == skip) {
                for name in &chord.mods {
                    group = group.child(cap(name));
                }
            }
            for key in &chord.keys {
                group = group.child(cap(key));
            }
            row = row.child(group);
        }
        previous = Some(sequence);
    }
    row
}

/// Two ways that differ only in their last chord's keys.
fn same_but_last_key(a: &[Chord], b: &[Chord]) -> bool {
    match (a.split_last(), b.split_last()) {
        (Some((a_last, a_lead)), Some((b_last, b_lead))) => a_lead == b_lead && a_last.mods == b_last.mods,
        _ => false,
    }
}

fn separator(text: &'static str) -> Div {
    div().flex_none().px(px(3.0)).text_size(px(11.5)).text_color(rgb(MUTED)).child(text)
}

/// One key cap: modifiers in their colour, the leader and tmux's prefix in
/// cyan, any other key plain.
fn cap(name: &str) -> Div {
    let colour = match name {
        "Super" => Some(ACCENT),
        "Shift" => Some(PURPLE),
        "Ctrl" => Some(GREEN),
        "Alt" => Some(ORANGE),
        "Leader" | "Prefix" => Some(CYAN),
        _ => None,
    };
    let (fill, edge, text) = match colour {
        Some(colour) => (faded(colour, 0.14), faded(colour, 0.45), rgb(colour)),
        None => (rgb(CAP), rgb(CAP_EDGE), rgb(TEXT)),
    };
    let mut cap = div()
        .flex_none()
        .h(px(CAP_HEIGHT))
        .min_w(px(CAP_HEIGHT))
        .px(px(7.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.0))
        .bg(fill)
        .border_color(edge)
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(text)
        .child(SharedString::from(name.to_owned()));
    // A thicker bottom edge, as a key cap has.
    let (side, bottom) = (AbsoluteLength::from(px(1.0)), AbsoluteLength::from(px(2.0)));
    cap.style().border_widths =
        EdgesRefinement { top: Some(side), right: Some(side), bottom: Some(bottom), left: Some(side) };
    cap
}
