//! The window: the picture or video, a status line and a row of key hints
//! along the bottom, and the keys and mouse that move between files and
//! around a picture.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use eframe::egui::epaint::{Mesh, Vertex};
use eframe::egui::{
    self, Align2, Color32, Context, FontId, Rect, Sense, Shape, TextureFilter, TextureHandle, TextureOptions, Ui, Vec2,
    ViewportCommand, vec2,
};
use viewer::bars::{self, Areas, BACKGROUND, MUTED, PROBLEM, Status, TEXT};
use viewer::dialog::{self, Filter};
use viewer::file_name;
use viewer::keys::{Key, LineOutcome, keys_in};

use crate::folder::{Folder, Kind, PICTURES, VIDEOS};
use crate::footer;
use crate::keys::{self, Action, Keys, TypedLine};
use crate::loader::{self, Reply, Request};
use crate::view::{Rotation, View, Zoom};

/// How far `h`, `j`, `k` and `l` move a picture, in screen points.
const MOVE_STEP: f32 = 48.0;
const ZOOM_STEP: f32 = 1.25;
/// How far the mouse wheel goes for one `ZOOM_STEP`, in points.
const WHEEL_PER_STEP: f32 = 50.0;
/// Pictures decoded ahead on either side of the one on screen, so `n` and `p`
/// find them ready. Each is kept whole on the graphics card, so not many.
const PICTURES_AHEAD: usize = 1;

const FILES: Filter = Filter { title: "Open a picture or video", name: "Pictures and videos", extensions: &ALL_KINDS };
const ALL_KINDS: [&str; PICTURES.len() + VIDEOS.len()] = {
    let mut all = [""; PICTURES.len() + VIDEOS.len()];
    let mut index = 0;
    while index < all.len() {
        all[index] = if index < PICTURES.len() { PICTURES[index] } else { VIDEOS[index - PICTURES.len()] };
        index += 1;
    }
    all
};

/// Mipmaps keep a large photo smooth when it is shrunk to fit the window.
const SMOOTH: TextureOptions = TextureOptions { mipmap_mode: Some(TextureFilter::Linear), ..TextureOptions::LINEAR };

enum Message {
    Note(String),
    Problem(String),
}

/// A decoded picture on the graphics card.
struct Shown {
    /// The picture's own size in pixels.
    size: Vec2,
    texture: TextureHandle,
}

pub struct Viewer {
    requests: Sender<Request>,
    replies: Receiver<Reply>,
    /// Counts reloads, so a picture decoded before one is dropped.
    generation: u64,
    /// The pictures last asked of the loader, to ask again only when they change.
    asked: Vec<PathBuf>,
    folder: Option<Folder>,
    pictures: HashMap<PathBuf, Shown>,
    /// Pictures that would not decode, and why.
    problems: HashMap<PathBuf, String>,
    view: View,
    fullscreen: bool,
    keys: Keys,
    line: Option<TypedLine>,
    message: Option<Message>,
    picked: Option<Receiver<Option<PathBuf>>>,
}

