//! The window: it owns the state, reacts to the background threads, and
//! turns keys into actions.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, CentralPanel, Frame, Key, Modifiers, Panel, ViewportCommand, vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::bars;
use super::history::HistoryView;
use super::icon_cache::IconCache;
use super::launcher::LauncherView;
use super::list;
use super::theme::{self, HINT_BAR_HEIGHT, SEARCH_BAR_HEIGHT, Theme};
use crate::clipboard::store::{ClipboardStore, Limits};
use crate::clipboard::{self, watcher};
use crate::config::{self, Config, FilesConfig, LoadedConfig};
use crate::events::{Mode, UiEvent, UiSender};
use crate::hotkey::HotkeyService;
use crate::item::{Command, ItemKind};
use crate::search::Catalog;
use crate::usage::Usage;
use crate::{icons, indexer, paths, shell, startup, win};

/// Opening the window twice within this time does not scan the folders twice.
const RESCAN_PAUSE: Duration = Duration::from_secs(10);
/// How long the hidden window sits idle before its memory is handed back to
/// Windows. Long enough that closing and reopening straight away costs nothing.
const RELEASE_MEMORY_AFTER: Duration = Duration::from_secs(5);

/// The background threads and what they share with the window.
struct Services {
    hotkeys: HotkeyService,
    indexer: Sender<FilesConfig>,
    store: Arc<Mutex<ClipboardStore>>,
    scan_requested_at: Instant,
}

impl Services {
    fn start(config: &Config, ui: &UiSender) -> Self {
        let limits = Limits::from(&config.clipboard);
        let store = Arc::new(Mutex::new(ClipboardStore::open(paths::clipboard_dir(), limits)));
        watcher::spawn(Arc::clone(&store), ui.clone());
        Self {
            hotkeys: HotkeyService::start(config.hotkeys.clone(), ui.clone()),
            indexer: indexer::spawn(config.files.clone(), ui.clone()),
            store,
            scan_requested_at: Instant::now(),
        }
    }

    /// Lists the apps and the search folders again, in the background.
    fn rescan(&mut self, files: &FilesConfig) {
        self.scan_requested_at = Instant::now();
        let _ = self.indexer.send(files.clone());
    }

    /// A file saved a moment ago should be findable, so each opening of the
    /// window scans again unless a scan was only just asked for.
    fn rescan_if_stale(&mut self, files: &FilesConfig) {
        if self.scan_requested_at.elapsed() >= RESCAN_PAUSE {
            self.rescan(files);
        }
    }
}

struct WindowState {
    handle: isize,
    shown: bool,
    /// Whether the window has had the keyboard since it was last shown. It
    /// only hides on losing focus it once had, never while waiting for it.
    focus_seen: bool,
    /// The window that had the focus before, which is where a paste goes.
    previous: isize,
    quitting: bool,
    /// When the hidden window last did anything; `None` once its memory has
    /// been handed back, and while it is shown.
    idle_since: Option<Instant>,
}

/// Enter does the first thing with the selected row, Ctrl+Enter the second.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Primary,
    Secondary,
}

pub struct WLauncherApp {
    config: Config,
    /// When the config file was last read, to notice an edit.
    config_stamp: Option<SystemTime>,
    config_warning: Option<String>,
    hotkey_problems: Vec<String>,
    /// What went wrong with the last action, shown until the next one.
    notice: Option<String>,
    theme: Theme,
    events: Receiver<UiEvent>,
    services: Services,
    catalog: Catalog,
    usage: Usage,
    launcher: LauncherView,
    history: HistoryView,
    icons: IconCache,
    mode: Mode,
    window: WindowState,
}

impl WLauncherApp {
    /// Starts the background threads and, if `first_mode` is given, opens the
    /// window in that mode straight away.
    pub fn new(cc: &eframe::CreationContext<'_>, loaded: LoadedConfig, first_mode: Option<Mode>) -> Self {
        let ctx = cc.egui_ctx.clone();
        let (ui, events) = UiSender::new(move || ctx.request_repaint());
        let services = Services::start(&loaded.config, &ui);
        if let Some(mode) = first_mode {
            ui.send(UiEvent::Toggle { mode, previous_window: win::foreground_window() });
        }
        let app = Self {
            config_stamp: config::modified_at(&paths::config_file()),
            config_warning: loaded.warning,
            hotkey_problems: Vec::new(),
            notice: None,
            theme: Theme::from(&loaded.config.theme),
            events,
            history: HistoryView::new(Arc::clone(&services.store)),
            services,
            catalog: Catalog::default(),
            usage: Usage::load(paths::usage_file()),
            launcher: LauncherView::default(),
            icons: IconCache::new(icons::spawn_loader(ui)),
            mode: Mode::Launcher,
            window: WindowState {
                handle: window_handle(cc),
                shown: false,
                focus_seen: false,
                previous: 0,
                quitting: false,
                idle_since: None,
            },
            config: loaded.config,
        };
        app.style_window(&cc.egui_ctx);
        app
    }

