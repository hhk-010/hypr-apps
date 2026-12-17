//! The window: the pages in one column, a status line and a row of key hints
//! along the bottom, the
//! table of contents in a panel on the left when `t` opens it, and the keys and
//! mouse that move around them. Pictures of the pages come from the document
//! thread; until a page's picture arrives it shows as blank paper.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Align2, Color32, Context, Event, FontId, Modifiers, Pos2, Rect, Sense, Shape, Stroke, TextureHandle,
    TextureOptions, Ui, Vec2, ViewportCommand, pos2, vec2,
};

use crate::dialog;
use crate::document::{self, Area, PageSize, Picture, Reply, Request};
use crate::footer;
use crate::found::Found;
use crate::keys::{self, Action, Key, Keys, Line, LineOutcome, TypedLine};
use crate::layout::{self, Anchor, Layout, Rotation, Zoom};
use crate::outline::{Contents, ContentsAction, Outline};

const STATUS_HEIGHT: f32 = 26.0;
const STATUS_PADDING: f32 = 10.0;
/// The row of key hints under the status line.
const FOOTER_HEIGHT: f32 = 20.0;
const FOOTER_GAP: f32 = 18.0;
/// How far `j`, `k`, `h` and `l` move, in screen points.
const SCROLL_STEP: f32 = 48.0;
const ZOOM_STEP: f32 = 1.2;
/// A scale of one draws a PDF point as a screen point, which is 75% of the
/// size on paper: PDF points are 1/72 inch, screen points 1/96.
const PERCENT_PER_SCALE: f32 = 75.0;
/// Pages drawn ahead either side of the screen, so a short move finds them ready.
const PAGES_AHEAD: usize = 1;
/// Pictures this many pages from the screen are let go, to free the GPU.
const PAGES_KEPT: usize = 4;
/// The table of contents panel: its share of the window and its limits, in points.
const CONTENTS_SHARE: f32 = 0.4;
const CONTENTS_NARROWEST: f32 = 240.0;
const CONTENTS_WIDEST: f32 = 440.0;
const ROW_HEIGHT: f32 = 26.0;
const ROW_PADDING: f32 = 12.0;
/// How far each level of the table of contents is set in.
const INDENT: f32 = 16.0;
/// Room for the triangle that folds a heading, before its title.
const FOLD_WIDTH: f32 = 14.0;
const NO_CONTENTS: &str = "This PDF has no table of contents";

const BACKGROUND: Color32 = Color32::from_rgb(0x1a, 0x1b, 0x26);
const BAR: Color32 = Color32::from_rgb(0x16, 0x16, 0x1e);
const TEXT: Color32 = Color32::from_rgb(0xc0, 0xca, 0xf5);
const MUTED: Color32 = Color32::from_rgb(0x73, 0x7a, 0xa2);
const PROBLEM: Color32 = Color32::from_rgb(0xf7, 0x76, 0x8e);
const MATCH: Color32 = Color32::from_rgba_unmultiplied_const(0xe0, 0xaf, 0x68, 90);
const CURRENT_MATCH: Color32 = Color32::from_rgba_unmultiplied_const(0xff, 0x9e, 0x64, 150);
const SELECTED: Color32 = Color32::from_rgb(0x29, 0x2e, 0x42);
const EDGE: Color32 = Color32::from_rgb(0x29, 0x2e, 0x42);
const CURRENT_HEADING: Color32 = Color32::from_rgb(0x7a, 0xa2, 0xf7);

enum Message {
    Note(String),
    Problem(String),
}

/// A move that needs the pages laid out, made at the start of the next frame.
enum Goal {
    Anchor(Anchor),
    CurrentMatch,
    /// A heading of the table of contents, by its index.
    Heading(usize),
}

/// A picture of a page, and which opening of the document it shows.
struct Shown {
    generation: u64,
    picture: Picture,
    texture: TextureHandle,
}

pub struct Viewer {
    requests: Sender<Request>,
    replies: Receiver<Reply>,
    path: Option<PathBuf>,
    /// Counts openings, so answers about an older one are dropped.
    generation: u64,
    pages: Vec<PageSize>,
    rotation: Rotation,
    zoom: Zoom,
    dark: bool,
    fullscreen: bool,
    /// The point of the column at the window's top-left corner.
    offset: Vec2,
    /// The window's size and the place at its top last frame, to keep that
    /// place when the window is resized.
    last_frame: Option<(Vec2, Anchor)>,
    goal: Option<Goal>,
    /// Where to come back to once a reload has opened.
    reload_anchor: Option<Anchor>,
    pictures: HashMap<usize, Shown>,
    asked: Vec<Picture>,
    keys: Keys,
    line: Option<TypedLine>,
    found: Option<Found>,
    /// The search sent and not yet answered, and whether it goes backwards.
    searching: Option<(String, bool)>,
    last_search: Option<(String, bool)>,
    current_page: usize,
    message: Option<Message>,
    picked: Option<Receiver<Option<PathBuf>>>,
    outline: Outline,
    /// The table of contents panel, while it is open.
    contents: Option<Contents>,
    /// The heading last jumped to and where the jump left the window, so the
    /// next jump counts from it while the window has not moved.
    jumped: Option<(usize, f32)>,
    /// Mouse wheel movement over the panel not yet a whole row.
    wheel: f32,
}

