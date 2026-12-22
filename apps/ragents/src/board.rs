//! The state file: what the running copy knows, as Noctalia's bar and the
//! popup read it. `mode` is the bar's icon, `rows` the sessions in the order
//! the popup lists them, `usage` the plan's 5-hour and weekly limits. The
//! sessions as the running copy keeps them come last, so a restarted copy
//! carries on where the last one stopped.
//!
//! Every time-based rule is decided here, so the bar does no sums of its own:
//! a session quiet too long reads as idle, a finished one shows as done on the
//! bar for a few seconds, and a limit whose window has reset is dropped.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config;
use crate::sessions::{Pane, Sessions, State};

/// One rate-limit window as Claude Code's status line reports it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Window {
    /// From 0 to 100.
    pub used_percentage: f64,
    /// Unix seconds.
    pub resets_at: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub five_hour: Option<Window>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seven_day: Option<Window>,
    /// Unix milliseconds of the reading.
    pub at: u64,
}

impl Usage {
    /// The limits in a status line's input. They are there only for Pro, Max
    /// and Ultra plans, and only after the session's first reply.
    pub fn from_status_line(input: &Value, now: u64) -> Option<Self> {
        let limits = input.get("rate_limits")?;
        let window = |name: &str| serde_json::from_value::<Window>(limits.get(name)?.clone()).ok();
        let usage = Self { five_hour: window("five_hour"), seven_day: window("seven_day"), at: now };
        (usage.five_hour.is_some() || usage.seven_day.is_some()).then_some(usage)
    }

    /// Without the windows that have reset since the reading, as Claude Code
    /// drops them: what they say no longer holds.
    pub fn current(&self, now: u64) -> Self {
        let seconds = now / 1000;
        let keep = |window: Option<Window>| window.filter(|window| window.resets_at > seconds);
        Self { five_hour: keep(self.five_hour), seven_day: keep(self.seven_day), at: self.at }
    }
}

/// What a session is doing, as shown: `idle` is a session that has said
/// nothing for too long, which is most likely gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    Waiting,
    Working,
    Done,
    Idle,
}

impl Shown {
    pub fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Working => "working",
            Self::Done => "done",
            Self::Idle => "idle",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub key: String,
    /// The session's name, or its project's when it has none.
    pub name: String,
    pub project: String,
    pub folder: String,
    pub state: Shown,
    /// Unix milliseconds of its last news.
    pub at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane: Option<Pane>,
}

/// The bar's icon: the most urgent of the sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Waiting,
    Working,
    /// A session finished in the last few seconds.
    Done,
    Idle,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    pub mode: Option<Mode>,
    pub rows: Vec<Row>,
    pub usage: Usage,
    /// What was wrong with the config, if anything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    pub sessions: Sessions,
}

