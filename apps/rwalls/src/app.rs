//! The window: a tab for the wallpaper folder, one for Wallhaven and, on an
//! ultrawide monitor, one for the pairs that go together, each a grid of
//! thumbnails, the preview with the crop on it, and the viewers'
//! status line and key hints along the bottom, drawn with GPUI. It owns all
//! state; the worker's threads and the thumbnail threads do everything slow
//! and wake the window through a channel it awaits.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, Div, ElementId, FocusHandle, ImageSource, KeyDownEvent,
    ObjectFit, RenderImage, ScrollStrategy, UniformListScrollHandle, Window, div, ease_out_quint, img, px, rgb,
    uniform_list,
};
use viewer::bars::{FOOTER_HEIGHT, STATUS_HEIGHT};
use viewer::gpui::{faded, hint_row, note};
use viewer::keys::{Key, LineOutcome};
use viewer::palette::{ACCENT, BACKGROUND, BAR, EDGE, MUTED, PROBLEM, SELECTED, TEXT};

use crate::config::Config;
use crate::crop::{self, Area, Crop, Size};
use crate::footer::{self, Context as Hints};
use crate::grid;
use crate::keys::{Action, Input, Keys, PreviewAction, input_of, preview_press};
use crate::local::{self, Picture};
use crate::monitor::Monitor;
use crate::pairs::{self, Suggestion};
use crate::status::{self, Label, Left, Span, StatusLine};
use crate::thumbs::{self, Thumbnail, Thumbnails, Wanted};
use crate::wallhaven::{self, Order, Page, Search, Sorting, Wallpaper};
use crate::worker::{Fit, Job, Pair, Picked, Reply, Request};

const HEADER_HEIGHT: f32 = 46.0;
/// A tile's picture is this shape, between Wallhaven's thumbnails (3:2) and a screen (16:9).
const TILE_SHAPE: f32 = 10.0 / 16.0;
const LABEL_HEIGHT: f32 = 26.0;
/// Around the picture in the preview.
const PREVIEW_MARGIN: f32 = 18.0;
const TILE_RADIUS: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Local,
    Wallhaven,
    Pairs,
}

impl Tab {
    fn name(self) -> &'static str {
        match self {
            Tab::Local => "Local",
            Tab::Wallhaven => "Wallhaven",
            Tab::Pairs => "Pairs",
        }
    }

    /// The tab `step` on, round through those there are: Pairs is only for a
    /// monitor wide enough to take two.
    fn next(self, step: isize, pairs: bool) -> Tab {
        let tabs: &[Tab] =
            if pairs { &[Tab::Local, Tab::Wallhaven, Tab::Pairs] } else { &[Tab::Local, Tab::Wallhaven] };
        let at = tabs.iter().position(|tab| *tab == self).unwrap_or(0) as isize;
        tabs[(at + step).rem_euclid(tabs.len() as isize) as usize]
    }

    /// What a later start sends the running copy: show the window and, for
    /// `--wallhaven`, turn to that tab. A plain start leaves the tab as it
    /// was left, as showing the window with the popup key does.
    pub fn word(self) -> &'static [u8] {
        match self {
            Tab::Local | Tab::Pairs => b"show",
            Tab::Wallhaven => b"show wallhaven",
        }
    }

    /// A later start's message: to show, and the tab it named if any.
    pub fn asked(message: &[u8]) -> Option<Option<Tab>> {
        match message.trim_ascii() {
            b"show" => Some(None),
            b"show wallhaven" => Some(Some(Tab::Wallhaven)),
            _ => None,
        }
    }
}

/// What the line under the grid is typed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineKind {
    /// `/`: words to search Wallhaven for.
    Search,
    /// `:`: the page of Wallhaven's results to go to.
    Page,
}

enum Message {
    Note(String),
    Problem(String),
}

/// One tile of a grid.
struct Tile {
    key: String,
    name: String,
    /// Beside the name, dimmer: a Wallhaven wallpaper's size.
    detail: String,
    /// Wallhaven's purity, when it is not plain sfw.
    mark: Option<String>,
    picked: Picked,
    source: Option<thumbs::Source>,
    /// Shown on the focused monitor now.
    showing: bool,
}

enum Thumb {
    Shown(Arc<RenderImage>),
    /// What the tile says instead.
    Failed(&'static str),
}

/// What a tile whose thumbnail failed says: a network failure is not the
/// picture's fault, and is asked for again when the page comes back.
fn failed_label(problem: &str) -> &'static str {
    if problem.starts_with("Not a picture") {
        "Not a picture"
    } else if problem.starts_with("Could not read") {
        "Could not read"
    } else {
        "Could not fetch"
    }
}

/// Folder thumbnails further than this many tiles from those on screen are let
/// go of, so scrolling a large folder does not keep every one it has passed;
/// they come back quickly from the cache on disk.
const THUMBS_AROUND: usize = 96;

/// The left half picked with `m`, waiting for its right one.
struct Mark {
    picked: Picked,
    /// Its tile's key, which the tile is known by.
    key: String,
}

/// The preview: one picture large, and the crop on it.
struct Preview {
    tab: Tab,
    index: usize,
    name: String,
    picked: Picked,
    generation: u64,
    picture: Option<(Arc<RenderImage>, (u32, u32))>,
    problem: Option<String>,
    fit: bool,
    crop: Crop,
    /// Crop keys and Enter pressed before the picture came, done once it
    /// has: the crop is worked out in its size, and a key is never lost.
    held: Vec<PreviewAction>,
}

/// The worker's ends, the thumbnail threads' and the wake-ups both send.
pub struct Threads {
    pub requests: Sender<Request>,
    pub jobs: Sender<Job>,
    pub replies: Receiver<Reply>,
    pub thumbnails: Thumbnails,
    pub thumbnail_replies: Receiver<thumbs::Reply>,
    pub woken: async_channel::Receiver<()>,
    /// Each later start, with the tab it asked for, once its window has been shown
    /// (`resident::popup`); none when this copy runs alone.
    pub shows: Option<async_channel::Receiver<Option<Tab>>>,
}

pub struct WallWindow {
    config: Config,
    folder: PathBuf,
    requests: Sender<Request>,
    jobs: Sender<Job>,
    replies: Receiver<Reply>,
    thumbnails: Thumbnails,
    thumbnail_replies: Receiver<thumbs::Reply>,
    tab: Tab,
    /// Every picture last listed, whichever folder it is in.
    listed: Vec<Picture>,
    /// The folder in the wallpaper folder that Local shows, or all of them.
    shown_folder: Option<String>,
    /// The pictures of `listed` that Local shows; `None` while they are being listed.
    local: Option<Result<Vec<Picture>, String>>,
    search: Search,
    /// `None` before the first search.
    page: Option<Result<Page, String>>,
    /// The pages the last search that worked found, so `n` after a refusal
    /// still goes on from where it was.
    pages: u32,
    searching: bool,
    search_generation: u64,
    /// The pairs last found, the best first, and the monitor's size they are for.
    suggestions: Option<(Size, Vec<Suggestion>)>,
    /// The folder whose pairs Pairs shows, or all of them.
    pairs_folder: Option<String>,
    /// The folder has changed since the pairs were last asked for.
    pairs_stale: bool,
    finding_pairs: bool,
    pairs_generation: u64,
    mark: Option<Mark>,
    /// `x` turned the joined picture in the preview round.
    swapped: bool,
    cursors: [usize; 3],
    thumbs: HashMap<String, Thumb>,
    /// The thumbnails last asked for, so the same list is not sent each frame.
    asked: Vec<String>,
    /// The tiles whose folder thumbnails were last kept, so they are only
    /// looked through again when the grid scrolls.
    kept: Range<usize>,
    scroll: UniformListScrollHandle,
    scroll_to_cursor: bool,
    keys: Keys,
    line: Option<viewer::keys::TypedLine<LineKind>>,
    monitors: Vec<Monitor>,
    showing: Option<PathBuf>,
    preview: Option<Preview>,
    preview_generation: u64,
    /// The name of what is being set as the wallpaper, and how much of it has come.
    applying: Option<String>,
    /// The preview the wallpaper being set was picked in, which closes once it is set.
    applying_from: Option<u64>,
    /// `q` was pressed while a wallpaper was being set: the window closes once
    /// it is, since closing now would end the program before it is set.
    quitting: bool,
    /// Pictures on their way to the Trash or back, which closing waits for too.
    trashing: usize,
    /// The picture that came back from the Trash, for the cursor once it is listed.
    came_back: Option<PathBuf>,
    progress: Option<(String, f32)>,
    /// The Wallhaven wallpapers being saved without being set, by id.
    downloading: Vec<String>,
    message: Option<Message>,
    columns: usize,
    rows_on_screen: usize,
    /// The room the preview's picture is fitted into, as last drawn.
    room: (f64, f64),
    focus: FocusHandle,
}