impl Viewer {
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>) -> Self {
        let ctx = cc.egui_ctx.clone();
        // Ctrl with + and - would scale the whole interface.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        let wake = ctx.clone();
        let (requests, replies) = document::spawn(move || wake.request_repaint());
        let mut viewer = Self {
            requests,
            replies,
            path: None,
            generation: 0,
            pages: Vec::new(),
            rotation: Rotation::default(),
            zoom: Zoom::FitWidth,
            dark: false,
            fullscreen: false,
            offset: Vec2::ZERO,
            last_frame: None,
            goal: None,
            reload_anchor: None,
            pictures: HashMap::new(),
            asked: Vec::new(),
            keys: Keys::default(),
            line: None,
            found: None,
            searching: None,
            last_search: None,
            current_page: 0,
            message: None,
            picked: None,
            outline: Outline::default(),
            contents: None,
            jumped: None,
            wheel: 0.0,
        };
        if let Some(path) = file {
            viewer.open(path, &ctx);
        }
        viewer
    }

    /// Opens `path`; opening the file already open reloads it in place.
    fn open(&mut self, path: PathBuf, ctx: &Context) {
        let path = std::path::absolute(&path).unwrap_or(path);
        if self.path.as_ref() != Some(&path) {
            self.pages.clear();
            self.pictures.clear();
            self.offset = Vec2::ZERO;
            self.last_frame = None;
            self.rotation = Rotation::default();
            self.zoom = Zoom::FitWidth;
            self.reload_anchor = None;
        }
        self.generation += 1;
        self.found = None;
        self.searching = None;
        self.jumped = None;
        self.message = Some(Message::Note(format!("Opening {}", file_name(&path))));
        let _ = self.requests.send(Request::Open { path: path.clone(), generation: self.generation });
        ctx.send_viewport_cmd(ViewportCommand::Title(format!("{} — rPDF", file_name(&path))));
        self.path = Some(path);
    }

    fn take_replies(&mut self, ctx: &Context) {
        while let Ok(reply) = self.replies.try_recv() {
            match reply {
                Reply::Opened { generation, pages, outline } if generation == self.generation => {
                    self.pages = pages;
                    // The panel's state names headings by index, so it starts again.
                    self.outline = Outline::new(outline);
                    self.contents = None;
                    self.asked.clear();
                    self.message = None;
                    self.goal = self.reload_anchor.take().map(Goal::Anchor);
                }
                Reply::NotOpened { generation, problem } if generation == self.generation => {
                    let name = self.path.as_deref().map(file_name).unwrap_or_default();
                    self.message = Some(Message::Problem(format!("{name} did not open: {problem}")));
                }
                Reply::Drawn { generation, picture, image } if generation == self.generation => {
                    let texture = ctx.load_texture(format!("page {}", picture.page), image, TextureOptions::LINEAR);
                    self.pictures.insert(picture.page, Shown { generation, picture, texture });
                }
                Reply::Found { generation, text, matches } if generation == self.generation => {
                    let Some((_, backwards)) = self.searching.take_if(|(searched, _)| *searched == text) else {
                        continue;
                    };
                    let shown = format!("{}{text}", if backwards { '?' } else { '/' });
                    self.found = Found::new(text, matches, self.current_page, backwards);
                    self.message = match self.found {
                        Some(_) => None,
                        None => Some(Message::Problem(format!("Not found: {shown}"))),
                    };
                    self.goal = self.found.as_ref().map(|_| Goal::CurrentMatch);
                }
                // About an older opening.
                _ => {}
            }
        }
    }

    fn take_new_file(&mut self, ctx: &Context) {
        let dropped = ctx.input(|input| input.raw.dropped_files.first().map(|file| file.path().to_owned()));
        if let Some(path) = dropped {
            self.open(path, ctx);
        }
        if let Some(picked) = &self.picked
            && let Ok(choice) = picked.try_recv()
        {
            self.picked = None;
            if let Some(path) = choice {
                self.open(path, ctx);
            }
        }
    }

    /// The file dialog runs on a thread of its own so the window keeps drawing.
    fn ask_for_file(&mut self, ctx: &Context) {
        if self.picked.is_some() {
            return;
        }
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = sender.send(dialog::pick_pdf());
            ctx.request_repaint();
        });
        self.picked = Some(receiver);
    }

    fn layout(&self, window: Vec2) -> Layout {
        Layout::new(&self.pages, self.rotation, self.zoom, window)
    }

    /// Turns this frame's key presses into actions. A key that opens the line
    /// at the bottom opens it at once, so the keys after it are typed into it.
    fn read_keys(&mut self, ctx: &Context) -> Vec<Action> {
        let events = ctx.input(|input| input.events.clone());
        let mut actions = Vec::new();
        for event in events {
            if let Some(line) = &mut self.line {
                let outcome = match event {
                    Event::Text(text) | Event::Paste(text) => {
                        line.type_text(&text);
                        LineOutcome::Typing
                    }
                    Event::Key { key, pressed: true, modifiers, .. } => {
                        key_from(key, modifiers).map_or(LineOutcome::Typing, |key| line.press(key))
                    }
                    _ => LineOutcome::Typing,
                };
                match outcome {
                    LineOutcome::Typing => {}
                    LineOutcome::Cancelled => self.line = None,
                    LineOutcome::Entered => {
                        let entered = self.line.take().expect("the line is open");
                        actions.extend(self.enter(entered));
                    }
                }
                continue;
            }
            if self.contents.is_some() {
                let keys: Vec<Key> = match event {
                    Event::Text(text) => text.chars().filter(|character| *character != ' ').map(Key::Char).collect(),
                    Event::Key { key, pressed: true, modifiers, .. } => key_from(key, modifiers).into_iter().collect(),
                    _ => Vec::new(),
                };
                for key in keys {
                    self.press_in_contents(key, ctx);
                }
                continue;
            }
            match event {
                Event::Text(text) => {
                    // Space arrives as a key too, where Shift+Space can be told apart.
                    for character in text.chars().filter(|character| *character != ' ') {
                        self.press(Key::Char(character), &mut actions);
                    }
                }
                Event::Key { key, pressed: true, modifiers, .. } => {
                    if let Some(key) = key_from(key, modifiers) {
                        self.press(key, &mut actions);
                    }
                }
                _ => {}
            }
        }
        actions
    }

    fn press(&mut self, key: Key, actions: &mut Vec<Action>) {
        match self.keys.press(key) {
            Some(Action::OpenLine(kind)) => self.line = Some(TypedLine::new(kind)),
            Some(action) => actions.push(action),
            None => {}
        }
    }

    /// The panel takes every key while it is open, as a dialog would.
    fn press_in_contents(&mut self, key: Key, ctx: &Context) {
        let Some(contents) = &mut self.contents else { return };
        match contents.press(&self.outline, key) {
            Some(ContentsAction::Jump(index)) => {
                self.contents = None;
                self.goal = Some(Goal::Heading(index));
                ctx.request_repaint();
            }
            Some(ContentsAction::Close) => self.contents = None,
            None => {}
        }
    }

    /// What the line typed after `/`, `?` or `:` asks for.
    fn enter(&mut self, line: TypedLine) -> Option<Action> {
        match line.kind {
            Line::Search | Line::SearchBackwards => {
                let backwards = line.kind == Line::SearchBackwards;
                // An empty search repeats the last one, as in Vim.
                let text = if line.text.is_empty() { self.last_search.clone()?.0 } else { line.text };
                self.search(text, backwards);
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

    fn search(&mut self, text: String, backwards: bool) {
        if self.pages.is_empty() {
            return;
        }
        self.found = None;
        self.message = Some(Message::Note(format!("Searching for {text}")));
        self.searching = Some((text.clone(), backwards));
        self.last_search = Some((text.clone(), backwards));
        let _ = self.requests.send(Request::Search(text));
    }

    fn act(&mut self, action: Action, layout: &mut Layout, window: Vec2, ctx: &Context) {
        let last_page = layout.page_count().saturating_sub(1);
        match action {
            Action::Scroll { right, down } => self.offset += vec2(right as f32, down as f32) * SCROLL_STEP,
            Action::HalfScreens(count) => self.offset.y += count as f32 * window.y / 2.0,
            Action::Screens(count) => self.offset.y += count as f32 * (window.y - SCROLL_STEP).max(SCROLL_STEP),
            Action::Pages(count) => {
                let top = layout.page_at(self.offset.y + 1.0) as i64;
                let page = (top + i64::from(count)).clamp(0, last_page as i64) as usize;
                self.offset.y = layout.top_of(page);
            }
            Action::GoToPage(number) => self.offset.y = layout.top_of((number.max(1) - 1).min(last_page)),
            Action::FirstPage => self.offset.y = 0.0,
            Action::LastPage => self.offset.y = layout.top_of(last_page),
            Action::ZoomIn => self.rescale(layout, window, layout.scale * ZOOM_STEP),
            Action::ZoomOut => self.rescale(layout, window, layout.scale / ZOOM_STEP),
            Action::FitWidth => self.change_view(layout, window, Vec2::ZERO, |viewer| viewer.zoom = Zoom::FitWidth),
            Action::FitPage => {
                let page = layout.page_at(self.offset.y + window.y / 2.0);
                self.change_view(layout, window, Vec2::ZERO, |viewer| viewer.zoom = Zoom::FitPage);
                self.offset.y = layout.top_of(page);
            }
            Action::Rotate => {
                self.change_view(layout, window, Vec2::ZERO, |viewer| {
                    viewer.rotation = viewer.rotation.turned_clockwise();
                });
            }
            Action::Reload => {
                if let Some(path) = self.path.clone() {
                    self.reload_anchor = Some(layout.anchor_at(self.offset.y));
                    self.open(path, ctx);
                }
            }
            Action::ToggleDark => self.dark = !self.dark,
            Action::Open => self.ask_for_file(ctx),
            Action::ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
            }
            Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            // Opened as the key is read; see `press`.
            Action::OpenLine(_) => {}
            Action::NextMatch | Action::PreviousMatch => self.step_match(action == Action::NextMatch, layout, window),
            Action::Clear => {
                self.found = None;
                self.searching = None;
                self.message = None;
            }
            Action::Headings { count, top_level } => self.step_heading(count, top_level, layout, window),
            Action::Contents => {
                if self.outline.is_empty() {
                    self.message = Some(Message::Note(NO_CONTENTS.to_owned()));
                } else {
                    let current = self.current_heading(&self.heading_places(layout));
                    self.contents = Some(Contents::new(&self.outline, current));
                }
            }
        }
    }

    /// Where each heading sits down the column of pages, as laid out now.
    fn heading_places(&self, layout: &Layout) -> Vec<Option<f32>> {
        (0..self.outline.len())
            .map(|index| {
                let heading = self.outline.heading(index);
                let page = heading.page.filter(|page| *page < layout.page_count())?;
                let top = heading.top.unwrap_or(0.0);
                let line = Area { left: 0.0, top, right: 1.0, bottom: top };
                Some(layout::area_on(layout.page(page), self.rotation.turn_area(line)).top())
            })
            .collect()
    }

    /// The heading last jumped to, if the window is still where the jump left it.
    fn jumped_from(&self) -> Option<usize> {
        self.jumped.filter(|(_, y)| (self.offset.y - y).abs() < 0.5).map(|(index, _)| index)
    }

    fn current_heading(&self, places: &[Option<f32>]) -> Option<usize> {
        self.outline.current(places, self.offset.y, self.jumped_from())
    }

    fn step_heading(&mut self, count: i32, top_level: bool, layout: &Layout, window: Vec2) {
        if self.outline.is_empty() {
            self.message = Some(Message::Note(NO_CONTENTS.to_owned()));
            return;
        }
        let places = self.heading_places(layout);
        match self.outline.step(&places, self.offset.y, self.jumped_from(), count, top_level) {
            Some(index) => self.go_to_heading(index, &places, layout, window),
            None => {
                let way = if count > 0 { "below" } else { "above" };
                let kind = if top_level { "top-level heading" } else { "heading" };
                self.message = Some(Message::Note(format!("No {kind} {way}")));
            }
        }
    }

    /// Puts the heading at the top of the window, or as near as the end of the document allows.
    fn go_to_heading(&mut self, index: usize, places: &[Option<f32>], layout: &Layout, window: Vec2) {
        let Some(y) = places.get(index).copied().flatten() else { return };
        self.offset.y = y.clamp(0.0, layout.max_offset(window).y);
        self.jumped = Some((index, self.offset.y));
        self.message = None;
    }

    fn step_match(&mut self, next: bool, layout: &Layout, window: Vec2) {
        let Some(found) = &mut self.found else {
            // After Escape, `n` brings the last search back.
            if let Some((text, backwards)) = self.last_search.clone() {
                self.search(text, backwards);
            }
            return;
        };
        if next {
            found.next();
        } else {
            found.previous();
        }
        self.show_current_match(layout, window);
    }

    /// Scrolls the current match into view, a third of the way down, unless it is in view already.
    fn show_current_match(&mut self, layout: &Layout, window: Vec2) {
        let Some(found) = &self.found else { return };
        let current = found.current();
        let Some(area) = current.areas.first() else { return };
        let area = layout::area_on(layout.page(current.page), self.rotation.turn_area(*area));
        let seen = Rect::from_min_size(self.offset.to_pos2(), window);
        if area.top() < seen.top() || area.bottom() > seen.bottom() {
            self.offset.y = area.top() - window.y / 3.0;
        }
        if area.left() < seen.left() || area.right() > seen.right() {
            self.offset.x = area.center().x - window.x / 2.0;
        }
    }

    fn rescale(&mut self, layout: &mut Layout, window: Vec2, scale: f32) {
        self.change_view(layout, window, window / 2.0, |viewer| viewer.zoom = Zoom::Scale(scale));
    }

    /// Makes a change that resizes or turns the pages, keeping the spot `at`
    /// (from the window's top-left) on the same place in the document.
    fn change_view(&mut self, layout: &mut Layout, window: Vec2, at: Vec2, change: impl FnOnce(&mut Self)) {
        let anchor = layout.anchor_at(self.offset.y + at.y);
        let across = (self.offset.x + at.x) / layout.size.x;
        change(self);
        *layout = self.layout(window);
        self.offset = vec2(across * layout.size.x - at.x, layout.y_of(anchor) - at.y);
    }

    /// The mouse over `area`, the part of `view` not under the panel.
    fn use_mouse(&mut self, ui: &Ui, view: Rect, area: Rect, layout: &mut Layout) {
        let response = ui.interact(area, egui::Id::unique("pages"), Sense::drag());
        if response.dragged() {
            self.offset -= response.drag_delta();
        }
        if !response.contains_pointer() {
            return;
        }
        let (scroll, zoom, pointer) =
            ui.input(|input| (input.smooth_scroll_delta, input.zoom_delta(), input.pointer.hover_pos()));
        self.offset -= scroll;
        if zoom != 1.0 {
            let at = pointer.map_or(view.size() / 2.0, |pointer| pointer - view.min);
            let scale = layout.scale * zoom;
            self.change_view(layout, view.size(), at, |viewer| viewer.zoom = Zoom::Scale(scale));
        }
    }

    fn paint_pages(&self, ui: &Ui, layout: &Layout, view: Rect) {
        let painter = ui.painter().with_clip_rect(view);
        if self.pages.is_empty() {
            let hint = if self.path.is_some() { "" } else { "Press o to open a PDF, or drop one here" };
            painter.text(view.center(), Align2::CENTER_CENTER, hint, FontId::proportional(16.0), MUTED);
            return;
        }
        let to_screen = view.min.to_vec2() - self.offset;
        let paper = if self.dark { Color32::BLACK } else { Color32::WHITE };
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        for page in layout.pages_between(self.offset.y, self.offset.y + view.height()) {
            let rect = layout.page(page).translate(to_screen);
            painter.rect_filled(rect, 0.0, paper);
            // A picture of the page turned another way would be drawn askew.
            if let Some(shown) = self.pictures.get(&page)
                && shown.picture.rotation == self.rotation
            {
                painter.image(shown.texture.id(), rect, whole, Color32::WHITE);
            }
            for (found, current) in self.found.iter().flat_map(|found| found.on_page(page)) {
                for area in &found.areas {
                    let area = layout::area_on(rect, self.rotation.turn_area(*area)).expand(1.0);
                    painter.rect_filled(area, 2.0, if current { CURRENT_MATCH } else { MATCH });
                }
            }
        }
    }

    /// The table of contents panel: clicks and the wheel, then the rows. A
    /// click on a title goes there; on the triangle before it, folds it.
    fn contents_panel(&mut self, ui: &Ui, panel: Rect, current: Option<usize>) {
        let Some(contents) = &mut self.contents else { return };
        let outline = &self.outline;
        let page_rows = (((panel.height() - 2.0 * ROW_PADDING) / ROW_HEIGHT).floor() as usize).max(1);
        let response = ui.interact(panel, egui::Id::unique("contents"), Sense::click());
        if response.contains_pointer() {
            self.wheel -= ui.input(|input| input.smooth_scroll_delta.y);
            let rows = (self.wheel / ROW_HEIGHT).trunc();
            if rows != 0.0 {
                contents.scroll(rows as isize);
                self.wheel -= rows * ROW_HEIGHT;
            }
        }
        let shown = contents.view(outline, page_rows);
        let rows = contents.rows(outline);
        let top = panel.top() + ROW_PADDING;
        let row_rect = |row: usize| {
            let y = top + (row - shown.start) as f32 * ROW_HEIGHT;
            Rect::from_min_max(pos2(panel.left() + 6.0, y), pos2(panel.right() - 6.0, y + ROW_HEIGHT))
        };
        let fold_left = |index: usize| panel.left() + ROW_PADDING + outline.heading(index).level as f32 * INDENT;
        if response.clicked()
            && let Some(pointer) = response.interact_pointer_pos()
            && let Some(row) = shown.clone().find(|row| row_rect(*row).contains(pointer))
        {
            let index = rows[row];
            if outline.has_children(index) && pointer.x < fold_left(index) + FOLD_WIDTH {
                contents.toggle(outline, index);
            } else {
                contents.select(index);
                if outline.heading(index).page.is_some() {
                    self.contents = None;
                    self.goal = Some(Goal::Heading(index));
                    ui.ctx().request_repaint();
                    return;
                }
            }
        }
        // A fold may have changed the rows.
        let shown = contents.view(outline, page_rows);
        let rows = contents.rows(outline);
        let painter = ui.painter().with_clip_rect(panel);
        painter.rect_filled(panel, 0.0, BAR);
        painter.line_segment([panel.right_top(), panel.right_bottom()], Stroke::new(1.0, EDGE));
        let font = FontId::proportional(14.0);
        for row in shown {
            let index = rows[row];
            let heading = outline.heading(index);
            let rect = row_rect(row);
            if index == contents.selected() {
                painter.rect_filled(rect, 4.0, SELECTED);
            }
            let colour = match (heading.page, Some(index) == current) {
                (None, _) => MUTED,
                (Some(_), true) => CURRENT_HEADING,
                (Some(_), false) => TEXT,
            };
            let fold_left = fold_left(index);
            if outline.has_children(index) {
                fold_triangle(
                    &painter,
                    pos2(fold_left + FOLD_WIDTH / 2.0 - 2.0, rect.center().y),
                    contents.is_open(index),
                );
            }
            let number = heading.page.map(|page| (page + 1).to_string()).unwrap_or_default();
            let number =
                painter.text(rect.right_center() - vec2(6.0, 0.0), Align2::RIGHT_CENTER, number, font.clone(), MUTED);
            let title_left = fold_left + FOLD_WIDTH;
            let mut job = LayoutJob::simple_singleline(heading.title.clone(), font.clone(), colour);
            job.wrap = TextWrapping::truncate_at_width((number.left() - 12.0 - title_left).max(0.0));
            let title = painter.layout_job(job);
            painter.galley(pos2(title_left, rect.center().y - title.size().y / 2.0), title, colour);
        }
    }

    /// Asks for pictures of the pages on screen, then those just off it, at
    /// the size they are drawn, and lets go of pictures far from the screen.
    fn ask_for_pictures(&mut self, layout: &Layout, view: Rect, ctx: &Context) {
        if self.pages.is_empty() {
            return;
        }
        let shown = layout.pages_between(self.offset.y, self.offset.y + view.height());
        let near = shown.start.saturating_sub(PAGES_AHEAD)..(shown.end + PAGES_AHEAD).min(layout.page_count());
        let (pixels_per_point, largest) = ctx.input(|input| (input.pixels_per_point, input.max_texture_side as f32));
        let order = shown.clone().chain(near.filter(|page| !shown.contains(page)));
        let wanted: Vec<Picture> = order
            .map(|page| self.picture_of(page, layout.page(page).size() * pixels_per_point, largest))
            .filter(|picture| !self.has(picture))
            .collect();
        if wanted != self.asked {
            let _ = self.requests.send(Request::Draw(wanted.clone()));
            self.asked = wanted;
        }
        let kept = shown.start.saturating_sub(PAGES_KEPT)..shown.end + PAGES_KEPT;
        self.pictures.retain(|page, _| kept.contains(page));
    }

    /// A picture `pixels` in size, or as near as the GPU allows.
    fn picture_of(&self, page: usize, pixels: Vec2, largest: f32) -> Picture {
        let pixels = pixels / (pixels.max_elem() / largest).max(1.0);
        let side = |length: f32| length.round().max(1.0) as u32;
        Picture { page, width: side(pixels.x), height: side(pixels.y), rotation: self.rotation, dark: self.dark }
    }

    fn has(&self, picture: &Picture) -> bool {
        self.pictures
            .get(&picture.page)
            .is_some_and(|shown| shown.generation == self.generation && shown.picture == *picture)
    }

    fn paint_status(&self, ui: &Ui, layout: &Layout, bar: Rect, window: Vec2, current: Option<usize>) {
        let painter = ui.painter().with_clip_rect(bar);
        painter.rect_filled(bar, 0.0, BAR);
        let font = FontId::proportional(13.5);
        let left = bar.left_center() + vec2(STATUS_PADDING, 0.0);
        let (text, colour) = self.status_text(current);
        let written = painter.text(left, Align2::LEFT_CENTER, text, font.clone(), colour);
        if self.line.is_some() {
            let x = written.right() + 1.0;
            painter.line_segment([pos2(x, written.top()), pos2(x, written.bottom())], Stroke::new(1.0, TEXT));
        }
        if self.pages.is_empty() {
            return;
        }
        let page = layout.page_at(self.offset.y + window.y / 2.0) + 1;
        let zoom = match self.zoom {
            Zoom::FitWidth => "width ",
            Zoom::FitPage => "page ",
            Zoom::Scale(_) => "",
        };
        let percent = (layout.scale * PERCENT_PER_SCALE).round();
        let turned = match self.rotation {
            Rotation::Upright => String::new(),
            rotation => format!("   {}°", rotation.degrees()),
        };
        let dark = if self.dark { "   dark" } else { "" };
        let pending = match &self.contents {
            Some(contents) => contents.pending().to_owned(),
            None => self.keys.pending(),
        };
        let right = format!("{pending}   {page} / {}   {zoom}{percent}%{turned}{dark}", layout.page_count());
        painter.text(bar.right_center() - vec2(STATUS_PADDING, 0.0), Align2::RIGHT_CENTER, right, font, MUTED);
    }

    /// What the reader is doing, for the key hints.
    fn footer_context(&self) -> footer::Context {
        if let Some(line) = &self.line {
            footer::Context::Typing(line.kind)
        } else if self.contents.is_some() {
            footer::Context::Contents
        } else if self.pages.is_empty() {
            footer::Context::Empty
        } else {
            footer::Context::Reading { outline: !self.outline.is_empty(), found: self.found.is_some() }
        }
    }

    /// The key hints, each key bright and what it does dimmer, as many as fit.
    fn paint_footer(&self, ui: &Ui, bar: Rect) {
        let painter = ui.painter().with_clip_rect(bar);
        painter.rect_filled(bar, 0.0, BACKGROUND);
        let font = FontId::proportional(12.0);
        let galleys: Vec<_> = footer::hints(self.footer_context())
            .into_iter()
            .map(|(key, does)| {
                let mut job = LayoutJob::default();
                job.append(key, 0.0, TextFormat::simple(font.clone(), TEXT));
                job.append(does, 6.0, TextFormat::simple(font.clone(), MUTED));
                painter.layout_job(job)
            })
            .collect();
        let widths: Vec<f32> = galleys.iter().map(|galley| galley.size().x).collect();
        let shown = footer::fitting(&widths, FOOTER_GAP, bar.width() - 2.0 * STATUS_PADDING);
        let mut x = bar.left() + STATUS_PADDING;
        for galley in galleys.into_iter().take(shown) {
            let width = galley.size().x;
            painter.galley(pos2(x, bar.center().y - galley.size().y / 2.0), galley, MUTED);
            x += width + FOOTER_GAP;
        }
    }

    /// The left of the status line: the line being typed, else a message,
    /// else the search and where its current match is, else the file's name
    /// and the heading the window is under.
    fn status_text(&self, current: Option<usize>) -> (String, Color32) {
        if let Some(line) = &self.line {
            return (format!("{}{}", line.kind.prefix(), line.text), TEXT);
        }
        match (&self.message, &self.found) {
            (Some(Message::Problem(problem)), _) => (problem.clone(), PROBLEM),
            (Some(Message::Note(note)), _) => (note.clone(), MUTED),
            (None, Some(found)) => {
                let (current, count) = found.position();
                (format!("{}   {current} of {count}", found.text), TEXT)
            }
            (None, None) if self.contents.is_some() => ("Contents".to_owned(), MUTED),
            (None, None) => {
                let name = self.path.as_deref().map(file_name).unwrap_or_default();
                match current {
                    Some(heading) => (format!("{name}   ·   {}", self.outline.trail(heading)), MUTED),
                    None => (name, MUTED),
                }
            }
        }
    }
}

impl eframe::App for Viewer {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.take_replies(&ctx);
        self.take_new_file(&ctx);
        let whole = ctx.content_rect();
        let footer_top = (whole.bottom() - FOOTER_HEIGHT).max(whole.top());
        let bottom = (footer_top - STATUS_HEIGHT).max(whole.top());
        let view = Rect::from_min_max(whole.min, pos2(whole.right(), bottom));
        let window = view.size();
        let mut layout = self.layout(window);
        if let Some((size, anchor)) = self.last_frame
            && size != window
        {
            self.offset.y = layout.y_of(anchor);
        }
        match self.goal.take() {
            Some(Goal::Anchor(anchor)) => self.offset.y = layout.y_of(anchor),
            Some(Goal::CurrentMatch) => self.show_current_match(&layout, window),
            Some(Goal::Heading(index)) => self.go_to_heading(index, &self.heading_places(&layout), &layout, window),
            None => {}
        }
        for action in self.read_keys(&ctx) {
            self.act(action, &mut layout, window, &ctx);
        }
        let panel = self.contents.as_ref().map(|_| contents_area(view));
        let pages_area = panel.map_or(view, |panel| Rect::from_min_max(pos2(panel.right(), view.top()), view.max));
        self.use_mouse(ui, view, pages_area, &mut layout);
        self.offset = self.offset.clamp(Vec2::ZERO, layout.max_offset(window));
        self.current_page = layout.page_at(self.offset.y + window.y / 2.0);
        self.last_frame = Some((window, layout.anchor_at(self.offset.y)));
        let current = self.current_heading(&self.heading_places(&layout));
        self.paint_pages(ui, &layout, view);
        if let Some(panel) = panel {
            self.contents_panel(ui, panel, current);
        }
        self.ask_for_pictures(&layout, view, &ctx);
        let bar = Rect::from_min_max(pos2(whole.left(), bottom), pos2(whole.right(), footer_top));
        self.paint_status(ui, &layout, bar, window, current);
        self.paint_footer(ui, Rect::from_min_max(pos2(whole.left(), footer_top), whole.max));
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BACKGROUND.to_normalized_gamma_f32()
    }
}