impl Viewer {
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<PathBuf>) -> Self {
        let ctx = cc.egui_ctx.clone();
        // Ctrl with + and - would scale the whole interface.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        let wake = ctx.clone();
        let (requests, replies) = loader::spawn(move || wake.request_repaint());
        let mut viewer = Self {
            requests,
            replies,
            generation: 0,
            asked: Vec::new(),
            folder: None,
            pictures: HashMap::new(),
            problems: HashMap::new(),
            view: View::default(),
            fullscreen: false,
            keys: Keys::default(),
            line: None,
            message: None,
            picked: None,
        };
        if let Some(path) = file {
            viewer.open(&path, &ctx);
        }
        viewer
    }

    /// Opens `path` and the folder around it; a folder opens at its first file.
    fn open(&mut self, path: &Path, ctx: &Context) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        match Folder::open(&path) {
            Ok(folder) => {
                self.folder = Some(folder);
                self.arrive(ctx);
            }
            Err(problem) => {
                self.message = Some(Message::Problem(format!("{} did not open: {problem}", file_name(&path))))
            }
        }
    }

    /// Shows the folder's current file as it was just reached: fitted and upright.
    fn arrive(&mut self, ctx: &Context) {
        let Some(folder) = &self.folder else { return };
        let path = folder.current().to_owned();
        self.view = View::default();
        self.message = None;
        ctx.send_viewport_cmd(ViewportCommand::Title(format!("{} — rView", file_name(&path))));
    }

    fn take_replies(&mut self, ctx: &Context) {
        while let Ok(Reply { generation, path, picture }) = self.replies.try_recv() {
            if generation != self.generation {
                continue;
            }
            match picture {
                Ok(picture) => {
                    let size = vec2(picture.size[0] as f32, picture.size[1] as f32);
                    let texture = ctx.load_texture(file_name(&path), picture.image, SMOOTH);
                    self.pictures.insert(path, Shown { size, texture });
                }
                Err(problem) => {
                    self.problems.insert(path, problem);
                }
            }
        }
    }

    /// Asks for the picture on screen, then its neighbours, and lets go of
    /// pictures that are no longer near, to free the graphics card.
    fn ask_for_pictures(&mut self, ctx: &Context) {
        let Some(folder) = &self.folder else { return };
        let near: Vec<PathBuf> = std::iter::once(folder.current())
            .chain(folder.around(PICTURES_AHEAD))
            .filter(|path| Kind::of_chosen(path) == Kind::Picture)
            .map(Path::to_owned)
            .collect();
        self.pictures.retain(|path, _| near.contains(path));
        let wanted: Vec<PathBuf> = near
            .into_iter()
            .filter(|path| !self.pictures.contains_key(path) && !self.problems.contains_key(path))
            .collect();
        if wanted != self.asked {
            let largest = ctx.input(|input| input.max_texture_side);
            let _ = self.requests.send(Request { generation: self.generation, paths: wanted.clone(), largest });
            self.asked = wanted;
        }
    }

    fn current(&self) -> Option<&Path> {
        self.folder.as_ref().map(Folder::current)
    }

    fn current_kind(&self) -> Option<Kind> {
        self.current().map(Kind::of_chosen)
    }

    /// The picture on screen, once it is decoded.
    fn shown(&self) -> Option<&Shown> {
        self.pictures.get(self.current()?)
    }

    fn take_new_file(&mut self, ctx: &Context) {
        let dropped = ctx.input(|input| input.raw.dropped_files.first().map(|file| file.path().to_owned()));
        if let Some(path) = dropped {
            self.open(&path, ctx);
        }
        if let Some(picked) = &self.picked
            && let Ok(choice) = picked.try_recv()
        {
            self.picked = None;
            if let Some(path) = choice {
                self.open(&path, ctx);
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
            let _ = sender.send(dialog::pick_file(&FILES));
            ctx.request_repaint();
        });
        self.picked = Some(receiver);
    }

    /// Turns this frame's key presses into actions. `:` opens the line at
    /// once, so the keys after it are typed into it.
    fn read_keys(&mut self, ctx: &Context) -> Vec<Action> {
        let events = ctx.input(|input| input.events.clone());
        let mut actions = Vec::new();
        for event in events {
            if let Some(line) = &mut self.line {
                match line.take(&event) {
                    LineOutcome::Typing => {}
                    LineOutcome::Cancelled => self.line = None,
                    LineOutcome::Entered => {
                        let entered = self.line.take().expect("the line is open");
                        match keys::command(&entered.text) {
                            Ok(action) => actions.extend(action),
                            Err(problem) => self.message = Some(Message::Problem(problem)),
                        }
                    }
                }
                continue;
            }
            for key in keys_in(&event) {
                self.press(key, &mut actions);
            }
        }
        actions
    }

    fn press(&mut self, key: Key, actions: &mut Vec<Action>) {
        match self.keys.press(key) {
            Some(Action::OpenLine) => self.line = Some(TypedLine::new(())),
            Some(action) => actions.push(action),
            None => {}
        }
    }

    fn act(&mut self, action: Action, window: Vec2, per_point: f32, ctx: &Context) {
        match action {
            Action::Files(count) => self.step(count, ctx),
            Action::GoToFile(number) => self.go_to(number.max(1) - 1, ctx),
            Action::FirstFile => self.go_to(0, ctx),
            Action::LastFile => self.go_to(usize::MAX, ctx),
            Action::Pause if self.current_kind() == Some(Kind::Picture) => self.step(1, ctx),
            Action::Open => self.ask_for_file(ctx),
            Action::Reload => self.reload(ctx),
            Action::ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
            }
            Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Action::Clear => self.message = None,
            // Opened as the key is read; see `press`.
            Action::OpenLine => {}
            action => {
                if let Some(pixels) = self.shown().map(|shown| shown.size) {
                    self.act_on_picture(action, pixels, window, per_point);
                }
            }
        }
    }

    fn act_on_picture(&mut self, action: Action, pixels: Vec2, window: Vec2, per_point: f32) {
        let middle = window / 2.0;
        let view = &mut self.view;
        match action {
            Action::Move { right, down } => view.offset += vec2(right as f32, down as f32) * MOVE_STEP,
            Action::ZoomIn => view.zoom_by(ZOOM_STEP, pixels, window, per_point, middle),
            Action::ZoomOut => view.zoom_by(1.0 / ZOOM_STEP, pixels, window, per_point, middle),
            Action::Fit => view.change(pixels, window, per_point, middle, |view| view.zoom = Zoom::Fit),
            Action::FitWidth => view.change(pixels, window, per_point, middle, |view| view.zoom = Zoom::FitWidth),
            Action::ActualSize => view.change(pixels, window, per_point, middle, |view| view.zoom = Zoom::Scale(1.0)),
            Action::Rotate => {
                view.change(pixels, window, per_point, middle, |view| view.rotation = view.rotation.turned_clockwise());
            }
            _ => {}
        }
    }

    fn step(&mut self, count: i32, ctx: &Context) {
        let Some(folder) = &mut self.folder else { return };
        if folder.step(count) {
            self.arrive(ctx);
        } else {
            let end = if count > 0 { "last" } else { "first" };
            self.message = Some(Message::Note(format!("This is the {end} file")));
        }
    }

    fn go_to(&mut self, index: usize, ctx: &Context) {
        if let Some(folder) = &mut self.folder
            && folder.go_to(index)
        {
            self.arrive(ctx);
        }
    }

    /// Reads the folder again, for files added since, and the current file
    /// afresh, keeping how it is viewed.
    fn reload(&mut self, ctx: &Context) {
        let Some(path) = self.current().map(Path::to_owned) else { return };
        let view = self.view;
        self.generation += 1;
        self.asked.clear();
        self.pictures.remove(&path);
        self.problems.remove(&path);
        self.open(&path, ctx);
        if self.current() == Some(&path) {
            self.view = view;
        }
    }

    /// The mouse over the view: dragging moves the picture, the wheel zooms
    /// around the pointer.
    fn use_mouse(&mut self, ui: &Ui, area: Rect) {
        let response = ui.interact(area, egui::Id::unique("view"), Sense::click_and_drag());
        if response.double_clicked() {
            self.fullscreen = !self.fullscreen;
            ui.ctx().send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
        }
        let Some(pixels) = self.shown().map(|shown| shown.size) else { return };
        if response.dragged() {
            self.view.offset -= response.drag_delta();
        }
        if !response.contains_pointer() {
            return;
        }
        let (scroll, zoom, pointer, per_point) = ui.input(|input| {
            (input.smooth_scroll_delta.y, input.zoom_delta(), input.pointer.hover_pos(), input.pixels_per_point)
        });
        let factor = zoom * ZOOM_STEP.powf(scroll / WHEEL_PER_STEP);
        if factor != 1.0 {
            let at = pointer.map_or(area.size() / 2.0, |pointer| pointer - area.min);
            self.view.zoom_by(factor, pixels, area.size(), per_point, at);
        }
    }

    fn paint_view(&self, ui: &Ui, area: Rect, per_point: f32) {
        let painter = ui.painter().with_clip_rect(area);
        let Some(path) = self.current() else {
            let hint = "Press o to open a picture or video, or drop one here";
            painter.text(area.center(), Align2::CENTER_CENTER, hint, FontId::proportional(16.0), MUTED);
            return;
        };
        if let Some(problem) = self.problems.get(path) {
            let text = format!("{} did not open: {problem}", file_name(path));
            painter.text(area.center(), Align2::CENTER_CENTER, text, FontId::proportional(15.0), PROBLEM);
            return;
        }
        if Kind::of_chosen(path) == Kind::Video {
            let text = "Videos are not shown yet";
            painter.text(area.center(), Align2::CENTER_CENTER, text, FontId::proportional(15.0), MUTED);
            return;
        }
        let Some(shown) = self.shown() else {
            let text = format!("Opening {}", file_name(path));
            painter.text(area.center(), Align2::CENTER_CENTER, text, FontId::proportional(15.0), MUTED);
            return;
        };
        let rect = self.view.rect(shown.size, area.size(), per_point).translate(area.min.to_vec2());
        // On whole screen pixels, so a picture at its own size is not smudged.
        let rect = rect.translate((rect.min.to_vec2() * per_point).round() / per_point - rect.min.to_vec2());
        paint_turned(&painter, &shown.texture, rect, self.view.rotation);
    }

    fn paint_status(&self, ui: &Ui, bar: Rect, window: Vec2, per_point: f32) {
        let (left, colour) = if let Some(line) = &self.line {
            (format!(":{}", line.text), TEXT)
        } else {
            match &self.message {
                Some(Message::Problem(problem)) => (problem.clone(), PROBLEM),
                Some(Message::Note(note)) => (note.clone(), MUTED),
                None => (self.current().map(file_name).unwrap_or_default(), MUTED),
            }
        };
        let mut right = vec![self.keys.pending()];
        if let Some(folder) = &self.folder {
            right.push(format!("{} / {}", folder.index() + 1, folder.len()));
        }
        if let Some(shown) = self.shown() {
            right.push(format!("{} × {}", shown.size.x, shown.size.y));
            let zoom = match self.view.zoom {
                Zoom::Fit => "fit ",
                Zoom::FitWidth => "width ",
                Zoom::Scale(_) => "",
            };
            right.push(format!("{zoom}{:.0}%", self.view.percent(shown.size, window, per_point)));
            if self.view.rotation != Rotation::Upright {
                right.push(format!("{}°", self.view.rotation.degrees()));
            }
        }
        let right = right.join("   ");
        bars::paint_status(ui, bar, Status { left, colour, typing: self.line.is_some(), right });
    }

    /// What is on screen, for the key hints.
    fn footer_context(&self) -> footer::Context {
        match (self.line.is_some(), self.current_kind()) {
            (true, _) => footer::Context::Typing,
            (false, None) => footer::Context::Empty,
            (false, Some(Kind::Picture)) => footer::Context::Picture,
            (false, Some(Kind::Video)) => footer::Context::Video,
        }
    }
}

