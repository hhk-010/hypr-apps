//! The window: it owns the state, reacts to the background threads, and
//! turns keys into actions.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use bitwarden::Field;
use chrono::Local;
use eframe::egui::{self, CentralPanel, Frame, Key, Modifiers, Panel, Stroke, Vec2, ViewportCommand, vec2};

use super::bars::{self, Hint, SearchBar, Tone};
use super::history::HistoryView;
use super::icon_cache::IconCache;
use super::launcher::{LauncherView, SearchScope};
use super::list;
use super::motion;
use super::theme::{self, FOOTER_HEIGHT, ROW_HEIGHT, SEARCH_BAR_HEIGHT, Theme};
use super::widgets;
use crate::accounts::{Accounts, Reply as AccountReply, Request as AccountRequest};
use crate::clipboard::several::{self, Picked};
use crate::clipboard::store::{ClipboardStore, Limits};
use crate::clipboard::{self, watcher};
use crate::command_files::CommandFiles;
use crate::config::{self, Colours, Config, FilesConfig, LoadedConfig};
use crate::events::{Mode, UiEvent, UiSender};
use crate::hotkey::HotkeyService;
use crate::item::{Command, Item, ItemKind};
use crate::keywords::Scope;
use crate::search::Catalog;
use crate::system_theme::{self, SystemTheme};
use crate::usage::Usage;
use crate::window::{self, Shape};
use crate::{battery, icons, indexer, keywords, paths, shell, startup, system, web};

/// Opening the window twice within this time does not scan the folders twice.
const RESCAN_PAUSE: Duration = Duration::from_secs(10);
/// How long the hidden window sits idle before its memory is handed back to
/// the system. Long enough that closing and reopening straight away costs nothing.
const RELEASE_MEMORY_AFTER: Duration = Duration::from_secs(5);

/// The background threads and what they share with the window.
struct Services {
    hotkeys: HotkeyService,
    accounts: Accounts,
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
            accounts: Accounts::spawn(config.bitwarden.clone(), ui.clone()),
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
    /// The size last asked for, so it is asked for once and not every frame.
    size: Option<Vec2>,
    /// When what is below the bars began to fade in, in egui's time; `None`
    /// while there is only the bars.
    below_since: Option<f64>,
}

/// Enter does the first thing with the selected row, Ctrl+Enter the second,
/// and Shift+Enter a third, which only logins and tasks have.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Primary,
    Secondary,
    Tertiary,
}

pub struct RLauncherApp {
    config: Config,
    /// When the config file was last read, to notice an edit.
    config_stamp: Option<SystemTime>,
    config_warning: Option<String>,
    hotkey_problems: Vec<String>,
    /// What went wrong with the last action, or the question a command asks
    /// before it runs, shown until the next action.
    notice: Option<String>,
    /// The command whose question is showing, which the next Enter runs.
    armed: Option<Command>,
    /// What was typed after a hand keyword while its command runs, so a
    /// second Enter does not send it twice.
    handing: Option<String>,
    /// The tasks being ticked off, by id, and the texts being added, while
    /// Todoist has not answered, so a second Enter does not send them twice.
    sending_tasks: HashSet<String>,
    /// Counts the openings of the window, so a password that reaches the
    /// clipboard late closes only the opening that asked for it.
    opening: u64,
    /// The opening that last asked the vault for something to copy or type.
    copy_asked_in: Option<u64>,
    /// What a command said once it had worked, shown like `notice` but
    /// not as a warning.
    told: Option<String>,
    theme: Theme,
    /// What the system last said about colours; `None` when it says nothing
    /// or the config does not follow it.
    system_theme: Option<SystemTheme>,
    /// For the threads the window starts itself.
    ui: UiSender,
    events: Receiver<UiEvent>,
    services: Services,
    catalog: Catalog,
    command_files: CommandFiles,
    usage: Usage,
    launcher: LauncherView,
    history: HistoryView,
    icons: IconCache,
    mode: Mode,
    window: WindowState,
}