    /// One-time look of the window, plus the sign-in entry.
    fn style_window(&self, ctx: &egui::Context) {
        theme::install_fonts(ctx);
        self.theme.apply(ctx);
        win::keep_as_tool_window(win::hwnd(self.window.handle));
        win::round_corners(win::hwnd(self.window.handle), self.config.theme.border);
        sync_start_at_login(&self.config);
    }

    fn handle(&mut self, ctx: &egui::Context, event: UiEvent) {
        match event {
            UiEvent::Toggle { mode, previous_window } => self.toggle(ctx, mode, previous_window),
            UiEvent::Quit => self.quit(ctx),
            UiEvent::HotkeyProblems(problems) => self.hotkey_problems = problems,
            UiEvent::Apps(apps) => {
                self.catalog.apps = apps;
                self.launcher.catalog_changed();
            }
            UiEvent::Files(files) => {
                self.catalog.files = files;
                self.launcher.catalog_changed();
            }
            UiEvent::ClipboardChanged => self.history.reload(),
            UiEvent::Icon { key, pixels } => self.icons.store(ctx, key, pixels),
        }
    }

    /// The hotkey toggles: it hides the window when it already shows `mode`.
    fn toggle(&mut self, ctx: &egui::Context, mode: Mode, previous_window: isize) {
        match (self.window.shown, self.mode == mode) {
            (true, true) => self.hide(ctx),
            (true, false) => self.switch_mode(mode),
            (false, _) => self.show(ctx, mode, previous_window),
        }
    }

    fn show(&mut self, ctx: &egui::Context, mode: Mode, previous_window: isize) {
        self.reload_config_if_edited(ctx);
        self.services.rescan_if_stale(&self.config.files);
        self.window.shown = true;
        self.window.idle_since = None;
        self.window.focus_seen = false;
        self.window.previous = previous_window;
        self.launcher.reset();
        self.history.reset();
        self.switch_mode(mode);
        win::place_on_cursor_monitor(win::hwnd(self.window.handle));
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn hide(&mut self, ctx: &egui::Context) {
        self.window.shown = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        self.window.idle_since = Some(Instant::now());
    }

    /// A launcher is hidden nearly all the time, so once it has sat idle it
    /// lets Windows have its memory back until the next hotkey press. Until
    /// then it asks to be woken when the wait is over; a wake-up can come a
    /// moment early, in which case it waits out the rest.
    fn release_memory_once_idle(&mut self, ctx: &egui::Context) {
        let Some(idle_since) = self.window.idle_since.filter(|_| !self.window.shown) else {
            return;
        };
        match RELEASE_MEMORY_AFTER.checked_sub(idle_since.elapsed()) {
            Some(remaining) if !remaining.is_zero() => ctx.request_repaint_after(remaining),
            _ => {
                self.window.idle_since = None;
                win::release_unused_memory();
            }
        }
    }

    /// The windowing library shows the window by itself once the first frame
    /// is painted, even when wLauncher starts in the background. The window
    /// starts off screen so that is never seen, and is hidden again here.
    fn hide_if_shown_uninvited(&mut self, ctx: &egui::Context) {
        if !self.window.shown && win::is_visible(win::hwnd(self.window.handle)) {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            ctx.request_repaint();
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.window.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
        ctx.request_repaint();
    }

    fn switch_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.notice = None;
    }

    /// Alt+F4 and the like close the window; wLauncher hides instead and keeps
    /// running, since only its own Quit command should stop it.
    fn stay_alive_on_close(&mut self, ctx: &egui::Context) {
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if close_requested && !self.window.quitting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide(ctx);
        }
    }