impl eframe::App for Viewer {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.take_replies(&ctx);
        self.take_new_file(&ctx);
        let areas = Areas::of(ctx.content_rect());
        let window = areas.view.size();
        let per_point = ctx.pixels_per_point();
        for action in self.read_keys(&ctx) {
            self.act(action, window, per_point, &ctx);
        }
        self.use_mouse(ui, areas.view);
        if let Some(pixels) = self.shown().map(|shown| shown.size) {
            self.view.clamp(pixels, window, per_point);
        }
        self.ask_for_pictures(&ctx);
        self.paint_view(ui, areas.view, per_point);
        self.paint_status(ui, areas.status, window, per_point);
        bars::paint_hints(ui, areas.footer, &footer::hints(self.footer_context()));
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BACKGROUND.to_normalized_gamma_f32()
    }
}

/// Draws `texture` over `rect`, turned by `rotation`.
fn paint_turned(painter: &egui::Painter, texture: &TextureHandle, rect: Rect, rotation: Rotation) {
    let mut mesh = Mesh::with_texture(texture.id());
    let places = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    for (pos, uv) in places.into_iter().zip(rotation.corners()) {
        mesh.vertices.push(Vertex { pos, uv, color: Color32::WHITE });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_dialog_offers_every_picture_and_video() {
        assert_eq!(ALL_KINDS.len(), PICTURES.len() + VIDEOS.len());
        assert!(ALL_KINDS.contains(&"jpg") && ALL_KINDS.contains(&"mkv"));
        assert!(!ALL_KINDS.contains(&""));
    }
}
