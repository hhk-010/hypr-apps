//! What each Claude Code session is doing, from its hook events: working,
//! waiting for you, or done. These are claude-chime's rules, which it learnt
//! the hard way: a late hook from a finished turn must not restart it, another
//! agent's tool must not clear a question still open, and only prompts that
//! block Claude until you answer count as waiting.
//!
//! A session is kept under its name, the one `claude-session` gives it (its
//! transcript's last `customTitle`), so the session `/clear` starts in its
//! place takes over its row. A session without a name is kept under its id.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The fields of a hook's JSON that matter here. The rest (a tool's input
/// and output can be large) is left out by the hook before it is sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HookEvent {
    pub session_id: String,
    pub hook_event_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notification_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
}

/// Where the hook ran: its tmux pane, and the folder Claude was started in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// `$TMUX`: the server's socket, its pid and the session's number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tmux: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane: Option<String>,
    /// `$CLAUDE_PROJECT_DIR`, which stays put when Claude runs `cd`; `cwd` follows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_dir: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Waiting,
    Working,
    /// The turn finished: Claude is idle until the next prompt.
    Done,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Working => "working",
            Self::Done => "done",
        }
    }
}

/// The tmux pane a session runs in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pane {
    pub socket: String,
    pub pane: String,
}

impl Pane {
    pub fn of(place: &Place) -> Option<Self> {
        let socket = place.tmux.as_deref()?.split(',').next()?.to_owned();
        let pane = place.pane.clone()?;
        (!socket.is_empty() && !pane.is_empty()).then_some(Self { socket, pane })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The project folder's name, and the folder.
    pub project: String,
    pub folder: String,
    pub state: State,
    /// Unix milliseconds of the last event that said something about the state.
    pub at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_id: Option<String>,
    /// The agent that asked the open question, `main` for Claude itself.
    pub asker: String,
    /// The first line of the last prompt typed, for rProjects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane: Option<Pane>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
}

/// A session's state before and after an event, `None` for not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub key: String,
    pub from: Option<State>,
    pub to: Option<State>,
    /// The pane the session is in now.
    pub pane: Option<Pane>,
    /// A pane no session is in any more, whose mark is to be cleared: the
    /// pane of a session that ended, or of the one a new session replaced.
    pub left: Option<Pane>,
}

const MAIN_AGENT: &str = "main";
/// Only prompts that block Claude until you answer count; the "waiting for
/// your input" reminder after a finished reply does not.
const BLOCKING_NOTIFICATIONS: [&str; 2] = ["permission_prompt", "elicitation_dialog"];
/// Tools that put a question or a plan in front of you and wait for the answer.
pub const QUESTION_TOOLS: [&str; 2] = ["AskUserQuestion", "ExitPlanMode"];
/// The longest prompt line kept, in characters.
const PROMPT_LENGTH: usize = 120;

/// What an event does to a session's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Unchanged,
    Becomes(State),
    Ends,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Sessions(pub BTreeMap<String, Session>);