    fn hide_when_focus_is_lost(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.focused) {
            self.window.focus_seen = true;
        } else if self.window.focus_seen && self.window.shown && self.config.window.close_on_focus_loss {
            self.hide(ctx);
        }
    }

    fn reload_config_if_edited(&mut self, ctx: &egui::Context) {
        let file = paths::config_file();
        let stamp = config::modified_at(&file);
        if stamp == self.config_stamp {
            return;
        }
        let loaded = config::load_or_create(&file);
        self.config_stamp = config::modified_at(&file);
        self.config_warning = loaded.warning;
        let previous = std::mem::replace(&mut self.config, loaded.config);
        self.apply_config_changes(ctx, &previous);
    }

    /// Pushes each changed section to the part of wLauncher that uses it.
    fn apply_config_changes(&mut self, ctx: &egui::Context, previous: &Config) {
        let config = &self.config;
        if config.files != previous.files {
            self.services.rescan(&config.files);
        }
        if config.hotkeys != previous.hotkeys {
            self.services.hotkeys.rebind(&config.hotkeys);
        }
        if config.clipboard != previous.clipboard {
            self.services.store.lock().unwrap().set_limits(Limits::from(&config.clipboard));
            self.history.reload();
        }
        if config.window != previous.window {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(config.window.width, config.window.height)));
        }
        if config.general != previous.general {
            sync_start_at_login(config);
        }
        self.apply_theme(ctx);
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        self.theme = Theme::from(&self.config.theme);
        self.theme.apply(ctx);
        win::round_corners(win::hwnd(self.window.handle), self.config.theme.border);
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        let rows = list::rows_to_move(ctx);
        if rows != 0 {
            self.move_selection(rows);
        }
        if pressed(ctx, Modifiers::NONE, Key::Tab) {
            self.switch_mode(self.mode.other());
        }
        if pressed(ctx, Modifiers::NONE, Key::Escape) {
            self.clear_query_or_hide(ctx);
        }
        if pressed(ctx, Modifiers::CTRL, Key::Enter) {
            self.activate(ctx, Action::Secondary);
        } else if pressed(ctx, Modifiers::NONE, Key::Enter) {
            self.activate(ctx, Action::Primary);
        }
        if self.mode == Mode::Clipboard && delete_pressed(ctx) {
            self.history.remove_selected();
        }
    }

    fn move_selection(&mut self, rows: isize) {
        match self.mode {
            Mode::Launcher => self.launcher.move_selection(rows),
            Mode::Clipboard => self.history.move_selection(rows),
        }
    }

    /// Escape empties the query first and closes the window second.
    fn clear_query_or_hide(&mut self, ctx: &egui::Context) {
        let query_is_empty = match self.mode {
            Mode::Launcher => self.launcher.query.is_empty(),
            Mode::Clipboard => self.history.query.is_empty(),
        };
        if query_is_empty {
            return self.hide(ctx);
        }
        self.launcher.reset();
        self.history.reset();
    }

    fn activate(&mut self, ctx: &egui::Context, action: Action) {
        match self.mode {
            Mode::Launcher => self.open_selected(ctx, action),
            Mode::Clipboard => self.paste_selected(ctx, action),
        }
    }

    /// Opens the selected item, or shows it in its folder on the second
    /// action. A failure stays on screen instead of closing the window.
    fn open_selected(&mut self, ctx: &egui::Context, action: Action) {
        let Some(item) = self.launcher.selected().cloned() else { return };
        if let ItemKind::Command(command) = item.kind {
            return self.run(ctx, command);
        }
        let show_in_folder = action == Action::Secondary && item.kind != ItemKind::App;
        let outcome = if show_in_folder { shell::reveal(&item.target) } else { shell::open(&item) };
        match outcome {
            Ok(()) => {
                self.usage.record(&item.usage_key());
                self.hide(ctx);
            }
            Err(problem) => self.notice = Some(problem.to_string()),
        }
    }

    fn run(&mut self, ctx: &egui::Context, command: Command) {
        match command {
            Command::ClipboardHistory => return self.switch_mode(Mode::Clipboard),
            Command::ClearClipboard => self.history.clear(),
            Command::Reindex => self.services.rescan(&self.config.files),
            Command::Quit => return self.quit(ctx),
            Command::OpenConfig => {
                if let Err(problem) = shell::open_path(&paths::config_file()) {
                    return self.notice = Some(problem.to_string());
                }
            }
        }
        self.hide(ctx);
    }

    /// Puts the selected entry back on the clipboard and, on Enter, pastes it
    /// into the window wLauncher was opened from.
    fn paste_selected(&mut self, ctx: &egui::Context, action: Action) {
        let Some(entry) = self.history.selected().cloned() else { return };
        let image_file = self.history.image_file(entry.id);
        if let Err(problem) = clipboard::copy_to_clipboard(&entry, image_file) {
            return self.notice = Some(problem.to_string());
        }
        self.hide(ctx);
        if action == Action::Primary && self.config.clipboard.paste_on_select {
            win::paste_into(self.window.previous);
        }
    }

    fn messages(&self) -> Vec<String> {
        let single = self.config_warning.iter().chain(&self.notice);
        single.chain(&self.hotkey_problems).cloned().collect()
    }

    fn show_bars(&mut self, ui: &mut egui::Ui) {
        let (theme, mode) = (self.theme.clone(), self.mode);
        let bar = |id: &'static str, height: f32| Panel::top(id).exact_size(height).frame(Frame::NONE);
        let edited =
            bar("search", SEARCH_BAR_HEIGHT).show(ui, |ui| bars::search_bar(ui, &theme, mode, self.query_mut())).inner;
        if edited {
            self.query_changed();
        }
        let messages = self.messages();
        if !messages.is_empty() {
            Panel::top("messages").frame(Frame::NONE).show(ui, |ui| bars::messages(ui, &theme, &messages));
        }
        Panel::bottom("hints")
            .exact_size(HINT_BAR_HEIGHT)
            .frame(Frame::NONE)
            .show(ui, |ui| bars::hint_bar(ui, &theme, mode));
    }

    fn query_mut(&mut self) -> &mut String {
        match self.mode {
            Mode::Launcher => &mut self.launcher.query,
            Mode::Clipboard => &mut self.history.query,
        }
    }

    fn query_changed(&mut self) {
        self.notice = None;
        match self.mode {
            Mode::Launcher => self.launcher.query_changed(),
            Mode::Clipboard => self.history.query_changed(),
        }
    }

    /// Draws the active view. True when one of its rows was clicked.
    fn show_view(&mut self, ui: &mut egui::Ui) -> bool {
        let theme = self.theme.clone();
        match self.mode {
            Mode::Launcher => {
                self.launcher.refresh(&self.catalog, &self.usage, self.config.window.max_results);
                self.launcher.show(ui, &theme, &mut self.icons)
            }
            Mode::Clipboard => self.history.show(ui, &theme, &mut self.icons),
        }
    }
}

