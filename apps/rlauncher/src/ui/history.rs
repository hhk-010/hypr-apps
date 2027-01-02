//! The clipboard view: the history on the left, a preview on the right.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{
    self, ColorImage, Frame, Label, Rect, RichText, ScrollArea, Stroke, TextureHandle, TextureOptions, Ui, vec2,
};

use super::icon_cache::{self, IconCache};
use super::list::Selection;
use super::motion::Glide;
use super::symbols::Symbol;
use super::theme::{ROW_HEIGHT, Theme};
use super::widgets::{self, Picture, Row, SelectedHighlight};
use crate::clipboard::formats;
use crate::clipboard::several::Picked;
use crate::clipboard::store::{ClipContent, ClipEntry, ClipboardStore};
use crate::{log, paths};

/// Share of the window's width given to the list.
const LIST_SHARE: f32 = 0.42;
const LIST_TOP_GAP: f32 = 4.0;
const PREVIEW_PADDING: i8 = 14;
/// Longest label in the list, and how much of a text is searched and shown.
const LABEL_MAX_CHARS: usize = 120;
const HAYSTACK_MAX_CHARS: usize = 4000;
const PREVIEW_MAX_CHARS: usize = 8000;

const SECONDS_PER_MINUTE: u64 = 60;
const SECONDS_PER_HOUR: u64 = 60 * SECONDS_PER_MINUTE;
const SECONDS_PER_DAY: u64 = 24 * SECONDS_PER_HOUR;

/// A history entry with the text the list shows and searches worked out once.
struct HistoryRow {
    entry: Arc<ClipEntry>,
    label: String,
    haystack: String,
}

impl HistoryRow {
    fn new(entry: Arc<ClipEntry>) -> Self {
        Self { label: label_for(&entry.content), haystack: haystack_for(&entry.content), entry }
    }
}

/// The one line that stands for an entry in the list.
fn label_for(content: &ClipContent) -> String {
    match content {
        ClipContent::Text { text } => first_line(text),
        ClipContent::Image { width, height, .. } => format!("Image {width} × {height}"),
        ClipContent::Files { paths } => match paths.as_slice() {
            [] => "No files".to_owned(),
            [only] => file_name(only),
            [first, rest @ ..] => format!("{} and {} more", file_name(first), rest.len()),
        },
    }
}