impl WallWindow {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        (config, config_problem): (Config, Option<String>),
        folder: PathBuf,
        threads: Threads,
        tab: Tab,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                // The focused monitor may be another now, and the folder may have changed.
                this.send(Request::Screens);
                this.send(Request::ListLocal);
                cx.notify();
            }
        })
        .detach();
        // Hyprland closing the window, as SUPER+Q does, waits as `q` does.
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let closes = this.update(cx, |this, cx| {
                cx.notify();
                this.may_close()
            });
            closes.unwrap_or(true)
        });
        let woken = threads.woken;
        cx.spawn_in(window, async move |this, cx| {
            while woken.recv().await.is_ok() {
                if this.update_in(cx, |this, window, cx| this.take_replies(window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        if let Some(shows) = threads.shows {
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(asked) = shows.recv().await {
                    let shown = this.update(cx, |this, cx| {
                        this.send(Request::Screens);
                        this.send(Request::ListLocal);
                        // A preview stays as it was: its picture may be half set.
                        if let (None, Some(tab)) = (&this.preview, asked) {
                            this.go_to_tab(tab);
                        }
                        cx.notify();
                    });
                    if shown.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        let search = Search::new(&config.wallhaven);
        let mut this = Self {
            config,
            folder,
            requests: threads.requests,
            jobs: threads.jobs,
            replies: threads.replies,
            thumbnails: threads.thumbnails,
            thumbnail_replies: threads.thumbnail_replies,
            tab,
            listed: Vec::new(),
            shown_folder: None,
            local: None,
            search,
            page: None,
            pages: 1,
            searching: false,
            search_generation: 0,
            suggestions: None,
            pairs_folder: None,
            pairs_stale: true,
            finding_pairs: false,
            pairs_generation: 0,
            mark: None,
            swapped: false,
            cursors: [0; 3],
            thumbs: HashMap::new(),
            asked: Vec::new(),
            kept: 0..0,
            scroll: UniformListScrollHandle::new(),
            scroll_to_cursor: true,
            keys: Keys::default(),
            line: None,
            monitors: Vec::new(),
            showing: None,
            preview: None,
            preview_generation: 0,
            applying: None,
            applying_from: None,
            quitting: false,
            trashing: 0,
            came_back: None,
            progress: None,
            downloading: Vec::new(),
            message: config_problem.map(Message::Problem),
            columns: 4,
            rows_on_screen: 3,
            room: (800.0, 500.0),
            focus,
        };
        this.send(Request::Screens);
        this.send(Request::ListLocal);
        if tab == Tab::Wallhaven {
            this.run_search();
        }
        this
    }

    fn go_to_tab(&mut self, tab: Tab) {
        if tab == self.tab {
            return;
        }
        self.tab = tab;
        self.scroll_to_cursor = true;
        self.asked.clear();
        match tab {
            Tab::Local => {}
            Tab::Wallhaven if self.page.is_none() && !self.searching => self.run_search(),
            Tab::Wallhaven => {}
            Tab::Pairs => self.find_pairs(),
        }
    }

    /// The focused monitor's size, when it is wide enough for two pictures.
    fn wide(&self) -> Option<Size> {
        self.monitors.first().map(|monitor| (monitor.width, monitor.height)).filter(|size| pairs::wide_enough(*size))
    }

    /// Asks which pictures go together, once Pairs is looked at and the folder
    /// and the monitor are known, and again only when either has changed.
    fn find_pairs(&mut self) {
        let Some(size) = self.wide() else { return };
        let known = self.suggestions.as_ref().is_some_and(|(found_for, _)| *found_for == size);
        if self.tab != Tab::Pairs || self.local.is_none() || self.finding_pairs || (known && !self.pairs_stale) {
            return;
        }
        self.pairs_stale = false;
        self.finding_pairs = true;
        self.pairs_generation += 1;
        self.send(Request::Pairs { generation: self.pairs_generation, pictures: self.listed.clone(), size });
    }

    /// The pairs Pairs shows.
    fn pairs(&self) -> impl Iterator<Item = (Size, &Suggestion)> {
        let shown = self.pairs_folder.as_deref();
        self.suggestions
            .iter()
            .flat_map(|(size, pairs)| pairs.iter().map(|pair| (*size, pair)))
            .filter(move |(_, pair)| shown.is_none_or(|shown| pair.left.folder == shown))
    }

    fn send(&self, request: Request) {
        // The threads only stop when the window does.
        let _ = self.requests.send(request);
    }

    fn give(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    fn run_search(&mut self) {
        self.search_generation += 1;
        self.searching = true;
        self.send(Request::Search { generation: self.search_generation, search: self.search.clone() });
    }

    // ── Replies ──────────────────────────────────────────────────────────

    fn take_replies(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Ok(reply) = self.replies.try_recv() {
            self.take_reply(reply, window, cx);
        }
        while let Ok(reply) = self.thumbnail_replies.try_recv() {
            let thumb = match reply.thumbnail {
                Ok(thumbnail) => Thumb::Shown(render_image(thumbnail)),
                Err(problem) => Thumb::Failed(failed_label(&problem)),
            };
            if let Some(Thumb::Shown(old)) = self.thumbs.insert(reply.key, thumb) {
                cx.drop_image(old, Some(window));
            }
        }
        cx.notify();
    }

    fn take_reply(&mut self, reply: Reply, window: &mut Window, cx: &mut Context<Self>) {
        match reply {
            Reply::Screens { monitors, showing } => {
                match monitors {
                    Ok(monitors) => self.monitors = monitors,
                    // Kept: Hyprland may only have been slow to answer.
                    Err(problem) if self.monitors.is_empty() => self.message = Some(Message::Problem(problem)),
                    Err(_) => {}
                }
                self.showing = showing;
                self.find_pairs();
            }
            Reply::Local(pictures) => {
                let keys: HashSet<String> = pictures.iter().flatten().map(|picture| picture.version()).collect();
                self.forget_thumbs(|key, _| of_folder(key) && !keys.contains(key), window, cx);
                match pictures {
                    Ok(pictures) => {
                        self.pairs_stale |= pictures != self.listed;
                        self.listed = pictures;
                        // Its last picture may have gone, and the folder with it.
                        let folders = local::folders(&self.listed);
                        self.shown_folder = self.shown_folder.take().filter(|shown| folders.contains(&shown.as_str()));
                        self.show_folder();
                        if let Some(path) =
                            self.came_back.take_if(|path| self.listed.iter().any(|one| one.path == *path))
                            && let Some(at) = self.local_at(&path)
                        {
                            self.cursors[0] = at;
                            self.scroll_to_cursor |= self.tab == Tab::Local;
                        }
                    }
                    Err(problem) => {
                        self.listed = Vec::new();
                        self.local = Some(Err(problem));
                    }
                }
                // An open preview keeps its place too, which n and N step from.
                if let Some(open) = &self.preview
                    && let (Tab::Local, Picked::File(path)) = (open.tab, &open.picked)
                    && let Some(index) = self.local_at(path)
                {
                    self.preview.as_mut().expect("a preview is open").index = index;
                }
                self.find_pairs();
            }
            Reply::Pairs { generation, size, suggestions } => {
                if generation != self.pairs_generation {
                    return;
                }
                self.finding_pairs = false;
                let keys: HashSet<String> = suggestions.iter().map(pair_key).collect();
                self.forget_thumbs(|key, _| key.starts_with("pair:") && !keys.contains(key), window, cx);
                let folders = pairs::folders(&suggestions);
                self.pairs_folder = self.pairs_folder.take().filter(|shown| folders.contains(&shown.as_str()));
                self.suggestions = Some((size, suggestions));
                // Changed again while these were being found.
                self.find_pairs();
            }
            Reply::Found { generation, page } => {
                if generation != self.search_generation {
                    return;
                }
                self.searching = false;
                let keys: HashSet<String> = page
                    .iter()
                    .flat_map(|page| &page.wallpapers)
                    .map(|wallpaper| format!("wh:{}", wallpaper.id))
                    .collect();
                // Those that failed are asked for again, since `r` is how a
                // network hiccup is put right.
                self.forget_thumbs(
                    |key, thumb| key.starts_with("wh:") && (!keys.contains(key) || matches!(thumb, Thumb::Failed(_))),
                    window,
                    cx,
                );
                if let Ok(found) = &page {
                    self.pages = found.pages;
                    if found.seed.is_some() {
                        self.search.seed = found.seed.clone();
                    }
                }
                self.page = Some(page);
                self.cursors[1] = 0;
                if self.tab == Tab::Wallhaven {
                    self.scroll_to_cursor = true;
                }
            }
            Reply::Progress { id, share } => self.progress = Some((id, share)),
            Reply::Previewed { generation, preview } => {
                let Some(open) = self.preview.as_mut().filter(|open| open.generation == generation) else { return };
                self.progress = None;
                match preview {
                    Ok(preview) => {
                        if let Some(screen) = self.monitors.first() {
                            open.crop.clamp(preview.size, (screen.width, screen.height));
                        }
                        open.picture = Some((render_image(preview.picture), preview.size));
                        for action in std::mem::take(&mut open.held) {
                            self.act_in_preview(action, window, cx);
                        }
                    }
                    Err(problem) => {
                        open.problem = Some(problem);
                        open.held.clear();
                    }
                }
            }
            Reply::Applied(result) => {
                self.applying = None;
                self.quit_if_done(result.is_ok(), window);
                let applying_from = self.applying_from.take();
                self.progress = None;
                match result {
                    Ok(applied) => {
                        let name = file_name(&applied.path);
                        let on = applied.on.clone().unwrap_or_else(|| "every monitor".to_owned());
                        self.message = Some(Message::Note(format!("Set on {on}: {name}")));
                        if applied.on.is_none()
                            || applied.on.as_deref() == self.monitors.first().map(|monitor| monitor.name.as_str())
                        {
                            self.showing = Some(applied.path);
                        }
                        // A preview opened since, after Esc, stays open.
                        if self.preview.as_ref().map(|open| open.generation) == applying_from {
                            self.close_preview(None, window, cx);
                            self.mark = None;
                        }
                        self.send(Request::ListLocal);
                    }
                    Err(problem) => self.message = Some(Message::Problem(problem)),
                }
            }
            Reply::Downloaded { id, saved } => {
                self.downloading.retain(|one| *one != id);
                self.progress.take_if(|(of, _)| *of == id);
                self.quit_if_done(saved.is_ok(), window);
                self.message = Some(match saved {
                    Ok(path) => Message::Note(format!("Saved: {}", file_name(&path))),
                    Err(problem) => Message::Problem(problem),
                });
                self.send(Request::ListLocal);
            }
            Reply::Deleted(result) => {
                self.trashing = self.trashing.saturating_sub(1);
                self.quit_if_done(result.is_ok(), window);
                self.message = Some(match result {
                    Ok(path) => Message::Note(format!("Moved to the Trash: {}. u puts it back", file_name(&path))),
                    Err(problem) => Message::Problem(problem),
                });
                // One that could not be deleted comes back into the grid.
                self.send(Request::ListLocal);
            }
            Reply::Undeleted(result) => {
                self.trashing = self.trashing.saturating_sub(1);
                self.quit_if_done(result.is_ok(), window);
                match result {
                    Ok(path) => {
                        self.message = Some(Message::Note(format!("Put back: {}", file_name(&path))));
                        self.came_back = Some(path);
                        self.send(Request::ListLocal);
                    }
                    Err(problem) => self.message = Some(Message::Problem(problem)),
                }
            }
        }
    }

    /// What closing the window would cut short, since it ends the program: a
    /// wallpaper half set or half saved, or a picture half deleted.
    fn busy(&self) -> bool {
        self.applying.is_some() || self.trashing > 0 || !self.downloading.is_empty()
    }

    /// Whether the window may close now. Asked while something is unfinished, it
    /// closes by itself once that is done; asked again, at once.
    fn may_close(&mut self) -> bool {
        let now = self.quitting || !self.busy();
        self.quitting = true;
        now
    }

    /// Closes as `q` asked, once nothing is left to finish; what failed keeps
    /// the window open to say why.
    fn quit_if_done(&mut self, worked: bool, window: &mut Window) {
        self.quitting &= worked;
        if self.quitting && !self.busy() {
            window.remove_window();
        }
    }

    fn local_at(&self, path: &std::path::Path) -> Option<usize> {
        self.local.iter().flatten().flatten().position(|picture| picture.path == path)
    }

    /// Fills Local with the pictures of the folder shown. The cursor stays on
    /// its picture, which a new one at the top moves down, if that one is
    /// still among them; whether it was is the answer.
    fn show_folder(&mut self) -> bool {
        let selected = self.tile_at(Tab::Local, self.cursors[0]).map(|tile| tile.picked);
        let shown = self.shown_folder.as_deref();
        let pictures = self.listed.iter().filter(|picture| shown.is_none_or(|shown| picture.folder == shown));
        self.local = Some(Ok(pictures.cloned().collect()));
        self.asked.clear();
        self.kept = 0..0;
        let Some(Picked::File(path)) = selected else { return false };
        let Some(at) = self.local_at(&path) else { return false };
        self.cursors[0] = at;
        self.scroll_to_cursor |= self.tab == Tab::Local;
        true
    }

    /// Lets go of the thumbnails `gone` says are no longer wanted.
    fn forget_thumbs(&mut self, gone: impl Fn(&str, &Thumb) -> bool, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_thumbs(gone, Some(window), cx);
        self.asked.clear();
        self.kept = 0..0;
    }

    fn drop_thumbs(&mut self, gone: impl Fn(&str, &Thumb) -> bool, mut window: Option<&mut Window>, cx: &mut App) {
        let keys: Vec<String> =
            self.thumbs.iter().filter(|(key, thumb)| gone(key, thumb)).map(|(key, _)| key.clone()).collect();
        for key in keys {
            if let Some(Thumb::Shown(image)) = self.thumbs.remove(&key) {
                cx.drop_image(image, window.as_deref_mut());
            }
        }
    }

    /// Lets go of the folder's thumbnails far from the rows on screen.
    fn keep_thumbs_near(&mut self, rows: &Range<usize>, window: &mut Window, cx: &mut App) {
        if self.tab != Tab::Local {
            return;
        }
        let kept = grid::kept(rows.clone(), self.columns, self.tile_count(Tab::Local), THUMBS_AROUND);
        if kept == self.kept {
            return;
        }
        self.kept = kept.clone();
        let near: HashSet<String> = self
            .local
            .iter()
            .flatten()
            .flatten()
            .skip(kept.start)
            .take(kept.len())
            .map(|picture| picture.version())
            .collect();
        self.drop_thumbs(|key, _| of_folder(key) && !near.contains(key), Some(window), cx);
    }

    // ── What is on screen ────────────────────────────────────────────────

    fn tile_count(&self, tab: Tab) -> usize {
        match tab {
            Tab::Local => self.local.iter().flatten().map(Vec::len).sum(),
            Tab::Wallhaven => self.page.iter().flatten().map(|page| page.wallpapers.len()).sum(),
            Tab::Pairs => self.pairs().count(),
        }
    }

    /// The tile at `index` of the tab's grid, made only when it is needed.
    fn tile_at(&self, tab: Tab, index: usize) -> Option<Tile> {
        match tab {
            Tab::Local => self.local.iter().flatten().flatten().nth(index).map(|picture| Tile {
                key: picture.version(),
                name: picture.name.clone(),
                detail: String::new(),
                mark: None,
                picked: Picked::File(picture.path.clone()),
                source: Some(thumbs::Source::File { path: picture.path.clone(), version: picture.version() }),
                showing: self.showing.as_ref() == Some(&picture.path),
            }),
            Tab::Wallhaven => self
                .page
                .iter()
                .flatten()
                .flat_map(|page| &page.wallpapers)
                .nth(index)
                .map(|wallpaper| wallhaven_tile(wallpaper, self.showing.as_ref())),
            Tab::Pairs => self.pairs().nth(index).map(|(size, pair)| pair_tile(pair, size)),
        }
    }

    fn cursor(&self) -> usize {
        self.cursors[self.tab as usize]
    }

    fn set_cursor(&mut self, cursor: usize) {
        self.cursors[self.tab as usize] = cursor;
        self.scroll_to_cursor = true;
    }

    /// Asks for the thumbnails of the rows on screen first.
    fn want_thumbnails(&mut self, rows: Range<usize>) {
        let short = self.tab == Tab::Wallhaven;
        let wanted: Vec<Wanted> = grid::wanted(rows, self.columns, self.tile_count(self.tab), short)
            .into_iter()
            .filter_map(|index| self.tile_at(self.tab, index))
            .filter(|tile| !self.thumbs.contains_key(&tile.key))
            .filter_map(|tile| Some(Wanted { key: tile.key, source: tile.source? }))
            .collect();
        let keys: Vec<String> = wanted.iter().map(|wanted| wanted.key.clone()).collect();
        if keys != self.asked {
            self.asked = keys;
            self.thumbnails.want(wanted);
        }
    }

    // ── Keys ─────────────────────────────────────────────────────────────

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = input_of(&event.keystroke) else { return };
        cx.stop_propagation();
        if self.line.is_some() {
            self.type_into_line(input, cx);
        } else if self.preview.is_some() {
            let keys: Vec<Key> = match input {
                Input::Key(key) => vec![key],
                Input::Text(text) => text.chars().filter(|character| *character != ' ').map(Key::Char).collect(),
                Input::Paste => Vec::new(),
            };
            for key in keys {
                if let Some(action) = preview_press(key) {
                    self.act_in_preview(action, window, cx);
                }
            }
        } else {
            let keys: Vec<Key> = match input {
                Input::Key(key @ (Key::Tab | Key::ShiftTab)) => {
                    self.keys.forget();
                    self.act(Action::SwitchTab(if key == Key::Tab { 1 } else { -1 }), window, cx);
                    Vec::new()
                }
                Input::Key(key) => vec![key],
                Input::Text(text) => text.chars().filter(|character| *character != ' ').map(Key::Char).collect(),
                Input::Paste => Vec::new(),
            };
            for key in keys {
                if let Some(action) = self.keys.press(key, self.tab == Tab::Wallhaven) {
                    self.act(action, window, cx);
                }
            }
        }
        cx.notify();
    }

    fn type_into_line(&mut self, input: Input, cx: &mut Context<Self>) {
        let Some(line) = &mut self.line else { return };
        let outcome = line.take_input(input, || cx.read_from_clipboard().and_then(|item| item.text()));
        match outcome {
            LineOutcome::Typing => {}
            LineOutcome::Cancelled => self.line = None,
            LineOutcome::Entered => {
                let line = self.line.take().expect("a line is open");
                match line.kind {
                    LineKind::Search => {
                        self.search.words = line.text.trim().to_owned();
                        self.search.restart();
                        self.tab = Tab::Wallhaven;
                        self.run_search();
                    }
                    LineKind::Page => match wallhaven::typed_page(&line.text, self.pages()) {
                        Some(page) if page != self.search.page => {
                            self.search.page = page;
                            self.run_search();
                        }
                        Some(_) => {}
                        None => self.message = Some(Message::Problem(format!("No page “{}”", line.text.trim()))),
                    },
                }
            }
        }
    }

    fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.tile_count(self.tab);
        let cursor = self.cursor();
        let columns = self.columns as isize;
        if matches!(
            action,
            Action::Move(_)
                | Action::Rows(_)
                | Action::HalfPage(_)
                | Action::First
                | Action::Last
                | Action::GoTo(_)
                | Action::SwitchTab(_)
                | Action::Page(_)
        ) {
            self.forget_note();
        }
        match action {
            Action::Move(step) => self.set_cursor(grid::step(cursor, step, count)),
            Action::Rows(rows) => self.set_cursor(grid::step(cursor, rows * columns, count)),
            Action::HalfPage(direction) => {
                let rows = (self.rows_on_screen / 2).max(1) as isize * direction;
                self.set_cursor(grid::step(cursor, rows * columns, count));
            }
            Action::First => self.set_cursor(0),
            Action::Last => self.set_cursor(count.saturating_sub(1)),
            Action::GoTo(wallpaper) => self.set_cursor(wallpaper.saturating_sub(1).min(count.saturating_sub(1))),
            Action::SwitchTab(step) => self.go_to_tab(self.tab.next(step, self.wide().is_some())),
            Action::Search => {
                self.message = None;
                self.line = Some(viewer::keys::TypedLine { kind: LineKind::Search, text: self.search.words.clone() });
            }
            // With the left half picked, Enter picks the right one.
            Action::Apply if self.mark.is_some() && self.tab != Tab::Pairs => self.join_selected(window, cx),
            Action::Apply => self.apply_selected(),
            Action::Join => self.join_selected(window, cx),
            Action::Delete => self.delete_selected(),
            Action::Download => {
                if let Some(Tile { picked: Picked::Wallhaven(wallpaper), .. }) = self.tile_at(self.tab, cursor) {
                    self.download(wallpaper);
                }
            }
            Action::Undo => {
                self.trashing += 1;
                self.give(Job::Undelete);
            }
            Action::Preview => self.open_preview(cursor, window, cx),
            Action::Page(step) => {
                let wanted = self.search.page.saturating_add_signed(step).clamp(1, self.pages());
                if self.tab == Tab::Wallhaven && !self.searching && wanted != self.search.page {
                    self.search.page = wanted;
                    self.run_search();
                }
            }
            Action::JumpToPage => {
                if self.tab == Tab::Wallhaven && !self.searching {
                    self.message = None;
                    self.line = Some(viewer::keys::TypedLine::new(LineKind::Page));
                }
            }
            Action::Categories(step) => match self.tab {
                Tab::Local => {
                    let folders = local::folders(&self.listed);
                    let next = local::next_folder(&folders, self.shown_folder.as_deref(), step);
                    if next != self.shown_folder {
                        self.shown_folder = next;
                        if !self.show_folder() {
                            self.set_cursor(0);
                        }
                    }
                }
                Tab::Wallhaven => self.change_search(|search| search.cycle_categories(step)),
                Tab::Pairs => {
                    let folders = self.suggestions.as_ref().map(|(_, pairs)| pairs::folders(pairs)).unwrap_or_default();
                    self.pairs_folder = local::next_folder(&folders, self.pairs_folder.as_deref(), step);
                    self.asked.clear();
                    self.set_cursor(0);
                }
            },
            Action::Sorting(step) => self.change_search(|search| search.cycle_sorting(step)),
            Action::Order => self.change_search(Search::flip_order),
            Action::Reload => match self.tab {
                Tab::Local => self.send(Request::ListLocal),
                Tab::Wallhaven => self.run_search(),
                Tab::Pairs => {
                    self.pairs_stale = true;
                    self.find_pairs();
                }
            },
            // Esc clears a note or a problem first, as the other popups clear before they close.
            Action::Back if self.message.is_some() => self.message = None,
            Action::Back if self.mark.is_some() => self.mark = None,
            Action::Quit | Action::Back if self.may_close() => window.remove_window(),
            Action::Quit | Action::Back => {}
        }
    }

    /// The pages of Wallhaven's results the last search that worked found.
    fn pages(&self) -> u32 {
        self.pages
    }

    /// `c`, `s` and `o` change Wallhaven's search, on its tab only.
    fn change_search(&mut self, change: impl FnOnce(&mut Search)) {
        if self.tab == Tab::Wallhaven {
            change(&mut self.search);
            self.run_search();
        }
    }

    fn apply_selected(&mut self) {
        let Some(tile) = self.tile_at(self.tab, self.cursor()) else { return };
        let whole = starts_whole(&tile.picked);
        self.apply(tile.picked, tile.name, |monitor| {
            monitor.map(|monitor| if whole { Fit::Whole(monitor) } else { Fit::Crop(Crop::default(), monitor) })
        });
    }

    /// Hands the picture to the worker, to go on as `fit` says for the focused monitor:
    /// nothing when it needs one and Hyprland named none.
    fn apply(&mut self, picked: Picked, name: String, fit: impl FnOnce(Option<Monitor>) -> Option<Fit>) {
        if self.applying.is_some() {
            return;
        }
        let Some(fit) = fit(self.monitors.first().cloned()) else {
            self.message = Some(Message::Problem("No monitor to set it on: Hyprland did not answer".to_owned()));
            self.send(Request::Screens);
            return;
        };
        self.message = None;
        self.applying = Some(name);
        self.applying_from = self.preview.as_ref().map(|open| open.generation);
        let monitors = self.monitors.iter().map(|monitor| monitor.name.clone()).collect();
        self.give(Job::Apply { picked, fit, monitors });
    }

    /// What was done is said until the cursor moves on, when the picture under
    /// it is of more use; a problem stays until `Esc`.
    fn forget_note(&mut self) {
        self.message.take_if(|message| matches!(message, Message::Note(_)));
    }

    /// `d`: saves one of Wallhaven's without setting it. Several can be on their way at once.
    fn download(&mut self, wallpaper: Wallpaper) {
        if self.downloading.contains(&wallpaper.id) {
            return;
        }
        if self.is_saved(&wallpaper) {
            self.message = Some(Message::Note(format!("Already saved: {}", wallpaper.file_stem())));
            return;
        }
        self.message = None;
        self.downloading.push(wallpaper.id.clone());
        self.give(Job::Download(wallpaper));
    }

    /// Whether a Wallhaven wallpaper's original is in the wallpaper folder, or a folder in it.
    fn is_saved(&self, wallpaper: &Wallpaper) -> bool {
        let stem = wallpaper.file_stem();
        self.listed.iter().any(|picture| picture.path.file_stem().is_some_and(|name| name == stem.as_str()))
    }

    /// What a tile's badge says, and the status line with it.
    fn label_of(&self, tile: &Tile) -> Option<Label> {
        if self.mark.as_ref().is_some_and(|mark| mark.key == tile.key) {
            return Some(Label::LeftHalf);
        }
        if tile.showing {
            return Some(Label::OnScreen);
        }
        let Picked::Wallhaven(wallpaper) = &tile.picked else { return None };
        if self.downloading.contains(&wallpaper.id) {
            return Some(Label::Saving);
        }
        self.is_saved(wallpaper).then_some(Label::Saved)
    }

    /// `dd`: moves the picture to the Trash. It leaves the grid at once, so a
    /// second `dd` is for the next one; the listing after the answer brings it
    /// back if it could not go.
    fn delete_selected(&mut self) {
        if self.tab != Tab::Local {
            self.message = Some(Message::Problem("Only the folder's pictures can be deleted, under Local".to_owned()));
            return;
        }
        let Some(Tile { picked: Picked::File(path), showing, .. }) = self.tile_at(Tab::Local, self.cursors[0]) else {
            return;
        };
        if showing {
            self.message =
                Some(Message::Problem("This picture is on screen: set another one before deleting it".to_owned()));
            return;
        }
        self.message = None;
        self.mark.take_if(|mark| mark.picked == Picked::File(path.clone()));
        self.listed.retain(|picture| picture.path != path);
        self.pairs_stale = true;
        self.show_folder();
        self.trashing += 1;
        let monitors = self.monitors.iter().map(|monitor| monitor.name.clone()).collect();
        self.give(Job::Delete { path, monitors });
    }

    /// `m`: picks the left half, lets go of it again on the same picture, or
    /// shows it joined with the picture under the cursor.
    fn join_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == Tab::Pairs {
            return;
        }
        if self.wide().is_none() {
            self.message = Some(Message::Problem("Joining two needs a monitor of 21:9 or wider".to_owned()));
            return;
        }
        let Some(tile) = self.tile_at(self.tab, self.cursor()) else { return };
        self.message = None;
        match &self.mark {
            None => self.mark = Some(Mark { picked: tile.picked, key: tile.key }),
            Some(mark) if mark.key == tile.key => self.mark = None,
            Some(_) => {
                self.swapped = false;
                self.open_joined(self.cursor(), window, cx);
            }
        }
    }

    /// The tile at `index` joined with the half picked, large.
    fn open_joined(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(mark), Some(size), Some(tile)) = (&self.mark, self.wide(), self.tile_at(self.tab, index)) else {
            return;
        };
        let (left, right) = (mark.picked.clone(), tile.picked);
        let (left, right) = if self.swapped { (right, left) } else { (left, right) };
        self.show_preview(index, Picked::Pair(Box::new(Pair { left, right, size })), window, cx);
    }

    fn open_preview(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tile) = self.tile_at(self.tab, index) else { return };
        self.show_preview(index, tile.picked, window, cx);
    }

    fn show_preview(&mut self, index: usize, picked: Picked, window: &mut Window, cx: &mut Context<Self>) {
        self.close_preview(Some(&picked), window, cx);
        // Its own line says what Enter does, which an older note would hide.
        self.message = None;
        self.preview_generation += 1;
        self.progress = None;
        self.give(Job::Preview { generation: self.preview_generation, picked: picked.clone() });
        let fit = !starts_whole(&picked);
        self.preview = Some(Preview {
            tab: self.tab,
            index,
            name: name_of(&picked),
            picked,
            generation: self.preview_generation,
            picture: None,
            problem: None,
            fit,
            crop: Crop::default(),
            held: Vec::new(),
        });
    }

    /// Closes the preview, and lets go of what it fetched from Wallhaven
    /// unless `next`, the one opened in its place, needs it too.
    fn close_preview(&mut self, next: Option<&Picked>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.preview.take() else { return };
        if let Some((image, _)) = open.picture {
            cx.drop_image(image, Some(window));
        }
        let needed: Vec<&Wallpaper> = next.map(Picked::wallhavens).unwrap_or_default();
        for wallpaper in open.picked.wallhavens() {
            if !needed.contains(&wallpaper) {
                self.give(Job::Discard(wallpaper.id.clone()));
            }
        }
    }

    fn act_in_preview(&mut self, action: PreviewAction, window: &mut Window, cx: &mut Context<Self>) {
        let screen = self.monitors.first().map(|monitor| (monitor.width, monitor.height));
        let room = self.room;
        let Some(open) = self.preview.as_mut() else { return };
        let waits = matches!(
            action,
            PreviewAction::Apply | PreviewAction::MoveCrop(..) | PreviewAction::Resize(_) | PreviewAction::ResetCrop
        );
        if waits && open.picture.is_none() && open.problem.is_none() {
            open.held.push(action);
            return;
        }
        let size = open.picture.as_ref().map(|(_, size)| *size);
        // Two are joined at the monitor's own size, so there is nothing to crop.
        let joined = matches!(open.picked, Picked::Pair(_));
        let fitting = open.fit && screen.is_some() && size.is_some() && !joined;
        match action {
            PreviewAction::Apply => {
                if open.picture.is_none() || self.applying.is_some() {
                    return;
                }
                let (picked, name, fit, crop) = (open.picked.clone(), open.name.clone(), open.fit, open.crop);
                self.apply(picked, name, |monitor| {
                    if fit { monitor.map(|monitor| Fit::Crop(crop, monitor)) } else { Some(Fit::Everywhere) }
                });
            }
            PreviewAction::Download => {
                if let Picked::Wallhaven(wallpaper) = &open.picked {
                    let wallpaper = wallpaper.clone();
                    self.download(wallpaper);
                }
            }
            PreviewAction::MoveCrop(dx, dy) if fitting => {
                let (size, screen) = (size.unwrap_or((1, 1)), screen.unwrap_or((1, 1)));
                open.crop.moved((f64::from(dx), f64::from(dy)), crop::shown_at(size, room), size, screen);
            }
            PreviewAction::Resize(steps) if fitting => {
                let (size, screen) = (size.unwrap_or((1, 1)), screen.unwrap_or((1, 1)));
                open.crop.resized(steps, crop::shown_at(size, room), size, screen);
            }
            PreviewAction::ResetCrop if fitting => {
                open.crop = Crop::default();
                if let (Some(size), Some(screen)) = (size, screen) {
                    open.crop.clamp(size, screen);
                }
            }
            PreviewAction::ToggleFit if !joined => open.fit = !open.fit,
            PreviewAction::Swap => {
                if let (Picked::Pair(pair), None) = (&open.picked, &self.applying) {
                    let Pair { left, right, size } = (**pair).clone();
                    let index = open.index;
                    self.swapped = !self.swapped;
                    let turned = Pair { left: right, right: left, size };
                    self.show_preview(index, Picked::Pair(Box::new(turned)), window, cx);
                }
            }
            PreviewAction::Step(step) => {
                let (tab, index) = (open.tab, open.index);
                let count = self.tile_count(tab);
                // Stepping through right halves, the left one's own tile is passed over.
                let with_mark = joined && tab != Tab::Pairs;
                let is_mark = |at: usize| {
                    with_mark
                        && self.mark.as_ref().map(|mark| &mark.key)
                            == self.tile_at(tab, at).map(|tile| tile.key).as_ref()
                };
                let mut next = grid::step(index, step, count);
                if is_mark(next) {
                    next = grid::step(next, step, count);
                }
                if next != index && !is_mark(next) && self.applying.is_none() {
                    self.tab = tab;
                    self.set_cursor(next);
                    if with_mark {
                        self.open_joined(next, window, cx);
                    } else {
                        self.open_preview(next, window, cx);
                    }
                }
            }
            PreviewAction::Close => {
                let index = open.index;
                self.close_preview(None, window, cx);
                self.set_cursor(index);
                self.progress = None;
            }
            PreviewAction::MoveCrop(..)
            | PreviewAction::Resize(_)
            | PreviewAction::ResetCrop
            | PreviewAction::ToggleFit => {}
        }
    }

    // ── Drawing ──────────────────────────────────────────────────────────

    fn header(&self) -> Div {
        let tab = |which: Tab| {
            let active = self.tab == which && self.preview.is_none();
            div()
                .flex_none()
                .px(px(14.0))
                .py(px(5.0))
                .rounded(px(8.0))
                .text_size(px(13.5))
                .when(active, |pill| pill.bg(rgb(SELECTED.get())).text_color(rgb(TEXT.get())))
                .when(!active, |pill| pill.text_color(rgb(MUTED.get())))
                .child(which.name())
        };
        let mut chips =
            div().flex_1().min_w_0().flex().flex_row().items_center().justify_end().gap(px(6.0)).overflow_hidden();
        if let Some(open) = &self.preview {
            chips = chips.child(
                div().min_w_0().truncate().text_size(px(13.0)).text_color(rgb(TEXT.get())).child(open.name.clone()),
            );
            if let Some((_, (width, height))) = &open.picture {
                chips = chips.child(chip(format!("{width} × {height}"), MUTED.get()));
            }
        } else if self.tab == Tab::Wallhaven {
            if !self.search.ratio.is_empty() {
                chips = chips.child(chip(self.search.ratio.replace('x', ":"), MUTED.get()));
            }
            let purity: Vec<&str> = ["SFW", "Sketchy", "NSFW"]
                .iter()
                .zip(self.search.purity)
                .filter(|(name, on)| *on && (**name != "NSFW" || !self.config.wallhaven.api_key.is_empty()))
                .map(|(name, _)| *name)
                .collect();
            chips =
                chips.child(chip(if purity.is_empty() { "SFW".to_owned() } else { purity.join(" + ") }, MUTED.get()));
        } else if self.tab == Tab::Local {
            chips = chips.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(rgb(MUTED.get()))
                    .child(shown_path(&self.folder)),
            );
        }
        if let Some(monitor) = self.monitors.first() {
            chips = chips.child(chip(format!("{} {}×{}", monitor.name, monitor.width, monitor.height), MUTED.get()));
        }
        div()
            .flex_none()
            .h(px(HEADER_HEIGHT))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .px(px(grid::MARGIN))
            .border_b_1()
            .border_color(rgb(EDGE.get()))
            .child(tab(Tab::Local))
            .child(tab(Tab::Wallhaven))
            .children(self.wide().map(|_| tab(Tab::Pairs)))
            .child(div().w(px(14.0)))
            .child(chips)
    }

    fn grid(&self, rows: usize, tile_width: f32, cx: &mut Context<Self>) -> AnyElement {
        uniform_list(
            "tiles",
            rows,
            cx.processor(move |this, range: Range<usize>, window, cx| {
                this.keep_thumbs_near(&range, window, cx);
                this.want_thumbnails(range.clone());
                let columns = this.columns;
                range
                    .map(|row| {
                        let mut line = div().flex().flex_row().gap(px(grid::GAP)).pb(px(grid::GAP));
                        for index in row * columns..(row + 1) * columns {
                            let Some(tile) = this.tile_at(this.tab, index) else { break };
                            line = line.child(this.tile(index, &tile, tile_width, cx));
                        }
                        line.into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .px(px(grid::MARGIN))
        .pt(px(grid::GAP))
        .into_any_element()
    }

    /// The shape of this tab's tiles: a pair's is the monitor's.
    fn tile_shape(&self) -> f32 {
        match (self.tab, self.wide()) {
            (Tab::Pairs, Some((width, height))) => height as f32 / width as f32,
            _ => TILE_SHAPE,
        }
    }

    fn tile(&self, index: usize, tile: &Tile, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let selected = index == self.cursor();
        let height = (width * self.tile_shape()).round();
        let picture: AnyElement = match self.thumbs.get(&tile.key) {
            Some(Thumb::Shown(image)) => img(ImageSource::Render(image.clone()))
                .w(px(width))
                .h(px(height))
                .rounded(px(TILE_RADIUS - 2.0))
                .object_fit(ObjectFit::Cover)
                // Each picture eases in as it arrives, never holding a key back.
                .with_animation(
                    ElementId::NamedInteger("fade".into(), hash(&tile.key)),
                    Animation::new(Duration::from_millis(220)).with_easing(ease_out_quint()),
                    |picture, delta| picture.opacity(delta),
                )
                .into_any_element(),
            Some(Thumb::Failed(label)) => placeholder(width, height, label, PROBLEM.get()),
            None => placeholder(width, height, "", MUTED.get()),
        };
        let mut label = div()
            .h(px(LABEL_HEIGHT))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(4.0))
            .text_size(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(if selected { rgb(TEXT.get()) } else { faded(TEXT.get(), 0.8) })
                    .child(tile.name.clone()),
            );
        if !tile.detail.is_empty() {
            label = label.child(div().flex_none().text_color(rgb(MUTED.get())).child(tile.detail.clone()));
        }
        if let Some(mark) = &tile.mark {
            label = label.child(
                div()
                    .flex_none()
                    .px(px(5.0))
                    .rounded(px(4.0))
                    .bg(faded(status::purity_colour(mark), 0.25))
                    .text_color(rgb(status::purity_colour(mark)))
                    .child(mark.clone()),
            );
        }
        let mut frame =
            div().relative().w(px(width)).h(px(height)).rounded(px(TILE_RADIUS - 2.0)).overflow_hidden().child(picture);
        if let Some(badge) = self.label_of(tile) {
            frame = frame.child(
                div()
                    .absolute()
                    .top(px(8.0))
                    .left(px(8.0))
                    .px(px(7.0))
                    .py(px(1.0))
                    .rounded(px(6.0))
                    .bg(faded(BACKGROUND.get(), 0.85))
                    .text_size(px(11.0))
                    .text_color(rgb(badge.colour()))
                    .child(badge.words()),
            );
        }
        let body = div()
            .id(("tile", index))
            .flex_none()
            .w(px(width + 8.0))
            .p(px(4.0))
            .rounded(px(TILE_RADIUS + 2.0))
            .border_2()
            .border_color(gpui::transparent_black())
            .when(!selected, |body| body.hover(|style| style.bg(faded(SELECTED.get(), 0.5))))
            .child(frame)
            .child(label)
            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                this.forget_note();
                this.set_cursor(index);
                cx.notify();
            }));
        if selected {
            // The selection eases in where the cursor lands.
            body.with_animation(
                ElementId::NamedInteger("picked".into(), (index as u64) << 2 | self.tab as u64),
                Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
                |body, delta| body.bg(faded(SELECTED.get(), delta)).border_color(faded(ACCENT.get(), delta)),
            )
            .into_any_element()
        } else {
            body.into_any_element()
        }
    }

    /// The picture large, darkened outside the crop.
    fn preview_view(&self, open: &Preview) -> AnyElement {
        let (picture, size) = match (&open.picture, &open.problem) {
            (Some((picture, size)), _) => (picture.clone(), *size),
            (None, Some(problem)) => return note(problem.clone(), PROBLEM.get()),
            (None, None) => {
                let text = match &self.progress {
                    Some((id, share))
                        if *share < 1.0 && open.picked.wallhavens().iter().any(|wallpaper| wallpaper.id == *id) =>
                    {
                        format!("Downloading… {:.0}%", share * 100.0)
                    }
                    _ if matches!(open.picked, Picked::Pair(_)) => "Joining…".to_owned(),
                    _ => "Opening…".to_owned(),
                };
                let share = self
                    .progress
                    .as_ref()
                    .filter(|(id, _)| open.picked.wallhavens().iter().any(|wallpaper| wallpaper.id == *id))
                    .map_or(0.0, |(_, share)| *share);
                return div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .child(div().text_size(px(14.0)).text_color(rgb(MUTED.get())).child(text))
                    .child(
                        div()
                            .w(px(240.0))
                            .h(px(4.0))
                            .rounded(px(2.0))
                            .bg(rgb(EDGE.get()))
                            .child(div().h_full().w(px(240.0 * share)).rounded(px(2.0)).bg(rgb(ACCENT.get()))),
                    )
                    .into_any_element();
            }
        };
        let shown = crop::shown_at(size, self.room);
        let at = |area: Area| {
            div()
                .absolute()
                .left(px(PREVIEW_MARGIN + area.x as f32))
                .top(px(PREVIEW_MARGIN + area.y as f32))
                .w(px(area.width.max(0.0) as f32))
                .h(px(area.height.max(0.0) as f32))
        };
        let mut view = div().relative().size_full().child(
            at(shown).child(img(ImageSource::Render(picture)).size_full().rounded(px(6.0)).object_fit(ObjectFit::Fill)),
        );
        let screen = self.monitors.first();
        let crops = open.fit && !matches!(open.picked, Picked::Pair(_));
        if let (true, Some(screen)) = (crops, screen) {
            let monitor = (screen.width, screen.height);
            let cut = open.crop.on_screen(shown, size, monitor);
            let shade = faded(0x000000, 0.55);
            let (right, bottom) = (shown.x + shown.width, shown.y + shown.height);
            let (cut_right, cut_bottom) = (cut.x + cut.width, cut.y + cut.height);
            for area in [
                Area { x: shown.x, y: shown.y, width: shown.width, height: cut.y - shown.y },
                Area { x: shown.x, y: cut_bottom, width: shown.width, height: bottom - cut_bottom },
                Area { x: shown.x, y: cut.y, width: cut.x - shown.x, height: cut.height },
                Area { x: cut_right, y: cut.y, width: right - cut_right, height: cut.height },
            ] {
                if area.width > 0.0 && area.height > 0.0 {
                    view = view.child(at(area).bg(shade));
                }
            }
            let rect = open.crop.rect(size, monitor);
            view = view.child(
                at(cut)
                    .border_2()
                    .border_color(faded(TEXT.get(), 0.9))
                    .rounded(px(2.0))
                    .flex()
                    .items_end()
                    .justify_end()
                    .child(
                        div()
                            .m(px(6.0))
                            .px(px(7.0))
                            .py(px(1.0))
                            .rounded(px(6.0))
                            .bg(faded(BACKGROUND.get(), 0.85))
                            .text_size(px(11.5))
                            .text_color(rgb(TEXT.get()))
                            .child(format!(
                                "{}×{} → {} {}×{}",
                                rect.width, rect.height, screen.name, screen.width, screen.height
                            )),
                    ),
            );
        }
        view.into_any_element()
    }

    fn status(&self, count: usize) -> StatusLine {
        StatusLine {
            tab: self.tab.name(),
            blocks: self.status_blocks(),
            left: self.status_left(),
            right: self.status_right(count),
        }
    }

    /// What the tab is narrowed to and how it is sorted, or what the preview
    /// would do with the picture.
    fn status_blocks(&self) -> Vec<Span> {
        if let Some(open) = &self.preview {
            return vec![match &open.picked {
                Picked::Pair(_) => ("Joined".to_owned(), status::purple()),
                _ if open.fit => ("Crop".to_owned(), status::yellow()),
                _ => ("Whole".to_owned(), status::cyan()),
            }];
        }
        let folder = |shown: &Option<String>| match shown {
            Some(shown) => (shown.clone(), status::cyan()),
            None => ("All folders".to_owned(), TEXT.get()),
        };
        match self.tab {
            Tab::Local if local::folders(&self.listed).is_empty() => Vec::new(),
            Tab::Local => vec![folder(&self.shown_folder)],
            Tab::Pairs => vec![folder(&self.pairs_folder)],
            Tab::Wallhaven => {
                let arrow = match (self.search.sorting, self.search.order) {
                    (Sorting::Random, _) => "",
                    (_, Order::Desc) => " ↓",
                    (_, Order::Asc) => " ↑",
                };
                vec![
                    (self.search.category_names(), status::categories_colour(self.search.categories)),
                    (format!("{}{arrow}", self.search.sorting.name()), TEXT.get()),
                ]
            }
        }
    }

    fn status_right(&self, count: usize) -> Vec<Span> {
        let mut right = Vec::new();
        if self.tab == Tab::Wallhaven && !self.search.words.is_empty() && self.line.is_none() {
            right.push((format!("“{}”", self.search.words), ACCENT.get()));
        }
        if !self.downloading.is_empty() {
            let share = self.progress.as_ref().filter(|(id, _)| self.downloading.contains(id));
            let share = share.map(|(_, share)| format!(" {:.0}%", share * 100.0)).unwrap_or_default();
            right.push((format!("saving {}…{share}", self.downloading.len()), Label::Saving.colour()));
        }
        if self.searching {
            right.push(("searching…".to_owned(), ACCENT.get()));
        }
        let waiting = self.keys.waiting();
        if !waiting.is_empty() {
            right.push((waiting, TEXT.get()));
        }
        if let Some(open) = &self.preview {
            right.push((format!("{} / {}", open.index + 1, self.tile_count(open.tab)), TEXT.get()));
            return right;
        }
        if let (Tab::Wallhaven, Some(Ok(page))) = (self.tab, &self.page) {
            right.push((format!("page {} of {}", self.search.page, page.pages), MUTED.get()));
        }
        if count > 0 {
            right.push((format!("{} / {count}", self.cursor() + 1), TEXT.get()));
        }
        right
    }

    fn status_left(&self) -> Left {
        if let Some(line) = &self.line {
            let asked = match line.kind {
                LineKind::Search => "Search Wallhaven",
                LineKind::Page => &format!("Go to page (1 to {})", self.pages()),
            };
            return Left::Typed(format!("{asked}: {}", line.text));
        }
        let then = if self.quitting { ", then closing: q again closes now" } else { "" };
        if let Some(name) = &self.applying {
            let share = match &self.progress {
                Some((id, share)) if *share < 1.0 && !self.downloading.contains(id) => {
                    format!(" {:.0}%", share * 100.0)
                }
                _ => String::new(),
            };
            return Left::Said(format!("Setting {name}…{share}{then}"), ACCENT.get());
        }
        if self.quitting && !self.downloading.is_empty() {
            return Left::Said(format!("Saving…{then}"), ACCENT.get());
        }
        match &self.message {
            Some(Message::Note(text)) => return Left::Said(text.clone(), status::green()),
            Some(Message::Problem(text)) => return Left::Said(text.clone(), PROBLEM.get()),
            None => {}
        }
        if let Some(open) = &self.preview {
            return Left::About(self.about_preview(open));
        }
        if let Some(mark) = self.mark.as_ref().filter(|_| self.tab != Tab::Pairs) {
            return Left::About(vec![
                (name_of(&mark.picked), TEXT.get()),
                (Label::LeftHalf.words().to_owned(), Label::LeftHalf.colour()),
                ("now pick the right one".to_owned(), MUTED.get()),
            ]);
        }
        match (self.tab, &self.local, &self.page) {
            (Tab::Local, Some(Err(problem)), _) | (Tab::Wallhaven, _, Some(Err(problem))) => {
                Left::Said(problem.clone(), PROBLEM.get())
            }
            _ => Left::About(self.about_selected()),
        }
    }

    fn about_preview(&self, open: &Preview) -> Vec<Span> {
        let does = match (open.fit, self.monitors.first()) {
            (_, Some(monitor)) if matches!(open.picked, Picked::Pair(_)) => {
                format!("For {}: Enter saves it in {} and sets it there", monitor.name, self.joined_folder())
            }
            (true, Some(monitor)) => format!("Fit to {}: Enter crops and sets it there", monitor.name),
            (true, None) => "No monitor from Hyprland to fit to".to_owned(),
            (false, _) if matches!(open.picked, Picked::Wallhaven(_)) => {
                "The original: Enter sets it on every monitor, d only saves it, f crops it".to_owned()
            }
            (false, _) => "The whole picture, on every monitor".to_owned(),
        };
        let label = self.tile_at(open.tab, open.index).filter(|tile| tile.picked == open.picked);
        let label = label.and_then(|tile| self.label_of(&tile));
        let label = label.map(|label| (label.words().to_owned(), label.colour()));
        [(does, MUTED.get())].into_iter().chain(label).collect()
    }

    /// The picture under the cursor: its name, its label, then what is known of it.
    fn about_selected(&self) -> Vec<Span> {
        let Some(tile) = self.tile_at(self.tab, self.cursor()) else { return Vec::new() };
        let mut spans = vec![(tile.name.clone(), TEXT.get())];
        spans.extend(self.label_of(&tile).map(|label| (label.words().to_owned(), label.colour())));
        spans.extend(tile.mark.as_ref().map(|mark| (mark.clone(), status::purity_colour(mark))));
        let bytes = match &tile.picked {
            Picked::File(_) => {
                let picture = self.local.iter().flatten().flatten().nth(self.cursor());
                if let Some(picture) = picture.filter(|one| self.shown_folder.is_none() && !one.folder.is_empty()) {
                    spans.push((picture.folder.clone(), status::cyan()));
                }
                picture.map_or(0, |picture| picture.bytes)
            }
            Picked::Wallhaven(wallpaper) => {
                spans.push((tile.detail.clone(), MUTED.get()));
                wallpaper.file_size
            }
            Picked::Pair(_) => {
                spans.push(("edges and colours match, the best first".to_owned(), MUTED.get()));
                0
            }
        };
        if bytes > 0 {
            spans.push((format!("{:.1} MB", bytes as f64 / 1e6), MUTED.get()));
        }
        spans.retain(|(words, _)| !words.is_empty());
        spans
    }

    fn hints(&self, count: usize) -> Hints {
        match self.line.as_ref().map(|line| line.kind) {
            Some(LineKind::Search) => return Hints::Searching,
            Some(LineKind::Page) => return Hints::Paging,
            None => {}
        }
        match (&self.preview, self.tab) {
            (Some(open), _) if matches!(open.picked, Picked::Pair(_)) => Hints::Joined,
            (Some(open), _) if open.fit => Hints::Fitting,
            (Some(_), _) => Hints::Whole,
            (None, _) if count == 0 => Hints::Empty,
            (None, Tab::Pairs) => Hints::Pairs,
            (None, _) if self.mark.is_some() => Hints::Joining,
            (None, Tab::Local) => Hints::Local,
            (None, Tab::Wallhaven) => Hints::Wallhaven,
        }
    }

    /// The folder joined pictures go in, as the config writes it.
    fn joined_folder(&self) -> String {
        shown_path(&self.folder.join(self.config.folders.joined.trim()))
    }

    fn empty_note(&self) -> AnyElement {
        match self.tab {
            Tab::Local => match &self.local {
                None => note("Reading the folder…", MUTED.get()),
                Some(Err(problem)) => note(problem.clone(), PROBLEM.get()),
                Some(Ok(_)) => note(
                    format!("No pictures in {} yet: Tab and Enter bring one from Wallhaven", shown_path(&self.folder)),
                    MUTED.get(),
                ),
            },
            Tab::Wallhaven => match &self.page {
                _ if self.searching => note("Searching Wallhaven…", MUTED.get()),
                Some(Err(problem)) => note(problem.clone(), PROBLEM.get()),
                _ => note("Nothing found: / searches again, c and s change what is asked", MUTED.get()),
            },
            Tab::Pairs if self.wide().is_none() => note("Pairs need a monitor of 21:9 or wider", MUTED.get()),
            Tab::Pairs if self.finding_pairs || self.suggestions.is_none() => {
                note("Comparing the pictures…", MUTED.get())
            }
            Tab::Pairs => note("No new pairs whose edges and colours match: m joins any two you pick", MUTED.get()),
        }
    }
}

impl Render for WallWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        viewer::palette::refresh();
        let size = window.viewport_size();
        let (width, height) = (size.width.as_f32(), size.height.as_f32());
        let view_height = height - HEADER_HEIGHT - STATUS_HEIGHT - FOOTER_HEIGHT;
        self.room = (
            f64::from((width - 2.0 * PREVIEW_MARGIN).max(1.0)),
            f64::from((view_height - 2.0 * PREVIEW_MARGIN).max(1.0)),
        );
        // A pair is two pictures wide.
        self.columns = if self.tab == Tab::Pairs { (grid::columns(width) / 2).max(1) } else { grid::columns(width) };
        let tile_width = grid::tile_width(width, self.columns) - 8.0;
        let row_height = tile_width * self.tile_shape() + LABEL_HEIGHT + 8.0 + grid::GAP;
        self.rows_on_screen = (view_height / row_height).floor().max(1.0) as usize;
        let count = self.tile_count(self.tab);
        self.cursors[self.tab as usize] = self.cursor().min(count.saturating_sub(1));
        let rows = count.div_ceil(self.columns);
        if self.scroll_to_cursor && self.preview.is_none() {
            self.scroll.scroll_to_item(self.cursor() / self.columns, ScrollStrategy::Nearest);
            self.scroll_to_cursor = false;
        }
        let view = match &self.preview {
            Some(open) => self.preview_view(open),
            None if count == 0 => self.empty_note(),
            None => self.grid(rows, tile_width, cx),
        };
        let status = self.status(count);
        let mut hints = footer::hints(self.hints(count));
        if self.wide().is_none() {
            hints.retain(|(key, _)| *key != "m");
        }
        let wallhavens = self.preview.as_ref().is_some_and(|open| matches!(open.picked, Picked::Wallhaven(_)));
        if self.preview.is_some() && !wallhavens {
            hints.retain(|hint| *hint != footer::DOWNLOAD);
        }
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
            .child(status::draw(status, width))
            .child(hint_row(&hints, window))
    }
}

