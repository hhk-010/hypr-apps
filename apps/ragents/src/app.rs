//! The popup: every Claude Code session the running copy knows, waiting ones
//! first, then by project, and the plan's limits on the status line. It reads
//! the state file twice a second, so it needs nothing from the running copy
//! but that file, and asks it only to forget a session.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Context, FontId, Rect, Sense, Ui, pos2, vec2};
use viewer::bars::{self, ACCENT, Areas, BACKGROUND, MUTED, PADDING, PROBLEM, SELECTED, Status, TEXT};
use viewer::keys::keys_in;

use crate::board::{Board, Shown, Usage, Window};
use crate::client::{self, Message};
use crate::config::Config;
use crate::footer;
use crate::keys::{Action, Keys};
use crate::server::now;
use crate::tmux;

const ROW_HEIGHT: f32 = 48.0;
const STATE_WIDTH: f32 = 78.0;
const READ_EVERY: Duration = Duration::from_millis(500);

enum Note {
    Calm(String),
    Problem(String),
}

pub struct Popup {
    config: Config,
    problem: Option<String>,
    state_file: PathBuf,
    socket: PathBuf,
    board: Board,
    read_at: Option<Instant>,
    selected: usize,
    /// The selected session, kept across reads when the order changes.
    selected_key: Option<String>,
    top: usize,
    keys: Keys,
    note: Option<Note>,
}

impl Popup {
    pub fn new(config: Config, problem: Option<String>, state_file: PathBuf, socket: PathBuf) -> Self {
        Self {
            config,
            problem,
            state_file,
            socket,
            board: Board::default(),
            read_at: None,
            selected: 0,
            selected_key: None,
            top: 0,
            keys: Keys::default(),
            note: None,
        }
    }

    fn read(&mut self) {
        if self.read_at.is_some_and(|at| at.elapsed() < READ_EVERY) {
            return;
        }
        self.read_at = Some(Instant::now());
        // A file not written yet reads as no sessions; one being replaced is read next time.
        match std::fs::read_to_string(&self.state_file) {
            Ok(text) => {
                if let Ok(board) = serde_json::from_str::<Board>(&text) {
                    self.board = board;
                }
            }
            Err(_) => self.board = Board::default(),
        }
        let rows = &self.board.rows;
        if let Some(index) = self.selected_key.as_ref().and_then(|key| rows.iter().position(|row| &row.key == key)) {
            self.selected = index;
        }
        self.selected = self.selected.min(rows.len().saturating_sub(1));
        self.selected_key = rows.get(self.selected).map(|row| row.key.clone());
    }

    fn select(&mut self, index: usize) {
        self.selected = index.min(self.board.rows.len().saturating_sub(1));
        self.selected_key = self.board.rows.get(self.selected).map(|row| row.key.clone());
    }