/// The first line with something on it, with runs of blanks squeezed.
fn first_line(text: &str) -> String {
    let line = text.lines().find(|line| !line.trim().is_empty()).unwrap_or("");
    let squeezed = line.split_whitespace().collect::<Vec<_>>().join(" ");
    squeezed.chars().take(LABEL_MAX_CHARS).collect()
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Lower-case text a query is looked for in.
fn haystack_for(content: &ClipContent) -> String {
    let text = match content {
        ClipContent::Text { text } => text.chars().take(HAYSTACK_MAX_CHARS).collect(),
        ClipContent::Image { width, height, .. } => format!("image picture {width}x{height}"),
        ClipContent::Files { paths } => {
            let paths: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
            format!("file {}", paths.join(" "))
        }
    };
    text.to_lowercase()
}

/// Every word of the query must appear somewhere; case does not matter.
fn matches(haystack: &str, query: &str) -> bool {
    query.to_lowercase().split_whitespace().all(|word| haystack.contains(word))
}

/// How long ago something was copied, in the largest unit that fits.
fn age_label(now: u64, copied_at: u64) -> String {
    let seconds = now.saturating_sub(copied_at);
    match seconds {
        seconds if seconds < SECONDS_PER_MINUTE => "now".to_owned(),
        seconds if seconds < SECONDS_PER_HOUR => format!("{}m", seconds / SECONDS_PER_MINUTE),
        seconds if seconds < SECONDS_PER_DAY => format!("{}h", seconds / SECONDS_PER_HOUR),
        seconds => format!("{}d", seconds / SECONDS_PER_DAY),
    }
}

/// The start of a text for the preview, and how many characters were left out.
fn preview_excerpt(text: &str) -> (String, usize) {
    let total = text.chars().count();
    let shown: String = text.chars().take(PREVIEW_MAX_CHARS).collect();
    (shown, total.saturating_sub(PREVIEW_MAX_CHARS))
}

fn text_caption(text: &str) -> String {
    let (characters, lines) = (text.chars().count(), text.lines().count().max(1));
    let plural = |count: usize| if count == 1 { "" } else { "s" };
    format!("Text · {characters} character{} · {lines} line{}", plural(characters), plural(lines))
}

/// The largest size at or below `natural` that fits `room`, same shape.
fn fit_inside(natural: egui::Vec2, room: egui::Vec2) -> egui::Vec2 {
    let scale = (room.x / natural.x).min(room.y / natural.y).min(1.0);
    natural * scale.max(0.0)
}

pub struct HistoryView {
    pub query: String,
    store: Arc<Mutex<ClipboardStore>>,
    /// Everything in the history, newest first.
    rows: Vec<HistoryRow>,
    /// Indexes into `rows` of the entries that match the query.
    matching: Vec<usize>,
    selection: Selection,
    glide: Glide,
    /// The ids of the entries picked to be pasted together, in that order.
    picks: Vec<u64>,
    /// Preview pictures by entry id; `None` when the file could not be read.
    pictures: HashMap<u64, Option<TextureHandle>>,
    /// Which of the selected entry's files still exist, by its id, so the
    /// disk is asked once per selection rather than on every frame.
    files_exist: Option<(u64, Vec<bool>)>,
}

impl HistoryView {
    pub fn new(store: Arc<Mutex<ClipboardStore>>) -> Self {
        let mut view = Self {
            query: String::new(),
            store,
            rows: Vec::new(),
            matching: Vec::new(),
            selection: Selection::default(),
            glide: Glide::default(),
            picks: Vec::new(),
            pictures: HashMap::new(),
            files_exist: None,
        };
        view.reload();
        view
    }

    /// Back to an empty query, the newest entry and nothing picked, as each
    /// time it opens.
    pub fn reset(&mut self) {
        self.picks.clear();
        self.query.clear();
        self.query_changed();
    }

    pub fn query_changed(&mut self) {
        self.selection.reset();
        self.filter();
    }

    /// Reads the history again after something was copied or removed. Once
    /// the user has moved down the list, the highlight stays on its entry
    /// rather than on its place, which a new copy at the top would shift.
    pub fn reload(&mut self) {
        let kept = self.selected().filter(|_| self.selection.index > 0).map(|entry| entry.id);
        let entries = self.store.lock().unwrap().entries();
        self.pictures.retain(|id, _| entries.iter().any(|entry| entry.id == *id));
        self.picks.retain(|id| entries.iter().any(|entry| entry.id == *id));
        self.rows = entries.into_iter().map(HistoryRow::new).collect();
        self.filter();
        let position = self.matching.iter().position(|row| Some(self.rows[*row].entry.id) == kept);
        if let Some(position) = position {
            self.selection.index = position;
        }
    }

    /// The preview pictures are textures of up to a few megabytes each, and
    /// the window is hidden nearly all the time, so they go when it hides; one
    /// is read again in a moment when it is next selected.
    pub fn release_pictures(&mut self) {
        self.pictures.clear();
        self.files_exist = None;
    }

    fn filter(&mut self) {
        let matching = self.rows.iter().enumerate().filter(|(_, row)| matches(&row.haystack, &self.query));
        self.matching = matching.map(|(index, _)| index).collect();
        self.selection.clamp(self.matching.len());
    }

    pub fn move_selection(&mut self, rows: isize) {
        self.selection.step(rows, self.matching.len());
    }

    pub fn selected(&self) -> Option<&Arc<ClipEntry>> {
        let row = *self.matching.get(self.selection.index)?;
        Some(&self.rows[row].entry)
    }

    /// Picks the selected entry, or puts it back when it was picked. Picks
    /// stay while the query changes, so they can come from several searches.
    pub fn pick_selected(&mut self) {
        let Some(id) = self.selected().map(|entry| entry.id) else { return };
        match self.picks.iter().position(|pick| *pick == id) {
            Some(position) => drop(self.picks.remove(position)),
            None => self.picks.push(id),
        }
    }

    /// On to the next row, staying on the last rather than wrapping round.
    pub fn move_down(&mut self) {
        if self.selection.index + 1 < self.matching.len() {
            self.move_selection(1);
        }
    }

    pub fn has_picks(&self) -> bool {
        !self.picks.is_empty()
    }

    pub fn drop_picks(&mut self) {
        self.picks.clear();
    }

    /// The picked entries in the order they were picked, those the query
    /// hides included.
    pub fn picked(&self) -> Vec<Picked> {
        let entry = |id: &u64| self.rows.iter().map(|row| &row.entry).find(|entry| entry.id == *id);
        self.picks.iter().filter_map(entry).map(|entry| self.as_picked(entry)).collect()
    }

    pub fn selected_as_picked(&self) -> Option<Picked> {
        self.selected().map(|entry| self.as_picked(entry))
    }

    fn as_picked(&self, entry: &Arc<ClipEntry>) -> Picked {
        Picked { entry: Arc::clone(entry), image_file: self.store.lock().unwrap().image_file(entry.id) }
    }

    /// Deletes the picked entries, or the selected one when none is picked.
    pub fn remove_selected(&mut self) {
        let ids = match self.picks.as_slice() {
            [] => self.selected().map(|entry| entry.id).into_iter().collect(),
            picks => picks.to_vec(),
        };
        for id in ids {
            self.store.lock().unwrap().remove(id);
        }
        self.reload();
    }

    pub fn clear(&mut self) {
        self.store.lock().unwrap().clear();
        self.reload();
    }

    /// Draws the list and the preview. True when a row was clicked; that row
    /// is then the selected one.
    pub fn show(&mut self, ui: &mut Ui, theme: &Theme, icons: &mut IconCache) -> bool {
        if self.matching.is_empty() {
            widgets::empty_note(ui, theme, self.empty_note());
            return false;
        }
        let list_width = ui.available_width() * LIST_SHARE;
        let list = egui::Panel::left("history-list").exact_size(list_width).resizable(false).frame(Frame::NONE);
        let shown = list.show_separator_line(false).show(ui, |ui| self.show_list(ui, theme, icons));
        let (edge, clicked) = (shown.response.rect, shown.inner);
        ui.painter().vline(edge.right(), edge.y_range(), Stroke::new(1.0, theme.divider));
        egui::CentralPanel::default()
            .frame(Frame::new().inner_margin(PREVIEW_PADDING))
            .show(ui, |ui| self.show_preview(ui, theme, icons));
        clicked
    }

    fn empty_note(&self) -> &'static str {
        if self.rows.is_empty() { "Nothing copied yet" } else { "No matching entries" }
    }

    fn show_list(&mut self, ui: &mut Ui, theme: &Theme, icons: &mut IconCache) -> bool {
        let (now, mut clicked) = (log::unix_seconds(), None);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (highlight, mut selected_row) = (SelectedHighlight::begin(ui), None);
            ui.add_space(LIST_TOP_GAP);
            for (position, row) in self.matching.iter().map(|index| &self.rows[*index]).enumerate() {
                let is_selected = position == self.selection.index;
                let response = if widgets::next_row_is_visible(ui, ROW_HEIGHT) {
                    let place = self.picks.iter().position(|pick| *pick == row.entry.id);
                    show_entry(ui, theme, icons, row, is_selected, place, now)
                } else {
                    // Out of sight: only its place is taken, with no icon asked for.
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::click()).1
                };
                if is_selected {
                    selected_row = Some(response.rect);
                }
                if is_selected && self.selection.scroll_pending {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    clicked = Some(position);
                }
            }
            if let Some(row) = selected_row {
                highlight.finish(ui, theme, &mut self.glide, row, self.selection.jumped);
            }
        });
        self.selection.drawn();
        self.selection.index = clicked.unwrap_or(self.selection.index);
        clicked.is_some()
    }

    fn show_preview(&mut self, ui: &mut Ui, theme: &Theme, icons: &mut IconCache) {
        let Some(entry) = self.selected().cloned() else { return };
        match &entry.content {
            ClipContent::Text { text } => show_text(ui, theme, text),
            ClipContent::Files { paths } => {
                if self.files_exist.as_ref().is_none_or(|(id, _)| *id != entry.id) {
                    self.files_exist = Some((entry.id, paths.iter().map(|path| path.exists()).collect()));
                }
                let exist = self.files_exist.as_ref().map_or(&[][..], |(_, exist)| exist);
                show_files(ui, theme, icons, paths, exist);
            }
            ClipContent::Image { width, height, .. } => {
                caption(ui, theme, &format!("Image · {width} × {height}"));
                let natural = vec2(*width as f32, *height as f32);
                match self.picture(ui.ctx(), entry.id) {
                    Some(picture) => show_picture(ui, &picture, natural),
                    None => caption(ui, theme, "The picture file is missing."),
                }
            }
        }
    }

    /// Loads an entry's preview picture the first time it is selected.
    fn picture(&mut self, ctx: &egui::Context, id: u64) -> Option<TextureHandle> {
        if !self.pictures.contains_key(&id) {
            let file = self.store.lock().unwrap().preview_file(id);
            self.pictures.insert(id, load_picture(ctx, id, &file));
        }
        self.pictures.get(&id)?.clone()
    }
}