impl Sessions {
    #[cfg(test)]
    pub fn get(&self, key: &str) -> Option<&Session> {
        self.0.get(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Session)> {
        self.0.iter()
    }

    fn key_of_id(&self, id: &str) -> Option<String> {
        self.0.iter().find(|(_, session)| session.id == id).map(|(key, _)| key.clone())
    }

    /// Takes in one hook event; `name` is the session's name, if it has one.
    /// Returns the change, or nothing when the event changes no state.
    pub fn apply(&mut self, event: &HookEvent, place: &Place, name: Option<String>, now: u64) -> Option<Change> {
        if event.session_id.is_empty() {
            return None;
        }
        let old_key = self.key_of_id(&event.session_id);
        let previous = old_key.as_ref().and_then(|key| self.0.get(key)).cloned();
        // A transcript not read (or without a name) keeps the name already found.
        let name = name.or_else(|| previous.as_ref().and_then(|session| session.name.clone()));
        let key = name.clone().unwrap_or_else(|| event.session_id.clone());
        match next_state(event, previous.as_ref()) {
            Next::Unchanged => None,
            Next::Ends => {
                let key = old_key?;
                let removed = self.0.remove(&key)?;
                Some(Change { key, from: Some(removed.state), to: None, pane: None, left: removed.pane })
            }
            Next::Becomes(state) => {
                if let Some(old) = old_key.filter(|old| *old != key) {
                    self.0.remove(&old);
                }
                // A session /clear started under the same name takes the old one's row.
                let replaced = self.0.get(&key).filter(|session| session.id != event.session_id).cloned();
                let entry = entry(event, place, name, previous.as_ref(), state, now);
                let pane = entry.pane.clone();
                self.0.insert(key.clone(), entry);
                let left = replaced
                    .and_then(|session| session.pane)
                    .or_else(|| previous.as_ref().and_then(|session| session.pane.clone()))
                    .filter(|left| Some(left) != pane.as_ref());
                let from = previous.map(|session| session.state);
                Some(Change { key, from, to: Some(state), pane, left })
            }
        }
    }

    /// Forgets the session under `key`, as if it had ended.
    pub fn forget(&mut self, key: &str) -> Option<Change> {
        let removed = self.0.remove(key)?;
        Some(Change { key: key.to_owned(), from: Some(removed.state), to: None, pane: None, left: removed.pane })
    }

    /// Forgets the sessions quiet for longer than `after` milliseconds: those
    /// that never said they ended (a crash, a closed terminal).
    pub fn forget_quiet(&mut self, now: u64, after: u64) -> Vec<Change> {
        let quiet: Vec<String> = self
            .0
            .iter()
            .filter(|(_, session)| now.saturating_sub(session.at) >= after)
            .map(|(key, _)| key.clone())
            .collect();
        quiet.iter().filter_map(|key| self.forget(key)).collect()
    }
}

fn agent_of(event: &HookEvent) -> String {
    event.agent_id.clone().unwrap_or_else(|| MAIN_AGENT.to_owned())
}

fn next_state(event: &HookEvent, previous: Option<&Session>) -> Next {
    match event.hook_event_name.as_str() {
        "UserPromptSubmit" => Next::Becomes(State::Working),
        "Stop" => Next::Becomes(State::Done),
        "SessionEnd" => Next::Ends,
        "Notification" => {
            let blocking =
                event.notification_type.as_deref().is_some_and(|kind| BLOCKING_NOTIFICATIONS.contains(&kind))
                    || event.message.as_deref().is_some_and(|message| message.to_lowercase().contains("permission"));
            if blocking { Next::Becomes(State::Waiting) } else { Next::Unchanged }
        }
        "PreToolUse" => match event.tool_name.as_deref() {
            Some(tool) if QUESTION_TOOLS.contains(&tool) => Next::Becomes(State::Waiting),
            _ => Next::Unchanged,
        },
        // Only notes who is asking: the Notification that follows says it waits.
        "PermissionRequest" => Next::Becomes(previous.map_or(State::Working, |session| session.state)),
        "PostToolUse" | "PostToolUseFailure" => {
            let finished_this_turn = previous.is_some_and(|session| {
                session.state == State::Done && (session.prompt_id.is_none() || session.prompt_id == event.prompt_id)
            });
            let asked_by_another =
                previous.is_some_and(|session| session.state == State::Waiting && session.asker != agent_of(event));
            if finished_this_turn || asked_by_another { Next::Unchanged } else { Next::Becomes(State::Working) }
        }
        _ => Next::Unchanged,
    }
}

fn asker_after(event: &HookEvent, previous: Option<&Session>) -> String {
    match event.hook_event_name.as_str() {
        "PermissionRequest" | "PreToolUse" => agent_of(event),
        "Notification" => event
            .agent_id
            .clone()
            .or_else(|| previous.map(|session| session.asker.clone()))
            .unwrap_or_else(|| MAIN_AGENT.to_owned()),
        _ => previous.map_or_else(|| MAIN_AGENT.to_owned(), |session| session.asker.clone()),
    }
}

fn entry(
    event: &HookEvent,
    place: &Place,
    name: Option<String>,
    previous: Option<&Session>,
    state: State,
    now: u64,
) -> Session {
    let note_only = event.hook_event_name == "PermissionRequest";
    let folder = place
        .project_dir
        .clone()
        .or_else(|| event.cwd.clone())
        .filter(|folder| !folder.is_empty())
        .or_else(|| previous.map(|session| session.folder.clone()))
        .unwrap_or_default();
    let project = folder_name(&folder);
    let prompt = match event.prompt.as_deref() {
        Some(prompt) if event.hook_event_name == "UserPromptSubmit" && !is_claudes_own(prompt) => first_line(prompt),
        _ => previous.and_then(|session| session.prompt.clone()),
    };
    Session {
        id: event.session_id.clone(),
        name: name.or_else(|| previous.and_then(|session| session.name.clone())),
        project,
        folder,
        state,
        at: if note_only { previous.map_or(now, |session| session.at) } else { now },
        prompt_id: event.prompt_id.clone().or_else(|| previous.and_then(|session| session.prompt_id.clone())),
        asker: asker_after(event, previous),
        prompt,
        pane: Pane::of(place).or_else(|| previous.and_then(|session| session.pane.clone())),
        transcript: event.transcript_path.clone().or_else(|| previous.and_then(|session| session.transcript.clone())),
    }
}

fn folder_name(folder: &str) -> String {
    folder.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_owned()
}

/// Whether Claude Code sent this prompt to itself, as it does when a command
/// in the background ends. It starts a turn like any other, but the prompt
/// worth showing is still the last one typed.
fn is_claudes_own(prompt: &str) -> bool {
    prompt.trim_start().starts_with("<task-notification>")
}

pub fn first_line(prompt: &str) -> Option<String> {
    let line = prompt.lines().map(str::trim).find(|line| !line.is_empty())?;
    let mut kept: String = line.chars().take(PROMPT_LENGTH).collect();
    if line.chars().count() > PROMPT_LENGTH {
        kept.push('…');
    }
    Some(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(name: &str) -> HookEvent {
        HookEvent { session_id: "s1".to_owned(), hook_event_name: name.to_owned(), ..HookEvent::default() }
    }

    fn tool(name: &str, tool: &str) -> HookEvent {
        HookEvent { tool_name: Some(tool.to_owned()), ..event(name) }
    }

    fn in_tmux() -> Place {
        Place {
            tmux: Some("/tmp/tmux-1000/default,812,0".to_owned()),
            pane: Some("%3".to_owned()),
            project_dir: Some("/home/me/projects/personal-apps".to_owned()),
        }
    }

    /// The state of session s1 after each event in turn.
    fn states(events: &[HookEvent]) -> Vec<Option<State>> {
        let mut sessions = Sessions::default();
        events
            .iter()
            .enumerate()
            .map(|(at, event)| {
                sessions.apply(event, &Place::default(), None, at as u64);
                sessions.get("s1").map(|session| session.state)
            })
            .collect()
    }

    #[test]
    fn a_prompt_works_and_a_stop_is_done_until_the_session_ends() {
        let events = [event("UserPromptSubmit"), tool("PostToolUse", "Bash"), event("Stop"), event("SessionEnd")];
        assert_eq!(states(&events), [Some(State::Working), Some(State::Working), Some(State::Done), None]);
    }

    #[test]
    fn only_a_prompt_that_blocks_claude_is_waiting() {
        let reminder = HookEvent { notification_type: Some("idle_prompt".to_owned()), ..event("Notification") };
        let permission = HookEvent { notification_type: Some("permission_prompt".to_owned()), ..event("Notification") };
        let worded =
            HookEvent { message: Some("Claude needs your permission to use Bash".to_owned()), ..event("Notification") };
        let events = [event("UserPromptSubmit"), reminder, permission, event("Stop"), worded];
        let expected = [State::Working, State::Working, State::Waiting, State::Done, State::Waiting];
        assert_eq!(states(&events), expected.map(Some));
    }

    #[test]
    fn a_question_or_a_plan_waits_and_other_tools_change_nothing() {
        let events = [event("UserPromptSubmit"), tool("PreToolUse", "Read"), tool("PreToolUse", "AskUserQuestion")];
        assert_eq!(states(&events), [Some(State::Working), Some(State::Working), Some(State::Waiting)]);
        assert_eq!(states(&[tool("PreToolUse", "ExitPlanMode")]), [Some(State::Waiting)]);
    }

    #[test]
    fn a_late_tool_hook_does_not_restart_a_finished_turn() {
        let prompt = |name| HookEvent { prompt_id: Some("p1".to_owned()), ..event(name) };
        let late = HookEvent { prompt_id: Some("p1".to_owned()), ..tool("PostToolUse", "Bash") };
        let next_turn = HookEvent { prompt_id: Some("p2".to_owned()), ..tool("PostToolUse", "Bash") };
        let events = [prompt("UserPromptSubmit"), prompt("Stop"), late, next_turn];
        assert_eq!(states(&events), [Some(State::Working), Some(State::Done), Some(State::Done), Some(State::Working)]);
    }

    #[test]
    fn another_agents_tool_leaves_an_open_question_open() {
        let asking = HookEvent { agent_id: Some("helper".to_owned()), ..tool("PermissionRequest", "Bash") };
        let waiting = HookEvent { notification_type: Some("permission_prompt".to_owned()), ..event("Notification") };
        let others = tool("PostToolUse", "Read");
        let answered = HookEvent { agent_id: Some("helper".to_owned()), ..tool("PostToolUse", "Bash") };
        let events = [event("UserPromptSubmit"), asking, waiting, others, answered];
        let expected = [State::Working, State::Working, State::Waiting, State::Waiting, State::Working];
        assert_eq!(states(&events), expected.map(Some));
    }

    #[test]
    fn a_permission_request_only_notes_the_asker_and_keeps_the_time() {
        let mut sessions = Sessions::default();
        sessions.apply(&event("UserPromptSubmit"), &Place::default(), None, 100);
        let change = sessions.apply(&tool("PermissionRequest", "Bash"), &Place::default(), None, 900).unwrap();
        assert_eq!((change.from, change.to), (Some(State::Working), Some(State::Working)));
        assert_eq!(sessions.get("s1").unwrap().at, 100);
    }

    #[test]
    fn a_named_session_is_kept_under_its_name_with_its_pane_and_prompt() {
        let mut sessions = Sessions::default();
        let prompt =
            HookEvent { prompt: Some("\n  Fix the bar\nand the popup".to_owned()), ..event("UserPromptSubmit") };
        let change = sessions.apply(&prompt, &in_tmux(), Some("personal-apps-1".to_owned()), 5).unwrap();
        assert_eq!(change.key, "personal-apps-1");
        let session = sessions.get("personal-apps-1").unwrap();
        assert_eq!((session.project.as_str(), session.prompt.as_deref()), ("personal-apps", Some("Fix the bar")));
        assert_eq!(session.pane, Some(Pane { socket: "/tmp/tmux-1000/default".to_owned(), pane: "%3".to_owned() }));
        // Later events keep the name and pane even without them.
        sessions.apply(&event("Stop"), &Place::default(), None, 6);
        assert_eq!(sessions.get("personal-apps-1").unwrap().state, State::Done);
        assert_eq!(sessions.iter().count(), 1);
    }

    #[test]
    fn the_session_clear_starts_takes_over_the_name() {
        let mut sessions = Sessions::default();
        let name = || Some("rshelf-1".to_owned());
        sessions.apply(&event("Stop"), &in_tmux(), name(), 1);
        let after_clear = HookEvent { session_id: "s2".to_owned(), ..event("UserPromptSubmit") };
        let change = sessions.apply(&after_clear, &in_tmux(), name(), 2).unwrap();
        assert_eq!((change.from, change.to, change.left), (None, Some(State::Working), None));
        assert_eq!(sessions.get("rshelf-1").unwrap().id, "s2");
        // Resumed in another pane, the old pane loses its mark.
        let elsewhere = Place { pane: Some("%9".to_owned()), ..in_tmux() };
        let moved = HookEvent { session_id: "s3".to_owned(), ..event("UserPromptSubmit") };
        let change = sessions.apply(&moved, &elsewhere, name(), 3).unwrap();
        assert_eq!(change.left.map(|left| left.pane).as_deref(), Some("%3"));
        assert_eq!(sessions.get("rshelf-1").unwrap().id, "s3");
        // The old session's late end does not remove the new one.
        assert_eq!(sessions.apply(&event("SessionEnd"), &Place::default(), name(), 4), None);
        assert!(sessions.get("rshelf-1").is_some());
    }

    #[test]
    fn a_renamed_session_moves_to_its_new_name() {
        let mut sessions = Sessions::default();
        sessions.apply(&event("UserPromptSubmit"), &Place::default(), None, 1);
        sessions.apply(&event("Stop"), &Place::default(), Some("notes".to_owned()), 2);
        let keys: Vec<&String> = sessions.iter().map(|(key, _)| key).collect();
        assert_eq!(keys, ["notes"]);
    }

    #[test]
    fn quiet_sessions_are_forgotten_with_their_panes() {
        let mut sessions = Sessions::default();
        sessions.apply(&event("UserPromptSubmit"), &in_tmux(), None, 1_000);
        assert!(sessions.forget_quiet(2_000, 5_000).is_empty());
        let forgotten = sessions.forget_quiet(7_000, 5_000);
        assert_eq!(forgotten.len(), 1);
        assert_eq!(forgotten[0].to, None);
        assert!(forgotten[0].left.is_some());
    }

    #[test]
    fn events_without_a_session_or_unknown_ones_change_nothing() {
        let mut sessions = Sessions::default();
        assert_eq!(sessions.apply(&HookEvent::default(), &Place::default(), None, 1), None);
        assert_eq!(sessions.apply(&event("PreCompact"), &Place::default(), None, 1), None);
        assert_eq!(sessions.apply(&event("SessionEnd"), &Place::default(), None, 1), None);
    }

    #[test]
    fn a_background_commands_end_starts_a_turn_but_keeps_the_prompt_typed() {
        let mut sessions = Sessions::default();
        let prompt = |text: &str| HookEvent { prompt: Some(text.to_owned()), ..event("UserPromptSubmit") };
        sessions.apply(&prompt("Fix the bar"), &in_tmux(), Some("app-1".to_owned()), 1);
        sessions.apply(&event("Stop"), &in_tmux(), Some("app-1".to_owned()), 2);
        sessions.apply(&prompt("<task-notification>"), &in_tmux(), Some("app-1".to_owned()), 3);
        let (_, session) = sessions.iter().next().unwrap();
        assert_eq!((session.state, session.prompt.as_deref()), (State::Working, Some("Fix the bar")));
    }

    #[test]
    fn a_long_prompt_is_cut_with_an_ellipsis() {
        let long = "x".repeat(200);
        let kept = first_line(&long).unwrap();
        assert_eq!(kept.chars().count(), PROMPT_LENGTH + 1);
        assert!(kept.ends_with('…'));
    }
}