    fn act(&mut self, action: Action, ctx: &Context) {
        let last = self.board.rows.len().saturating_sub(1);
        match action {
            Action::Move(by) => self.select(self.selected.saturating_add_signed(by as isize)),
            Action::First => self.select(0),
            Action::Last => self.select(last),
            Action::GoTo(number) => self.select(number.saturating_sub(1)),
            Action::Go => self.go(),
            Action::Forget => self.forget(),
            Action::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn go(&mut self) {
        let Some(row) = self.board.rows.get(self.selected).cloned() else { return };
        let Some(pane) = &row.pane else {
            self.note = Some(Note::Problem(format!("{} does not run in tmux ({})", row.name, row.folder)));
            return;
        };
        if !tmux::select(pane) {
            self.note = Some(Note::Problem(format!("tmux has no pane {} any more: x forgets {}", pane.pane, row.name)));
            return;
        }
        let session = tmux::describe(pane, "#{session_name}").unwrap_or_default();
        let folder = tmux::describe(pane, "#{pane_current_path}").unwrap_or_else(|| row.folder.clone());
        let opened = if self.config.popup.open.trim().is_empty() {
            tmux::switch_to(pane).then_some(()).ok_or_else(|| "no tmux client is attached".to_owned())
        } else {
            run_open(&open_command(&self.config.popup.open, &session, &folder))
        };
        if let Err(problem) = opened {
            self.note = Some(Note::Problem(format!("Could not open tmux session {session}: {problem}")));
            return;
        }
        if !self.config.popup.terminal_class.is_empty() {
            focus_window(&self.config.popup.terminal_class);
        }
        self.note = Some(Note::Calm(format!("Went to {} in tmux session {session}", row.name)));
    }

    fn forget(&mut self) {
        let Some(row) = self.board.rows.get(self.selected).cloned() else { return };
        match client::deliver(&self.socket, &Message::Forget { key: row.key.clone() }) {
            Ok(()) => {
                self.board.rows.remove(self.selected);
                self.select(self.selected);
                self.note = Some(Note::Calm(format!("Forgot {}", row.name)));
            }
            Err(error) => self.note = Some(Note::Problem(format!("rAgents is not running: {error}"))),
        }
    }

    fn paint_rows(&mut self, ui: &Ui, view: Rect) {
        let painter = ui.painter().with_clip_rect(view);
        let rows = &self.board.rows;
        if rows.is_empty() {
            let text = "No Claude Code sessions yet: one shows here once its first hook has run.";
            painter.text(view.center(), Align2::CENTER_CENTER, text, FontId::proportional(15.0), MUTED);
            return;
        }
        let room = ((view.height() / ROW_HEIGHT).floor() as usize).max(1);
        if self.selected < self.top {
            self.top = self.selected;
        } else if self.selected >= self.top + room {
            self.top = self.selected + 1 - room;
        }
        let now = now();
        for (index, row) in rows.iter().enumerate().skip(self.top).take(room + 1) {
            let top = view.top() + (index - self.top) as f32 * ROW_HEIGHT;
            let place = Rect::from_min_size(pos2(view.left(), top), vec2(view.width(), ROW_HEIGHT));
            if index == self.selected {
                painter.rect_filled(place, 0.0, SELECTED);
            }
            let first = pos2(place.left() + PADDING, place.top() + 15.0);
            let second = pos2(place.left() + PADDING + STATE_WIDTH, place.top() + 34.0);
            painter.text(first, Align2::LEFT_CENTER, row.state.name(), FontId::proportional(14.0), colour(row.state));
            let name = painter.text(
                first + vec2(STATE_WIDTH, 0.0),
                Align2::LEFT_CENTER,
                &row.name,
                FontId::proportional(15.0),
                TEXT,
            );
            if row.project != row.name {
                let project = pos2(name.right() + 10.0, first.y);
                painter.text(project, Align2::LEFT_CENTER, &row.project, FontId::proportional(13.0), MUTED);
            }
            let age = ago(now.saturating_sub(row.at));
            let right = pos2(place.right() - PADDING, first.y);
            painter.text(right, Align2::RIGHT_CENTER, age, FontId::proportional(13.0), MUTED);
            let about = row.prompt.as_deref().unwrap_or(&row.folder);
            painter.text(second, Align2::LEFT_CENTER, about, FontId::proportional(12.5), MUTED);
        }
    }

    fn use_mouse(&mut self, ui: &mut Ui, view: Rect) {
        let response = ui.interact(view, ui.scope_id().with("rows"), Sense::click());
        let Some(pointer) = response.interact_pointer_pos() else { return };
        let index = self.top + ((pointer.y - view.top()) / ROW_HEIGHT) as usize;
        if index < self.board.rows.len() {
            self.select(index);
            if response.double_clicked() {
                self.go();
            }
        }
    }

    fn paint_status(&self, ui: &Ui, bar: Rect) {
        let selected = self.board.rows.get(self.selected);
        let (left, colour) = match (&self.note, self.problem.as_ref().or(self.board.problem.as_ref())) {
            (Some(Note::Problem(problem)), _) | (None, Some(problem)) => (problem.clone(), PROBLEM),
            (Some(Note::Calm(note)), _) => (note.clone(), MUTED),
            (None, None) => (selected.map(|row| row.folder.clone()).unwrap_or_default(), MUTED),
        };
        let mut right = vec![self.keys.pending(), usage_words(&self.board.usage, now() / 1000)];
        if !self.board.rows.is_empty() {
            right.push(format!("{} / {}", self.selected + 1, self.board.rows.len()));
        }
        let right = right.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("   ");
        bars::paint_status(ui, bar, Status { left, colour, typing: false, right });
    }
}

impl eframe::App for Popup {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.read();
        let events = ctx.input(|input| input.events.clone());
        for key in events.iter().flat_map(keys_in) {
            if let Some(action) = self.keys.press(key) {
                self.note = None;
                self.act(action, &ctx);
            }
        }
        let areas = Areas::of(ctx.content_rect());
        self.use_mouse(ui, areas.view);
        self.paint_rows(ui, areas.view);
        self.paint_status(ui, areas.status);
        bars::paint_hints(ui, areas.footer, &footer::hints(self.board.rows.is_empty()));
        ctx.request_repaint_after(READ_EVERY);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BACKGROUND.to_normalized_gamma_f32()
    }
}

fn colour(state: Shown) -> egui::Color32 {
    match state {
        Shown::Waiting => PROBLEM,
        Shown::Working => ACCENT,
        Shown::Done => TEXT,
        Shown::Idle => MUTED,
    }
}

/// How long ago, in the largest unit that fits: 12s, 5m, 3h, 2d.
pub fn ago(milliseconds: u64) -> String {
    let seconds = milliseconds / 1000;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3_600 => format!("{}m", seconds / 60),
        3_600..86_400 => format!("{}h", seconds / 3_600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// The plan's limits for the status line, such as "5-hour 24%, resets 3:40 PM".
fn usage_words(usage: &Usage, now: u64) -> String {
    let window = |name: &str, window: Option<Window>| {
        window.map(|window| {
            format!("{name} {:.0}%, resets {}", window.used_percentage, reset_time(window.resets_at, now))
        })
    };
    [window("5-hour", usage.five_hour), window("weekly", usage.seven_day)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("   ")
}

/// A reset within a day as a time, a later one with its weekday too.
fn reset_time(at: u64, now: u64) -> String {
    let Some(local) = chrono::DateTime::from_timestamp(at as i64, 0).map(|time| time.with_timezone(&chrono::Local))
    else {
        return "?".to_owned();
    };
    let format = if at.saturating_sub(now) < 86_400 { "%-I:%M %p" } else { "%a %-I:%M %p" };
    local.format(format).to_string()
}

/// `open` with `{session}` and `{folder}` put in, each quoted for the shell.
pub fn open_command(open: &str, session: &str, folder: &str) -> String {
    open.replace("{session}", &quoted(session)).replace("{folder}", &quoted(folder))
}

/// Runs the open command and waits for it: it only switches a tmux client
/// or starts a terminal, so it is quick, and its error is worth showing.
fn run_open(command: &str) -> Result<(), String> {
    let output = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    Err(said.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("it failed").trim().to_owned())
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Focuses the first window with this class, through Hyprland.
fn focus_window(class: &str) {
    let Ok(output) = Command::new("hyprctl").args(["clients", "-j"]).stdin(Stdio::null()).output() else { return };
    let Some(address) = window_address(&output.stdout, class) else { return };
    let _ = Command::new("hyprctl")
        .args(["dispatch", &format!("hl.dsp.focus({{ window = \"address:{address}\" }})")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// The address of the first window of `class` in `hyprctl clients -j`'s answer.
fn window_address(clients: &[u8], class: &str) -> Option<String> {
    let clients: Vec<serde_json::Value> = serde_json::from_slice(clients).ok()?;
    let window = clients.iter().find(|client| client.get("class").and_then(|value| value.as_str()) == Some(class))?;
    let address = window.get("address")?.as_str()?;
    // It goes into a Lua string: only an address's own characters pass.
    address.chars().all(|character| character.is_ascii_alphanumeric()).then(|| address.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_are_said_in_the_largest_unit_that_fits() {
        let said: Vec<String> = [0, 59_999, 60_000, 3_599_000, 3_600_000, 90_000_000].map(ago).into();
        assert_eq!(said, ["0s", "59s", "1m", "59m", "1h", "1d"]);
    }

    #[test]
    fn the_open_command_gets_the_session_and_folder_quoted() {
        let command = open_command("tmux-project open {session} {folder}", "personal-apps", "/home/me/it's here");
        assert_eq!(command, r"tmux-project open 'personal-apps' '/home/me/it'\''s here'");
    }

    #[test]
    fn a_failing_open_command_says_why() {
        assert_eq!(run_open("true"), Ok(()));
        assert_eq!(run_open("echo first >&2; echo 'no such session' >&2; exit 1"), Err("no such session".to_owned()));
    }

    #[test]
    fn the_terminal_is_found_by_its_class() {
        let clients = br#"[{"class":"firefox","address":"0x1"},{"class":"tui.code","address":"0x55d0a1"},
            {"class":"tui.code","address":"0x9"}]"#;
        assert_eq!(window_address(clients, "tui.code").as_deref(), Some("0x55d0a1"));
        assert_eq!(window_address(clients, "rAgents"), None);
        assert_eq!(window_address(br#"[{"class":"x","address":"0x1\"})"}]"#, "x"), None);
    }

    #[test]
    fn the_limits_are_said_with_what_is_known() {
        let usage =
            Usage { five_hour: Some(Window { used_percentage: 23.6, resets_at: 2_000 }), seven_day: None, at: 0 };
        let words = usage_words(&usage, 1_000);
        assert!(words.starts_with("5-hour 24%, resets "), "{words}");
        assert!(!words.contains("weekly"));
        assert_eq!(usage_words(&Usage::default(), 0), "");
    }
}