fn load_picture(ctx: &egui::Context, id: u64, file: &Path) -> Option<TextureHandle> {
    let image = formats::decode_png(&std::fs::read(file).ok()?).ok()?;
    let size = [image.width() as usize, image.height() as usize];
    let pixels = ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    Some(ctx.load_texture(format!("clip-{id}"), pixels, TextureOptions::LINEAR))
}

/// `place` is where the entry comes among the picked ones, which its number
/// shows instead of its age.
fn show_entry(
    ui: &mut Ui,
    theme: &Theme,
    icons: &mut IconCache,
    row: &HistoryRow,
    selected: bool,
    place: Option<usize>,
    now: u64,
) -> egui::Response {
    let age = age_label(now, row.entry.copied_at);
    let number: Vec<String> = place.map(|place| (place + 1).to_string()).into_iter().collect();
    let (symbol, icon) = match &row.entry.content {
        ClipContent::Text { .. } => (Symbol::Text, None),
        ClipContent::Image { .. } => (Symbol::Image, None),
        ClipContent::Files { paths } => {
            (Symbol::File, paths.first().and_then(|path| icons.get(icon_cache::source_for_file(path))))
        }
    };
    let row = Row {
        picture: icon.map_or(Picture::Symbol(symbol), Picture::Icon),
        title: &row.label,
        subtitle: "",
        tag: &age,
        keys: &number,
        selected,
    };
    widgets::row(ui, theme, &row)
}