impl RLauncherApp {
    /// Starts the background threads and, if `first_mode` is given, opens the
    /// window in that mode straight away.
    pub fn new(cc: &eframe::CreationContext<'_>, loaded: LoadedConfig, first_mode: Option<Mode>) -> Self {
        let ctx = cc.egui_ctx.clone();
        let (ui, events) = UiSender::new(move || ctx.request_repaint());
        let services = Services::start(&loaded.config, &ui);
        let system_theme = loaded.config.theme.follow_system.then(system_theme::read).flatten();
        let colours = system_theme::colours(&loaded.config.theme, system_theme.as_ref());
        if let Some(mode) = first_mode {
            ui.send(UiEvent::Toggle { mode, previous_window: window::foreground_window() });
        }
        let app = Self {
            config_stamp: config::modified_at(&paths::config_file()),
            config_warning: loaded.warning,
            hotkey_problems: Vec::new(),
            notice: None,
            armed: None,
            handing: None,
            sending_tasks: HashSet::new(),
            opening: 0,
            copy_asked_in: None,
            told: None,
            theme: Theme::from(&colours),
            system_theme,
            ui: ui.clone(),
            events,
            history: HistoryView::new(Arc::clone(&services.store)),
            services,
            catalog: Catalog { keywords: keywords::items(&loaded.config.keywords), ..Catalog::default() },
            command_files: CommandFiles::default(),
            usage: Usage::load(paths::usage_file()),
            launcher: LauncherView::default(),
            icons: IconCache::new(icons::spawn_loader(ui)),
            mode: Mode::Launcher,
            window: WindowState {
                shown: false,
                focus_seen: false,
                previous: 0,
                quitting: false,
                idle_since: None,
                size: None,
                below_since: None,
            },
            config: loaded.config,
        };
        app.style_window(&cc.egui_ctx);
        app
    }