/// Whether a thumbnail is of a picture in the folder, kept under its version,
/// rather than one of Wallhaven's or a pair's.
fn of_folder(key: &str) -> bool {
    !key.starts_with("wh:") && !key.starts_with("pair:")
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Whether a picture is set as it is unless a crop is asked for. One from
/// Wallhaven is: what is saved is then the original, which `m` can still join
/// with another, where a crop to the monitor is good for nothing else.
fn starts_whole(picked: &Picked) -> bool {
    matches!(picked, Picked::Wallhaven(_))
}

/// What a picture is called in the header and the status line.
fn name_of(picked: &Picked) -> String {
    match picked {
        Picked::File(path) => file_name(path),
        Picked::Wallhaven(wallpaper) => wallpaper.id.clone(),
        Picked::Pair(pair) => format!("{} + {}", pair.left.stem(), pair.right.stem()),
    }
}

fn pair_key(pair: &Suggestion) -> String {
    format!("pair:{}\n{}", pair.left.version(), pair.right.version())
}

fn pair_tile(pair: &Suggestion, size: Size) -> Tile {
    let source = |picture: &Picture| (picture.path.clone(), picture.version());
    let (left, right) = (Picked::File(pair.left.path.clone()), Picked::File(pair.right.path.clone()));
    let picked = Picked::Pair(Box::new(Pair { left, right, size }));
    Tile {
        key: pair_key(pair),
        name: name_of(&picked),
        detail: String::new(),
        mark: None,
        picked,
        source: Some(thumbs::Source::Pair { left: source(&pair.left), right: source(&pair.right), size }),
        showing: false,
    }
}

fn wallhaven_tile(wallpaper: &Wallpaper, showing: Option<&PathBuf>) -> Tile {
    let stem = wallpaper.file_stem();
    let detail = wallpaper.size().map(|(width, height)| format!("{width}×{height}")).unwrap_or_default();
    Tile {
        key: format!("wh:{}", wallpaper.id),
        name: wallpaper.id.clone(),
        detail,
        mark: (!wallpaper.purity.is_empty() && wallpaper.purity != "sfw").then(|| wallpaper.purity.clone()),
        picked: Picked::Wallhaven(wallpaper.clone()),
        source: (!wallpaper.thumbnail().is_empty()).then(|| thumbs::Source::Web(wallpaper.thumbnail().to_owned())),
        showing: showing.and_then(|path| path.file_name()).is_some_and(|name| {
            name.to_string_lossy().starts_with(&format!("{stem}."))
                || name.to_string_lossy().starts_with(&format!("{stem}-fit-"))
        }),
    }
}

/// A folder under the home folder as `~/…`, as the config writes it.
fn shown_path(path: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|home| !home.as_os_str().is_empty());
    match home.and_then(|home| path.strip_prefix(home).ok().map(std::path::Path::to_owned)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

fn render_image(thumbnail: Thumbnail) -> Arc<RenderImage> {
    let (width, height) = thumbnail.size;
    let buffer = image::RgbaImage::from_raw(width, height, thumbnail.bgra)
        .unwrap_or_else(|| image::RgbaImage::new(width.max(1), height.max(1)));
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

fn hash(text: &str) -> u64 {
    picture_cache::fnv1a(text.as_bytes())
}

fn placeholder(width: f32, height: f32, text: &'static str, colour: u32) -> AnyElement {
    div()
        .w(px(width))
        .h(px(height))
        .rounded(px(TILE_RADIUS - 2.0))
        .bg(rgb(BAR.get()))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.0))
        .text_color(rgb(colour))
        .child(text)
        .into_any_element()
}

fn chip(text: String, colour: u32) -> Div {
    div()
        .flex_none()
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(7.0))
        .bg(rgb(BAR.get()))
        .border_1()
        .border_color(rgb(EDGE.get()))
        .text_size(px(12.0))
        .text_color(rgb(colour))
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallhaven::Thumbs;

    #[test]
    fn a_later_start_names_a_tab_only_for_wallhaven() {
        assert_eq!(Tab::asked(Tab::Local.word()), Some(None));
        assert_eq!(Tab::asked(Tab::Wallhaven.word()), Some(Some(Tab::Wallhaven)));
        assert_eq!(Tab::asked(b"show\n"), Some(None));
        assert_eq!(Tab::asked(b"quit"), None);
    }

    #[test]
    fn the_tabs_go_round_with_pairs_only_on_an_ultrawide_monitor() {
        assert_eq!(Tab::Local.next(1, true), Tab::Wallhaven);
        assert_eq!(Tab::Wallhaven.next(1, true), Tab::Pairs);
        assert_eq!(Tab::Pairs.next(1, true), Tab::Local);
        assert_eq!(Tab::Local.next(-1, true), Tab::Pairs);
        assert_eq!(Tab::Wallhaven.next(1, false), Tab::Local);
        assert_eq!(Tab::Local.next(-1, false), Tab::Wallhaven);
        assert_eq!(Tab::Pairs.next(1, false), Tab::Wallhaven, "left behind by a move to a narrow monitor");
    }

    #[test]
    fn a_pairs_tile_joins_the_two_files_for_the_monitor() {
        let picture = |name: &str| Picture {
            path: PathBuf::from("/w").join(name),
            name: name.to_owned(),
            folder: String::new(),
            modified: std::time::SystemTime::UNIX_EPOCH,
            bytes: 1,
        };
        let (left, right) = (picture("nord-1-a.jpg"), picture("nord-2-b.jpg"));
        let tile = pair_tile(&Suggestion { left, right, score: 0.1 }, (7680, 2160));
        assert_eq!(tile.name, "nord-1-a + nord-2-b");
        assert!(!of_folder(&tile.key) && of_folder(&picture("a.jpg").version()));
        let Picked::Pair(pair) = tile.picked else { panic!("not a pair") };
        assert_eq!((pair.left, pair.size), (Picked::File(PathBuf::from("/w/nord-1-a.jpg")), (7680, 2160)));
    }

    #[test]
    fn a_wallhaven_tile_knows_when_its_wallpaper_or_a_crop_of_it_is_on_screen() {
        let wallpaper = Wallpaper {
            id: "94x38z".to_owned(),
            path: "https://w.wallhaven.cc/full/94/wallhaven-94x38z.jpg".to_owned(),
            resolution: "3840x2160".to_owned(),
            file_type: "image/jpeg".to_owned(),
            file_size: 1,
            purity: "sketchy".to_owned(),
            thumbs: Thumbs { large: "https://th.wallhaven.cc/lg/94/94x38z.jpg".to_owned(), ..Thumbs::default() },
        };
        let crop = PathBuf::from("/w/wallhaven-94x38z-fit-2560x1440-640-360-2560x1440.jpg");
        let tile = wallhaven_tile(&wallpaper, Some(&crop));
        assert!(tile.showing);
        assert_eq!((tile.detail.as_str(), tile.mark.as_deref()), ("3840×2160", Some("sketchy")));
        assert!(!wallhaven_tile(&wallpaper, Some(&PathBuf::from("/w/wallhaven-94x38zz.jpg"))).showing);
        assert!(!wallhaven_tile(&wallpaper, None).showing);
    }

    #[test]
    fn a_thumbnail_that_could_not_be_fetched_does_not_call_itself_not_a_picture() {
        assert_eq!(failed_label("Could not fetch: timed out"), "Could not fetch");
        assert_eq!(failed_label("Wallhaven answered 503"), "Could not fetch");
        assert_eq!(failed_label("Not a picture: bad header"), "Not a picture");
        assert_eq!(failed_label("Could not read: permission denied"), "Could not read");
    }
}