fn caption(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(RichText::new(text).font(Theme::detail_font()).color(theme.muted));
    ui.add_space(6.0);
}

fn show_text(ui: &mut Ui, theme: &Theme, text: &str) {
    caption(ui, theme, &text_caption(text));
    let (shown, left_out) = preview_excerpt(text);
    ScrollArea::vertical().id_salt("text-preview").auto_shrink(false).show(ui, |ui| {
        ui.add(Label::new(RichText::new(shown).font(Theme::code_font()).color(theme.text)).wrap());
        if left_out > 0 {
            caption(ui, theme, &format!("… and {left_out} more characters"));
        }
    });
}

fn show_picture(ui: &mut Ui, picture: &TextureHandle, natural: egui::Vec2) {
    let room = ui.available_size();
    let (area, _) = ui.allocate_exact_size(room, egui::Sense::hover());
    widgets::paint_icon(ui, picture, Rect::from_center_size(area.center(), fit_inside(natural, room)));
}

/// `exist` says which of `paths` are still on disk.
fn show_files(ui: &mut Ui, theme: &Theme, icons: &mut IconCache, paths: &[PathBuf], exist: &[bool]) {
    let plural = if paths.len() == 1 { "" } else { "s" };
    caption(ui, theme, &format!("{} file{plural}", paths.len()));
    ScrollArea::vertical().id_salt("files-preview").auto_shrink(false).show(ui, |ui| {
        for (path, exists) in paths.iter().zip(exist) {
            show_file(ui, theme, icons, path, *exists);
        }
    });
}