/// The table of contents panel's place: the left of the pages, over them.
fn contents_area(view: Rect) -> Rect {
    let width = (view.width() * CONTENTS_SHARE).clamp(CONTENTS_NARROWEST.min(view.width()), CONTENTS_WIDEST);
    Rect::from_min_size(view.min, vec2(width, view.height()))
}

/// The triangle before a heading with others under it: pointing right while
/// they are folded away, down while they show.
fn fold_triangle(painter: &egui::Painter, centre: Pos2, open: bool) {
    let size = 4.0;
    let points = if open {
        vec![centre + vec2(-size, -size / 2.0), centre + vec2(size, -size / 2.0), centre + vec2(0.0, size)]
    } else {
        vec![centre + vec2(-size / 2.0, -size), centre + vec2(size, 0.0), centre + vec2(-size / 2.0, size)]
    };
    painter.add(Shape::convex_polygon(points, MUTED, Stroke::NONE));
}

/// The keys rPDF knows besides typed characters, which arrive as text.
fn key_from(key: egui::Key, modifiers: Modifiers) -> Option<Key> {
    use egui::Key as K;
    if modifiers.ctrl && !modifiers.alt {
        let letter = match key {
            K::B => 'b',
            K::D => 'd',
            K::F => 'f',
            K::U => 'u',
            _ => return None,
        };
        return Some(Key::Ctrl(letter));
    }
    let key = match key {
        K::ArrowUp => Key::Up,
        K::ArrowDown => Key::Down,
        K::ArrowLeft => Key::Left,
        K::ArrowRight => Key::Right,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        K::Home => Key::Home,
        K::End => Key::End,
        K::Space if modifiers.shift => Key::ShiftSpace,
        K::Space => Key::Space,
        K::Enter => Key::Enter,
        K::Backspace => Key::Backspace,
        K::Escape => Key::Escape,
        K::F11 => Key::F11,
        _ => return None,
    };
    Some(key)
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_keys_and_ctrl_letters_are_known() {
        assert_eq!(key_from(egui::Key::D, Modifiers::CTRL), Some(Key::Ctrl('d')));
        assert_eq!(key_from(egui::Key::X, Modifiers::CTRL), None);
        assert_eq!(key_from(egui::Key::Space, Modifiers::SHIFT), Some(Key::ShiftSpace));
        assert_eq!(key_from(egui::Key::Space, Modifiers::NONE), Some(Key::Space));
        assert_eq!(key_from(egui::Key::J, Modifiers::NONE), None, "letters arrive as text");
    }

    #[test]
    #[cfg(windows)]
    fn file_names_are_shown_without_their_folder() {
        assert_eq!(file_name(Path::new(r"D:\Books\Rust.pdf")), "Rust.pdf");
        assert_eq!(file_name(Path::new(r"C:\")), r"C:\");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn file_names_are_shown_without_their_folder() {
        assert_eq!(file_name(Path::new("/home/me/Books/Rust.pdf")), "Rust.pdf");
        assert_eq!(file_name(Path::new("/")), "/");
    }
}