impl Board {
    pub fn of(sessions: &Sessions, usage: &Usage, problem: Option<String>, now: u64, rules: &config::Sessions) -> Self {
        let minute = 60_000;
        let mut rows: Vec<Row> = sessions
            .iter()
            .map(|(key, session)| {
                let quiet = now.saturating_sub(session.at);
                let state = match session.state {
                    State::Waiting if quiet < rules.waiting_stale_minutes * minute => Shown::Waiting,
                    State::Working if quiet < rules.working_stale_minutes * minute => Shown::Working,
                    State::Done => Shown::Done,
                    State::Waiting | State::Working => Shown::Idle,
                };
                Row {
                    key: key.clone(),
                    name: session.name.clone().unwrap_or_else(|| session.project.clone()),
                    project: session.project.clone(),
                    folder: session.folder.clone(),
                    state,
                    at: session.at,
                    prompt: session.prompt.clone(),
                    pane: session.pane.clone(),
                }
            })
            .collect();
        rows.sort_by(|a, b| (a.state, &a.project, &a.name).cmp(&(b.state, &b.project, &b.name)));
        let just_done =
            |row: &Row| row.state == Shown::Done && now.saturating_sub(row.at) < rules.done_for_seconds * 1000;
        let mode = if rows.iter().any(|row| row.state == Shown::Waiting) {
            Mode::Waiting
        } else if rows.iter().any(|row| row.state == Shown::Working) {
            Mode::Working
        } else if rows.iter().any(just_done) {
            Mode::Done
        } else {
            Mode::Idle
        };
        // The reading's time is left out: the status line sends the same limits
        // several times a second, and the file is rewritten only when what it
        // says changes. A copy that starts from it takes the next reading.
        let usage = Usage { at: 0, ..usage.current(now) };
        Self { mode: Some(mode), rows, usage, problem, sessions: sessions.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::{HookEvent, Place};

    const MINUTE: u64 = 60_000;

    fn session(sessions: &mut Sessions, id: &str, folder: &str, events: &[&str], at: u64) {
        for name in events {
            let event = HookEvent {
                session_id: id.to_owned(),
                hook_event_name: (*name).to_owned(),
                notification_type: Some("permission_prompt".to_owned()),
                cwd: Some(folder.to_owned()),
                ..HookEvent::default()
            };
            sessions.apply(&event, &Place::default(), Some(id.to_owned()), at);
        }
    }

    fn board(sessions: &Sessions, now: u64) -> Board {
        Board::of(sessions, &Usage::default(), None, now, &config::Sessions::default())
    }

    #[test]
    fn waiting_sessions_come_first_then_by_project() {
        let mut sessions = Sessions::default();
        session(&mut sessions, "b-1", "/p/beta", &["UserPromptSubmit"], 0);
        session(&mut sessions, "a-1", "/p/alpha", &["Stop"], 0);
        session(&mut sessions, "c-1", "/p/gamma", &["Notification"], 0);
        session(&mut sessions, "a-2", "/p/alpha", &["UserPromptSubmit"], 0);
        let board = board(&sessions, MINUTE);
        let order: Vec<(&str, Shown)> = board.rows.iter().map(|row| (row.name.as_str(), row.state)).collect();
        assert_eq!(
            order,
            [("c-1", Shown::Waiting), ("a-2", Shown::Working), ("b-1", Shown::Working), ("a-1", Shown::Done)]
        );
        assert_eq!(board.mode, Some(Mode::Waiting));
    }

    #[test]
    fn a_session_quiet_too_long_is_idle() {
        let mut sessions = Sessions::default();
        session(&mut sessions, "w", "/p/w", &["UserPromptSubmit"], 0);
        session(&mut sessions, "q", "/p/q", &["Notification"], 0);
        let states = |now| board(&sessions, now).rows.iter().map(|row| row.state).collect::<Vec<_>>();
        assert_eq!(states(29 * MINUTE), [Shown::Waiting, Shown::Working]);
        assert_eq!(states(31 * MINUTE), [Shown::Waiting, Shown::Idle]);
        assert_eq!(states(61 * MINUTE), [Shown::Idle, Shown::Idle]);
        assert_eq!(board(&sessions, 61 * MINUTE).mode, Some(Mode::Idle));
    }

    #[test]
    fn the_bar_shows_done_for_a_few_seconds_and_the_popup_until_the_next_prompt() {
        let mut sessions = Sessions::default();
        session(&mut sessions, "d", "/p/d", &["Stop"], 1_000);
        assert_eq!(board(&sessions, 5_000).mode, Some(Mode::Done));
        let later = board(&sessions, 12 * MINUTE);
        assert_eq!((later.mode, later.rows[0].state), (Some(Mode::Idle), Shown::Done));
    }

    #[test]
    fn limits_are_read_from_the_status_line_and_dropped_once_reset() {
        let input = serde_json::json!({
            "session_id": "s1",
            "rate_limits": {
                "five_hour": { "used_percentage": 23.5, "resets_at": 1_000 },
                "seven_day": { "used_percentage": 41.2, "resets_at": 9_000 }
            }
        });
        let usage = Usage::from_status_line(&input, 500_000).unwrap();
        assert_eq!(usage.five_hour, Some(Window { used_percentage: 23.5, resets_at: 1_000 }));
        let later = usage.current(2_000_000);
        assert_eq!((later.five_hour, later.seven_day.map(|week| week.used_percentage)), (None, Some(41.2)));
        assert_eq!(Usage::from_status_line(&serde_json::json!({ "model": {} }), 1), None);
        assert_eq!(Usage::from_status_line(&serde_json::json!({ "rate_limits": {} }), 1), None);
    }

    #[test]
    fn the_file_reads_back_as_it_was_written() {
        let mut sessions = Sessions::default();
        session(&mut sessions, "r", "/p/r", &["UserPromptSubmit"], 0);
        let written = board(&sessions, 1);
        let text = serde_json::to_string(&written).unwrap();
        assert_eq!(serde_json::from_str::<Board>(&text).unwrap(), written);
        assert!(text.starts_with(r#"{"mode":"working","rows":[{"key":"r","#), "{text}");
    }
}