fn show_file(ui: &mut Ui, theme: &Theme, icons: &mut IconCache, path: &Path, exists: bool) {
    let icon = icons.get(icon_cache::source_for_file(path)).filter(|_| exists);
    let folder = path.parent().map(|parent| parent.to_string_lossy().into_owned()).unwrap_or_default();
    let row = Row {
        picture: icon.map_or(Picture::Symbol(Symbol::File), Picture::Icon),
        title: &file_name(path),
        subtitle: &paths::shortened(&folder),
        tag: if exists { "" } else { "missing" },
        keys: &[],
        selected: false,
    };
    widgets::row(ui, theme, &row);
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::clipboard::store::{self, Captured, Limits};
    use crate::config::ClipboardConfig;

    fn text(text: &str) -> ClipContent {
        ClipContent::Text { text: text.to_owned() }
    }

    fn files(paths: &[&str]) -> ClipContent {
        ClipContent::Files { paths: paths.iter().map(PathBuf::from).collect() }
    }

    fn view_with(folder: &TempDir, copies: &[&str]) -> HistoryView {
        let limits = Limits::from(&ClipboardConfig::default());
        let clipboard = Arc::new(Mutex::new(ClipboardStore::open(folder.path().join("clipboard"), limits)));
        for copy in copies {
            store::record(&clipboard, &Captured::Text((*copy).to_owned())).unwrap();
        }
        HistoryView::new(clipboard)
    }

    fn selected_text(view: &HistoryView) -> Option<String> {
        match &view.selected()?.content {
            ClipContent::Text { text } => Some(text.clone()),
            other => Some(format!("{other:?}")),
        }
    }

    #[test]
    fn text_label_is_its_first_real_line_squeezed_and_capped() {
        assert_eq!(label_for(&text("\r\n\n   hello    there\tworld  \nsecond")), "hello there world");
        assert_eq!(label_for(&text(&"x".repeat(500))).chars().count(), LABEL_MAX_CHARS);
        assert_eq!(label_for(&text("  \n ")), "");
    }

    #[test]
    fn image_and_file_labels_say_what_they_are() {
        assert_eq!(label_for(&ClipContent::Image { width: 1920, height: 1080, hash: 0 }), "Image 1920 × 1080");
        assert_eq!(label_for(&files(&["/Docs/Report.pdf"])), "Report.pdf");
        assert_eq!(label_for(&files(&["/a.pdf", "/b.docx", "/c.txt"])), "a.pdf and 2 more");
        assert_eq!(label_for(&files(&[])), "No files");
        let root = "/";
        assert_eq!(label_for(&ClipContent::Files { paths: vec![PathBuf::from(root)] }), root);
    }

    #[test]
    fn search_needs_every_word_and_ignores_case() {
        let haystack = haystack_for(&text("Quarterly REPORT for Ångström Ltd"));
        assert!(matches(&haystack, "report"));
        assert!(matches(&haystack, "LTD  quarter"));
        assert!(matches(&haystack, "ångström"));
        assert!(matches(&haystack, ""));
        assert!(!matches(&haystack, "report missing"));
    }

    #[test]
    fn images_and_files_are_found_by_kind_and_name() {
        assert!(matches(&haystack_for(&ClipContent::Image { width: 800, height: 600, hash: 0 }), "image"));
        assert!(matches(&haystack_for(&ClipContent::Image { width: 800, height: 600, hash: 0 }), "800x600"));
        let copied = haystack_for(&files(&["/Docs/Annual Report.PDF"]));
        assert!(matches(&copied, "annual pdf") && matches(&copied, "file") && matches(&copied, "docs"));
    }

    #[test]
    fn age_uses_the_largest_unit_that_fits() {
        let now = 1_000_000;
        for (seconds_ago, label) in [
            (0, "now"),
            (59, "now"),
            (60, "1m"),
            (3599, "59m"),
            (3600, "1h"),
            (86_399, "23h"),
            (86_400, "1d"),
            (864_000, "10d"),
        ] {
            assert_eq!(age_label(now, now - seconds_ago), label, "{seconds_ago}s ago");
        }
        assert_eq!(age_label(now, now + 500), "now", "a clock that went backwards");
    }

    #[test]
    fn long_text_is_cut_for_the_preview_and_the_rest_counted() {
        let (shown, left_out) = preview_excerpt(&"é".repeat(PREVIEW_MAX_CHARS + 25));
        assert_eq!(shown.chars().count(), PREVIEW_MAX_CHARS);
        assert_eq!(left_out, 25);
        assert_eq!(preview_excerpt("short"), ("short".to_owned(), 0));
    }

    #[test]
    fn text_caption_counts_characters_and_lines() {
        assert_eq!(text_caption("a"), "Text · 1 character · 1 line");
        assert_eq!(text_caption("ab\ncd\n"), "Text · 6 characters · 2 lines");
    }

    #[test]
    fn pictures_shrink_to_fit_but_never_grow() {
        assert_eq!(fit_inside(vec2(800.0, 400.0), vec2(400.0, 400.0)), vec2(400.0, 200.0));
        assert_eq!(fit_inside(vec2(100.0, 50.0), vec2(400.0, 400.0)), vec2(100.0, 50.0));
        assert_eq!(fit_inside(vec2(100.0, 1000.0), vec2(400.0, 500.0)), vec2(50.0, 500.0));
        assert_eq!(fit_inside(vec2(100.0, 100.0), vec2(-5.0, 50.0)), vec2(0.0, 0.0));
    }

    #[test]
    fn newest_entry_is_selected_and_the_query_narrows_the_list() {
        let folder = tempfile::tempdir().unwrap();
        let mut view = view_with(&folder, &["apple pie", "banana bread", "apple tart"]);
        assert_eq!(selected_text(&view).unwrap(), "apple tart");
        view.query = "APPLE".to_owned();
        view.query_changed();
        view.move_selection(1);
        assert_eq!(selected_text(&view).unwrap(), "apple pie");
        view.move_selection(1);
        assert_eq!(selected_text(&view).unwrap(), "apple tart", "wraps within the matches");
        view.query = "cherry".to_owned();
        view.query_changed();
        assert_eq!(view.selected(), None);
    }

    #[test]
    fn removing_the_selected_entry_selects_its_neighbour() {
        let folder = tempfile::tempdir().unwrap();
        let mut view = view_with(&folder, &["one", "two", "three"]);
        view.move_selection(2);
        view.remove_selected();
        assert_eq!(selected_text(&view).unwrap(), "two", "the last row moved up");
        view.remove_selected();
        view.remove_selected();
        assert_eq!(view.selected(), None);
        view.remove_selected();
    }

    fn picked_texts(view: &HistoryView) -> Vec<String> {
        let text = |picked: Picked| match &picked.entry.content {
            ClipContent::Text { text } => text.clone(),
            other => format!("{other:?}"),
        };
        view.picked().into_iter().map(text).collect()
    }

    #[test]
    fn entries_are_picked_in_order_across_searches_and_put_back() {
        let folder = tempfile::tempdir().unwrap();
        let mut view = view_with(&folder, &["one", "two", "three"]);
        for query in ["one", "three"] {
            view.query = query.to_owned();
            view.query_changed();
            view.pick_selected();
        }
        assert_eq!(picked_texts(&view), ["one", "three"]);
        store::record(&view.store, &Captured::Text("one".to_owned())).unwrap();
        view.reload();
        assert_eq!(picked_texts(&view), ["one", "three"], "an entry that moved up keeps its place");
        view.pick_selected();
        assert_eq!(picked_texts(&view), ["one"]);
        view.reset();
        assert!(!view.has_picks());
    }

    #[test]
    fn picking_moves_down_and_stops_at_the_last_row() {
        let folder = tempfile::tempdir().unwrap();
        let mut view = view_with(&folder, &["one", "two"]);
        for _ in 0..2 {
            view.pick_selected();
            view.move_down();
        }
        assert_eq!(picked_texts(&view), ["two", "one"]);
        assert_eq!(selected_text(&view).unwrap(), "one");
    }

    #[test]
    fn deleting_takes_the_picked_entries_and_leaves_the_selected_one() {
        let folder = tempfile::tempdir().unwrap();
        let mut view = view_with(&folder, &["one", "two", "three"]);
        for _ in 0..2 {
            view.pick_selected();
            view.move_down();
        }
        view.remove_selected();
        assert_eq!(selected_text(&view).unwrap(), "one");
        assert!(!view.has_picks());
        assert_eq!(view.rows.len(), 1);
    }

    #[test]
    fn a_new_copy_does_not_slide_another_entry_under_the_highlight() {
        let folder = tempfile::tempdir().unwrap();
        let mut view = view_with(&folder, &["one", "two", "three"]);
        view.move_selection(1);
        assert_eq!(selected_text(&view).unwrap(), "two");
        store::record(&view.store, &Captured::Text("four".to_owned())).unwrap();
        view.reload();
        assert_eq!(selected_text(&view).unwrap(), "two");
    }

    #[test]
    fn reload_picks_up_new_copies_and_clear_empties_everything() {
        let folder = tempfile::tempdir().unwrap();
        let mut view = view_with(&folder, &["first"]);
        store::record(&view.store, &Captured::Text("second".to_owned())).unwrap();
        assert_eq!(selected_text(&view).unwrap(), "first", "not reloaded yet");
        view.reload();
        assert_eq!(selected_text(&view).unwrap(), "second");
        view.clear();
        assert_eq!(view.selected(), None);
        assert!(view.store.lock().unwrap().entries().is_empty());
    }
}