    /// One-time look of the window, plus the sign-in entry.
    fn style_window(&self, ctx: &egui::Context) {
        theme::follow_fonts(ctx);
        self.theme.apply(ctx);
        theme::set_animations(ctx, self.config.window.animations);
        window::style();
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
            UiEvent::SystemTheme(system_theme) => {
                if system_theme != self.system_theme {
                    self.system_theme = system_theme;
                    self.apply_theme(ctx);
                }
            }
            UiEvent::Listed { listing, lines } => {
                if let Some(problem) = self.launcher.listed(listing, lines) {
                    self.notice = Some(problem);
                }
            }
            UiEvent::HandedOver { text, outcome } => self.handed_over(&text, outcome),
            UiEvent::Accounts(reply) => self.accounts_replied(ctx, reply),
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
        self.read_system_theme();
        theme::follow_fonts(ctx);
        self.reload_external_commands();
        self.services.rescan_if_stale(&self.config.files);
        self.window.shown = true;
        self.opening += 1;
        self.window.idle_since = None;
        self.window.focus_seen = false;
        // A window that opens with a list shows it at once.
        self.window.below_since = Some(f64::NEG_INFINITY);
        self.window.previous = previous_window;
        self.launcher.reset();
        self.history.reset();
        self.switch_mode(mode);
        widgets::forget_the_mouse(ctx);
        self.refresh_results();
        self.fit_window(ctx, self.wanted_height(SEARCH_BAR_HEIGHT));
        self.place_window(ctx);
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    /// Another program may have rewritten its list since the window last
    /// opened, as the leader keys do when they are reloaded. Only a
    /// changed file is read again.
    fn reload_external_commands(&mut self) {
        if let Some(commands) = self.command_files.changed(&self.config.commands.files) {
            self.catalog.external = commands;
            self.launcher.catalog_changed();
        }
    }

    fn place_window(&self, ctx: &egui::Context) {
        window::place(self.shape(ctx));
    }

    /// The window's size as last asked for, and what placing it needs.
    fn shape(&self, ctx: &egui::Context) -> Shape {
        let size = self.window.size.unwrap_or(vec2(self.config.window.width, self.config.window.height));
        Shape {
            width: size.x,
            height: size.y,
            bar: SEARCH_BAR_HEIGHT,
            full: self.config.window.height,
            pixels_per_point: ctx.pixels_per_point(),
        }
    }

    fn hide(&mut self, ctx: &egui::Context) {
        // A master password half typed is not kept for the next opening.
        if self.launcher.is_locked() {
            self.launcher.query.clear();
        }
        self.window.shown = false;
        self.history.release_pictures();
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        window::hidden();
        self.window.idle_since = Some(Instant::now());
    }

    /// A launcher is hidden nearly all the time, so once it has sat idle it
    /// lets the system have its memory back until the next hotkey press. Until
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
                window::release_unused_memory();
            }
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.services.hotkeys.release();
        self.window.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
        ctx.request_repaint();
    }

    fn switch_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.clear_notice();
    }

    /// Anything done after a command has asked its question takes it back.
    fn clear_notice(&mut self) {
        self.notice = None;
        self.told = None;
        self.armed = None;
    }

    /// Alt+F4 and the like close the window; rLauncher hides instead and keeps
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

    /// Pushes each changed section to the part of rLauncher that uses it.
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
        if config.general != previous.general {
            sync_start_at_login(config);
        }
        if config.bitwarden != previous.bitwarden {
            self.services.accounts.send(AccountRequest::Configure(config.bitwarden.clone()));
        }
        if config.keywords != previous.keywords {
            self.catalog.keywords = keywords::items(&config.keywords);
            self.launcher.catalog_changed();
        }
        self.apply_theme(ctx);
        theme::set_animations(ctx, self.config.window.animations);
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let colours = self.colours();
        self.theme = Theme::from(&colours);
        self.theme.apply(ctx);
    }

    fn colours(&self) -> Colours {
        system_theme::colours(&self.config.theme, self.system_theme.as_ref())
    }

    /// The system's theme may have changed while the window was hidden. It is
    /// read on a thread of its own, since asking a desktop's settings takes a
    /// moment the opening window should not wait for; a change repaints it.
    fn read_system_theme(&self) {
        if self.config.theme.follow_system {
            let ui = self.ui.clone();
            thread::spawn(move || ui.send(UiEvent::SystemTheme(system_theme::read())));
        }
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
        let in_keyword = self.mode == Mode::Launcher && self.launcher.keyword().is_some();
        if in_keyword && self.launcher.query.is_empty() && pressed(ctx, Modifiers::NONE, Key::Backspace) {
            self.launcher.leave_keyword();
            self.clear_notice();
        }
        let locked = self.mode == Mode::Launcher && self.launcher.is_locked();
        if locked && pressed(ctx, Modifiers::NONE, Key::Enter) {
            self.unlock();
        } else if locked {
            // The query is the master password: it goes nowhere but bw serve.
        } else if self.mode == Mode::Launcher && pressed(ctx, Modifiers::ALT, Key::Enter) {
            // In pw what is typed is for the vault, never for a web search.
            if self.launcher.account_scope() == Some(Scope::Passwords) {
                self.type_login();
            } else {
                self.search_web(ctx);
            }
        } else if pressed(ctx, Modifiers::CTRL, Key::Enter) {
            self.activate(ctx, Action::Secondary);
        } else if pressed(ctx, Modifiers::SHIFT, Key::Enter) {
            self.activate(ctx, Action::Tertiary);
        } else if pressed(ctx, Modifiers::NONE, Key::Enter) {
            self.activate(ctx, Action::Primary);
        }
        if self.mode == Mode::Clipboard {
            // Two quick presses can come in one frame, and each picks a row.
            for _ in 0..ctx.input_mut(|input| input.count_and_consume_key(Modifiers::CTRL, Key::Space)) {
                self.clear_notice();
                self.history.pick_selected();
                self.history.move_down();
            }
        }
        if self.mode == Mode::Clipboard && delete_pressed(ctx) {
            self.history.remove_selected();
        }
    }

    fn move_selection(&mut self, rows: isize) {
        self.clear_notice();
        match self.mode {
            Mode::Launcher => self.launcher.move_selection(rows),
            Mode::Clipboard => self.history.move_selection(rows),
        }
    }

    /// Escape lets go of the picked entries first, then empties the query and
    /// leaves a keyword, and closes the window last.
    fn clear_query_or_hide(&mut self, ctx: &egui::Context) {
        if self.mode == Mode::Clipboard && self.history.has_picks() {
            return self.history.drop_picks();
        }
        let query_is_empty = match self.mode {
            Mode::Launcher => self.launcher.is_blank(),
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

    fn open_selected(&mut self, ctx: &egui::Context, action: Action) {
        // Shift+Enter adds what was typed after todo, whatever is selected.
        if action == Action::Tertiary && self.launcher.account_scope() == Some(Scope::Tasks) {
            self.add_task(self.launcher.query.trim().to_owned());
            return;
        }
        let Some(item) = self.launcher.selected().cloned() else { return };
        match item.kind {
            ItemKind::Login => self.copy_from_vault(&item, action),
            ItemKind::Task if action == Action::Secondary => self.open_in_rtasks(ctx, &item),
            ItemKind::Task => self.close_task(&item),
            ItemKind::NewTask => self.add_task(item.target.clone()),
            ItemKind::Command(command) => self.run(ctx, command),
            ItemKind::Calculation => {
                self.close_if_done(ctx, clipboard::system::write_text(&item.target));
            }
            ItemKind::Hand => self.hand_over(&item),
            // There is nothing to do with it but read it.
            ItemKind::Status => {}
            ItemKind::Keyword => {
                if let Some(keyword) = self.config.keywords.iter().find(|keyword| keyword.key == item.target) {
                    self.launcher.start_keyword(keyword);
                    self.keyword_started();
                }
            }
            _ => self.open(ctx, &item, action),
        }
    }

    /// Asks the vault for a login's password, username or code, which goes
    /// straight onto the clipboard; the window closes once it is there.
    fn copy_from_vault(&mut self, item: &Item, action: Action) {
        let field = match action {
            Action::Primary => Field::Password,
            Action::Secondary => Field::Username,
            Action::Tertiary => Field::Totp,
        };
        self.clear_notice();
        self.told = Some("Asking the vault\u{2026}".to_owned());
        self.copy_asked_in = Some(self.opening);
        self.services.accounts.send(AccountRequest::Copy { id: item.target.clone(), field });
    }

    /// Has the selected login read, to be typed into the window rLauncher was
    /// opened from once this one has hidden.
    fn type_login(&mut self) {
        let Some(item) = self.launcher.selected().filter(|item| item.kind == ItemKind::Login) else { return };
        let id = item.target.clone();
        self.clear_notice();
        if !window::can_type() {
            self.notice = Some("Typing a login needs wtype, which isn't installed".to_owned());
            return;
        }
        self.told = Some("Asking the vault\u{2026}".to_owned());
        self.copy_asked_in = Some(self.opening);
        self.services.accounts.send(AccountRequest::ReadToType { id });
    }

    fn close_task(&mut self, item: &Item) {
        if !self.sending_tasks.insert(item.target.clone()) {
            return;
        }
        self.clear_notice();
        self.told = Some(format!("Ticking off \u{201c}{}\u{201d}\u{2026}", item.title));
        self.services.accounts.send(AccountRequest::Close { id: item.target.clone() });
    }

    fn add_task(&mut self, text: String) {
        if text.is_empty() || !self.sending_tasks.insert(text.clone()) {
            return;
        }
        self.clear_notice();
        self.told = Some("Adding it to Todoist\u{2026}".to_owned());
        self.services.accounts.send(AccountRequest::Add(text));
    }

    /// rTasks opens on the task's list with the task selected.
    fn open_in_rtasks(&mut self, ctx: &egui::Context, item: &Item) {
        let command_line = format!("rTasks --task {}", shell::quoted(&item.target));
        let opened = Item::external(&item.title, "", Vec::new(), &command_line);
        self.open(ctx, &opened, Action::Primary);
    }

    /// Sends the query, which is the master password while the vault is
    /// locked, to `bw serve`, and forgets it here.
    fn unlock(&mut self) {
        let password = std::mem::take(&mut self.launcher.query);
        self.launcher.query_changed();
        if password.is_empty() {
            return;
        }
        self.clear_notice();
        self.told = Some("Unlocking\u{2026}".to_owned());
        self.services.accounts.send(AccountRequest::Unlock(password));
    }

    /// What the Bitwarden and Todoist thread answered. A copy closes the
    /// window; ticking off or adding keeps it open for the next one.
    fn accounts_replied(&mut self, ctx: &egui::Context, reply: AccountReply) {
        let today = Local::now().date_naive();
        self.told = None;
        if let AccountReply::Closed { id: sent, .. } | AccountReply::Added { text: sent, .. } = &reply {
            self.sending_tasks.remove(sent);
        }
        let problem = match reply {
            AccountReply::Logins(logins) => self.launcher.logins_arrived(logins),
            AccountReply::Tasks(tasks) => self.launcher.tasks_arrived(tasks, today),
            AccountReply::Unlocked(Ok(())) => {
                self.keyword_started();
                None
            }
            AccountReply::Unlocked(Err(trouble)) => Some(trouble.to_string()),
            // The opening that asked closes; any other is told, since a
            // copy that came late must not close the window under new typing.
            AccountReply::Copied(Ok(field)) => {
                if self.window.shown && self.copy_asked_in == Some(self.opening) {
                    self.hide(ctx);
                } else {
                    let what = match field {
                        Field::Password => "Password",
                        Field::Username => "Username",
                        Field::Totp => "Code",
                    };
                    let seconds = self.config.bitwarden.clear_after_seconds;
                    self.told = Some(format!("{what} copied; it leaves the clipboard in {seconds} seconds"));
                }
                None
            }
            // Only the opening that asked hides for it; a login read too late
            // is forgotten.
            AccountReply::ReadyToType(Ok(())) => {
                let asked = self.window.shown && self.copy_asked_in == Some(self.opening);
                if asked {
                    self.hide(ctx);
                }
                let window = if asked { self.window.previous } else { 0 };
                self.services.accounts.send(AccountRequest::TypeInto(window));
                None
            }
            AccountReply::Closed { id, outcome: Ok(()) } => {
                let title = self.launcher.task_title(&id);
                self.launcher.task_closed(&id);
                self.told = Some(format!("Ticked off \u{201c}{title}\u{201d}"));
                None
            }
            AccountReply::Added { text, outcome: Ok(task) } => {
                // Something typed since is the next task, not this one.
                if self.launcher.account_scope() == Some(Scope::Tasks) && self.launcher.query.trim() == text {
                    self.launcher.query.clear();
                    self.launcher.query_changed();
                }
                self.told = Some(format!("Added \u{201c}{}\u{201d}", task.content));
                self.launcher.task_added(*task, today);
                None
            }
            AccountReply::Copied(Err(trouble))
            | AccountReply::ReadyToType(Err(trouble))
            | AccountReply::Closed { outcome: Err(trouble), .. }
            | AccountReply::Added { outcome: Err(trouble), .. } => {
                if trouble.is_locked() {
                    self.launcher.lock();
                }
                Some(trouble.to_string())
            }
        };
        if problem.is_some() {
            self.notice = problem;
        }
    }

    /// Runs a hand keyword's command on a thread, since it may take a
    /// moment; the window stays open to show what came of it.
    fn hand_over(&mut self, item: &Item) {
        if self.handing.is_some() {
            return;
        }
        self.handing = Some(item.title.clone());
        self.notice = None;
        self.told = Some(format!("Sending to {}…", item.subtitle));
        let (ui, text, command_line) = (self.ui.clone(), item.title.clone(), item.target.clone());
        thread::spawn(move || ui.send(UiEvent::HandedOver { text, outcome: keywords::hand_over(&command_line) }));
    }

    /// Shows what the command said. Once it has worked, the text it was
    /// handed is cleared, unless something else has been typed since, so
    /// the next one can be typed straight away.
    fn handed_over(&mut self, text: &str, outcome: Result<String, String>) {
        self.handing = None;
        self.armed = None;
        match outcome {
            Ok(said) => {
                if self.launcher.query.trim() == text {
                    self.launcher.query.clear();
                    self.launcher.query_changed();
                }
                (self.notice, self.told) = (None, Some(said));
            }
            Err(problem) => (self.notice, self.told) = (Some(problem), None),
        }
    }

    /// Opens the item, or shows it in its folder on the second action.
    fn open(&mut self, ctx: &egui::Context, item: &Item, action: Action) {
        let show_in_folder = action == Action::Secondary && item.is_on_disk();
        let outcome = if show_in_folder { shell::reveal(&item.target) } else { shell::open(item) };
        if self.close_if_done(ctx, outcome) && item.is_counted() {
            self.usage.record(&item.usage_key());
        }
    }

    /// Alt+Enter takes what was typed to the browser, whichever row is
    /// selected.
    fn search_web(&mut self, ctx: &egui::Context) {
        if let Some(item) = web::item_for(&self.launcher.query, &self.config.web.search_url) {
            self.open(ctx, &item, Action::Primary);
        }
    }

    /// Hides the window after an action that worked. One that failed stays
    /// on screen with its reason. True when it worked.
    fn close_if_done(&mut self, ctx: &egui::Context, outcome: Result<()>) -> bool {
        match outcome {
            Ok(()) => self.hide(ctx),
            Err(problem) => self.notice = Some(problem.to_string()),
        }
        self.notice.is_none()
    }

    fn run(&mut self, ctx: &egui::Context, command: Command) {
        if !self.confirmed(command) {
            return;
        }
        match command {
            Command::ClipboardHistory => self.switch_mode(Mode::Clipboard),
            Command::Quit => self.quit(ctx),
            _ => {
                let outcome = self.carry_out(command);
                self.close_if_done(ctx, outcome);
            }
        }
    }

    /// True when `command` may run now. One that cannot be undone shows its
    /// question instead, and runs when Enter comes again straight after.
    fn confirmed(&mut self, command: Command) -> bool {
        let Some(question) = command.question() else { return true };
        if self.armed == Some(command) {
            self.armed = None;
            return true;
        }
        self.notice = Some(question.to_owned());
        self.armed = Some(command);
        false
    }

    /// The commands that close the window once they have worked.
    fn carry_out(&mut self, command: Command) -> Result<()> {
        match command {
            Command::OpenConfig => return shell::open_path(&paths::config_file()),
            Command::Lock => return system::lock(),
            Command::Suspend => system::suspend_in_background(),
            Command::Restart => return system::restart(),
            Command::ShutDown => return system::shut_down(),
            Command::SignOut => return system::sign_out(),
            Command::ClearClipboard => self.history.clear(),
            Command::Reindex => self.services.rescan(&self.config.files),
            Command::EmptyTrash => system::empty_trash_in_background(),
            Command::ClipboardHistory | Command::Quit => {}
        }
        Ok(())
    }

    /// Puts the selected entry back on the clipboard and, on Enter, pastes it
    /// into the window rLauncher was opened from. Picked entries go instead
    /// of it, when there are any.
    fn paste_selected(&mut self, ctx: &egui::Context, action: Action) {
        let pastes = action == Action::Primary && self.config.clipboard.paste_on_select;
        let picked = self.history.picked();
        if picked.len() > 1 {
            return self.paste_picked(ctx, &picked, pastes);
        }
        let Some(Picked { entry, image_file }) =
            picked.into_iter().next().or_else(|| self.history.selected_as_picked())
        else {
            return;
        };
        let copied = self.close_if_done(ctx, clipboard::copy_to_clipboard(&entry, &image_file));
        if copied && pastes {
            window::paste_into(self.window.previous, Vec::new());
        }
    }

    /// Every copy is made ready first, so a file that is gone is told here
    /// and not found halfway through the pasting.
    fn paste_picked(&mut self, ctx: &egui::Context, picked: &[Picked], pastes: bool) {
        let copies =
            if pastes { several::copies_to_paste(picked) } else { several::one_copy(picked).map(|one| vec![one]) };
        let mut more = Vec::new();
        let written = copies.and_then(|mut copies| {
            more = copies.split_off(1);
            clipboard::system::write(&copies[0])
        });
        if self.close_if_done(ctx, written) && pastes {
            window::paste_into(self.window.previous, more);
        }
    }

    fn messages(&self) -> Vec<(String, Tone)> {
        let single = self.config_warning.iter().chain(&self.notice);
        let warnings = single.chain(&self.hotkey_problems).map(|line| (line.clone(), Tone::Warning));
        self.told.iter().map(|line| (line.clone(), Tone::Calm)).chain(warnings).collect()
    }

    /// Draws the search bar and any messages under it. Returns how tall the
    /// two are together.
    fn show_top_bars(&mut self, ui: &mut egui::Ui) -> f32 {
        let theme = self.theme.clone();
        let keyword = self.launcher.keyword().filter(|_| self.mode == Mode::Launcher);
        let placeholder =
            keyword.map_or_else(|| bars::placeholder(self.mode).to_owned(), |keyword| keyword.placeholder());
        let chip = keyword.map(|keyword| keyword.title.clone());
        let secret = self.mode == Mode::Launcher && self.launcher.is_locked();
        let placeholder = if secret { "Bitwarden's master password".to_owned() } else { placeholder };
        let bar = SearchBar { chip: chip.as_deref(), placeholder: &placeholder, secret };
        let search = plain_bar(Panel::top("search")).exact_size(SEARCH_BAR_HEIGHT);
        if search.show(ui, |ui| bars::search_bar(ui, &theme, &bar, self.query_mut())).inner {
            self.query_changed();
        }
        let messages = self.messages();
        if messages.is_empty() {
            return SEARCH_BAR_HEIGHT;
        }
        let shown = plain_bar(Panel::top("messages")).show(ui, |ui| bars::messages(ui, &theme, &messages));
        SEARCH_BAR_HEIGHT + shown.response.rect.height()
    }

    /// Lets the first results appear softly under the bars. Later ones replace
    /// them at once: a fade on every key would only make them harder to read.
    fn fade_in(&mut self, ui: &mut egui::Ui) {
        let (now, seconds) = (ui.input(|input| input.time), ui.style().animation_time);
        let opacity = motion::progress(*self.window.below_since.get_or_insert(now), now, seconds);
        if opacity < 1.0 {
            ui.set_opacity(opacity);
            ui.ctx().request_repaint();
        }
    }

    /// Draws the footer, the view between it and the bars, and the lines that
    /// set the three apart.
    fn show_below_bars(&mut self, ui: &mut egui::Ui, bars_height: f32) {
        let (theme, mode, hints) = (self.theme.clone(), self.mode, self.hints());
        let window = ui.ctx().content_rect();
        let divider = Stroke::new(1.0, theme.divider);
        ui.painter().hline(window.x_range(), window.top() + bars_height, divider);
        ui.painter().hline(window.x_range(), window.bottom() - FOOTER_HEIGHT, divider);
        let footer = plain_bar(Panel::bottom("footer")).exact_size(FOOTER_HEIGHT);
        footer.show(ui, |ui| bars::footer(ui, &theme, mode, hints));
        let clicked = CentralPanel::default().frame(Frame::NONE).show(ui, |ui| self.show_view(ui)).inner;
        if clicked && self.mode == Mode::Clipboard && self.history.has_picks() {
            // A click meant for one more entry must not paste the others.
            self.history.pick_selected();
        } else if clicked {
            self.activate(ui.ctx(), Action::Primary);
        }
    }

    fn selected_item_hints(&self) -> &'static [Hint] {
        self.launcher.selected().map_or(&[], |item| bars::item_hints(item.kind))
    }

    /// What the keys do with the selected row, for the footer.
    fn hints(&self) -> &'static [Hint] {
        match self.mode {
            Mode::Launcher if self.launcher.is_locked() => bars::UNLOCK_HINTS,
            Mode::Launcher if self.launcher.has_query() => self.selected_item_hints(),
            Mode::Launcher => bars::without_web_search(self.selected_item_hints()),
            Mode::Clipboard if self.history.has_picks() || self.history.selected().is_some() => bars::ENTRY_HINTS,
            Mode::Clipboard => &[],
        }
    }

    /// Searches again if the query or the catalog changed. In a compact
    /// window an empty query lists nothing, which is what keeps it a bar.
    fn refresh_results(&mut self) {
        let scope = SearchScope {
            catalog: &self.catalog,
            usage: &self.usage,
            limit: self.config.window.max_results,
            web_search: &self.config.web.search_url,
            suggestions: !self.config.window.compact,
        };
        self.launcher.refresh(&scope);
    }

    /// The height the window should have now, given how tall its bars are.
    /// A compact launcher is as tall as its results, and only the bars while
    /// there are none.
    fn wanted_height(&self, bars_height: f32) -> f32 {
        let window = &self.config.window;
        if self.mode == Mode::Clipboard || !window.compact {
            return window.height;
        }
        if self.launcher.is_empty() {
            return bars_height;
        }
        (bars_height + self.launcher.content_height() + FOOTER_HEIGHT).min(window.height)
    }

    /// Asks for a new window size when the wanted one changes. The window
    /// keeps its top edge, so the list grows and shrinks downwards.
    fn fit_window(&mut self, ctx: &egui::Context, height: f32) {
        let size = vec2(self.config.window.width, height);
        if self.window.size != Some(size) {
            self.window.size = Some(size);
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            window::resized(self.shape(ctx), self.config.window.animations);
            ctx.request_repaint();
        }
    }

    fn query_mut(&mut self) -> &mut String {
        match self.mode {
            Mode::Launcher => &mut self.launcher.query,
            Mode::Clipboard => &mut self.history.query,
        }
    }

    fn query_changed(&mut self) {
        self.clear_notice();
        match self.mode {
            Mode::Launcher => {
                self.launcher.query_changed();
                if self.launcher.start_typed_keyword(&self.config.keywords) {
                    self.keyword_started();
                }
            }
            Mode::Clipboard => self.history.query_changed(),
        }
    }

    /// Fetches what the keyword just started lists besides the catalog. The
    /// battery is read at once, since that is a few small files.
    fn keyword_started(&mut self) {
        if self.launcher.wants_power_state() {
            self.launcher.set_power_state(battery::items(&battery::read()));
        }
        match self.launcher.begin_account() {
            Some(Scope::Passwords) => self.services.accounts.send(AccountRequest::Logins),
            Some(_) => self.services.accounts.send(AccountRequest::Tasks),
            None => {}
        }
        self.list_for_keyword();
    }

    /// A list keyword's command runs on a thread of its own, since a `find`
    /// over a large folder takes a moment the window should not wait for.
    fn list_for_keyword(&mut self) {
        if let Some((listing, list)) = self.launcher.begin_listing() {
            let ui = self.ui.clone();
            thread::spawn(move || ui.send(UiEvent::Listed { listing, lines: list.lines() }));
        }
    }

    /// Draws the active view. True when one of its rows was clicked.
    fn show_view(&mut self, ui: &mut egui::Ui) -> bool {
        let theme = self.theme.clone();
        match self.mode {
            Mode::Launcher => self.launcher.show(ui, &theme, &mut self.icons),
            Mode::Clipboard => self.history.show(ui, &theme, &mut self.icons),
        }
    }
}

impl eframe::App for RLauncherApp {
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
        widgets::notice_the_mouse(&ctx);
        let bars_height = self.show_top_bars(ui);
        self.refresh_results();
        let wanted_height = self.wanted_height(bars_height);
        self.fit_window(&ctx, wanted_height);
        // A resize arrives a frame after it is asked for; until the window
        // has room for a row and the footer, only the bars are drawn.
        let has_room = ctx.content_rect().height() >= bars_height + ROW_HEIGHT + FOOTER_HEIGHT;
        if wanted_height <= bars_height {
            self.window.below_since = None;
        } else if has_room {
            self.fade_in(ui);
            self.show_below_bars(ui, bars_height);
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

/// A bar without egui's own frame and dividing line; the window draws its
/// dividers itself, and only when there is something below the bars.
fn plain_bar(bar: Panel) -> Panel {
    bar.frame(Frame::NONE).show_separator_line(false)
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