impl eframe::App for WLauncherApp {
    /// Runs even while the window is hidden, which is how a hotkey press
    /// reaches it.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.stay_alive_on_close(ctx);
        let mut handled_any = false;
        while let Ok(event) = self.events.try_recv() {
            self.handle(ctx, event);
            handled_any = true;
        }
        if handled_any && !self.window.shown {
            self.window.idle_since = Some(Instant::now());
        }
        self.hide_if_shown_uninvited(ctx);
        self.release_memory_once_idle(ctx);
    }

    /// Runs for a hidden window too, since hiding is not minimising; there
    /// is nothing to draw or react to then.
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.window.shown {
            return;
        }
        let ctx = ui.ctx().clone();
        self.hide_when_focus_is_lost(&ctx);
        self.handle_keys(&ctx);
        self.show_bars(ui);
        let clicked = CentralPanel::default().frame(Frame::NONE).show(ui, |ui| self.show_view(ui)).inner;
        if clicked {
            self.activate(&ctx, Action::Primary);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.theme.background.to_normalized_gamma_f32()
    }
}

/// Ctrl+D deletes a history entry. Ctrl+Delete does too, but key remappers
/// often turn that one into "cut" before it gets here, so it cannot be the
/// only way.
fn delete_pressed(ctx: &egui::Context) -> bool {
    let by_letter = pressed(ctx, Modifiers::CTRL, Key::D);
    let by_delete_key = pressed(ctx, Modifiers::CTRL, Key::Delete);
    by_letter || by_delete_key
}

fn pressed(ctx: &egui::Context, modifiers: Modifiers, key: Key) -> bool {
    ctx.input_mut(|input| input.consume_key(modifiers, key))
}

/// A development copy with its own home must not register itself to start
/// at sign-in.
fn sync_start_at_login(config: &Config) {
    if paths::is_default_instance() {
        startup::sync(config.general.start_at_login);
    }
}

fn window_handle(cc: &eframe::CreationContext<'_>) -> isize {
    match cc.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => 0,
    }
}
