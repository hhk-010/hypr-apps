//! What the short-lived commands send to the running copy: a hook's event
//! (`--hook`), the limits from the status line (`--status-line`), a session to
//! forget (`--forget`, which rProjects' `x` runs) or `--stop`. Each is one JSON message on the Unix
//! socket, and nothing comes back, so a hook is done in a millisecond.
//!
//! When no copy answers, the first command to find that starts one
//! (`crates/resident`), so the first hook after a login or an update brings it
//! up.

use std::io::{self, Read};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::board::Usage;
use crate::sessions::{HookEvent, Place, QUESTION_TOOLS, first_line};

/// The longest message the running copy reads.
pub const LONGEST: u64 = 1 << 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    Hook { event: Box<HookEvent>, place: Place },
    Usage { usage: Usage },
    Forget { key: String },
    Stop,
}

pub fn send(socket: &Path, message: &Message) -> io::Result<()> {
    resident::send(socket, &serde_json::to_vec(message).map_err(io::Error::other)?)
}

/// Sends `message`, starting the running copy first if none answers.
pub fn deliver(socket: &Path, message: &Message) -> io::Result<()> {
    resident::deliver(socket, &serde_json::to_vec(message).map_err(io::Error::other)?, "--serve")
}

/// The message for a hook's JSON on stdin, with where the hook ran taken from
/// its environment. Only the fields that matter are kept: a tool's input and
/// output can be large, and so can a pasted prompt, of which only the first
/// line is shown. A tool about to run changes nothing unless it asks a
/// question, so the rest are not sent at all: they come with every tool call.
pub fn hook_message(input: &str, variable: impl Fn(&str) -> Option<String>) -> Option<Message> {
    let mut event: HookEvent = serde_json::from_str(input).ok()?;
    if event.session_id.is_empty() {
        return None;
    }
    if event.hook_event_name == "PreToolUse"
        && !event.tool_name.as_deref().is_some_and(|tool| QUESTION_TOOLS.contains(&tool))
    {
        return None;
    }
    // A prompt with no words stays one, so it still clears the last prompt shown.
    event.prompt = event.prompt.map(|prompt| first_line(&prompt).unwrap_or_default());
    let place =
        Place { tmux: variable("TMUX"), pane: variable("TMUX_PANE"), project_dir: variable("CLAUDE_PROJECT_DIR") };
    Some(Message::Hook { event: Box::new(event), place })
}

/// The message for a status line's input, when it holds the plan's limits.
pub fn usage_message(input: &[u8], now: u64) -> Option<Message> {
    let input: Value = serde_json::from_slice(input).ok()?;
    Usage::from_status_line(&input, now).map(|usage| Message::Usage { usage })
}

/// Reads all of stdin, or as much as there is before an error.
pub fn read_stdin() -> Vec<u8> {
    let mut input = Vec::new();
    let _ = io::stdin().lock().read_to_end(&mut input);
    input
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn a_hook_keeps_its_event_and_where_it_ran() {
        let input = r#"{"session_id":"s1","hook_event_name":"PostToolUse","tool_name":"Write",
            "tool_input":{"content":"a long file"},"cwd":"/p/x","prompt_id":"p1"}"#;
        let variable = |name: &str| match name {
            "TMUX" => Some("/tmp/tmux-1000/default,1,0".to_owned()),
            "TMUX_PANE" => Some("%1".to_owned()),
            _ => None,
        };
        let Some(Message::Hook { event, place }) = hook_message(input, variable) else { panic!("no message") };
        assert_eq!((event.tool_name.as_deref(), event.prompt_id.as_deref()), (Some("Write"), Some("p1")));
        assert_eq!((place.pane.as_deref(), place.project_dir), (Some("%1"), None));
        assert!(!serde_json::to_string(&event).unwrap().contains("a long file"));
        assert_eq!(hook_message("not json", |_| None), None);
        assert_eq!(hook_message(r#"{"hook_event_name":"Stop"}"#, |_| None), None);
    }

    #[test]
    fn only_a_question_tool_about_to_run_is_sent() {
        let before = |tool: &str| {
            let input = format!(r#"{{"session_id":"s1","hook_event_name":"PreToolUse","tool_name":"{tool}"}}"#);
            hook_message(&input, |_| None)
        };
        assert_eq!(before("Bash"), None);
        assert!(before("AskUserQuestion").is_some());
        let after = r#"{"session_id":"s1","hook_event_name":"PostToolUse","tool_name":"Bash"}"#;
        assert!(hook_message(after, |_| None).is_some());
    }

    #[test]
    fn a_long_prompt_is_sent_as_its_first_line() {
        let pasted = format!("\n  fix this\n{}", "x".repeat(2 << 20));
        let input = serde_json::json!({"session_id": "s1", "hook_event_name": "UserPromptSubmit", "prompt": pasted});
        let Some(message) = hook_message(&input.to_string(), |_| None) else { panic!("no message") };
        assert!(serde_json::to_vec(&message).unwrap().len() < 1_000);
        let Message::Hook { event, .. } = message else { panic!("not a hook") };
        assert_eq!(event.prompt.as_deref(), Some("fix this"));
    }

    #[test]
    fn a_prompt_with_no_words_is_still_sent_as_one() {
        let input = r#"{"session_id":"s1","hook_event_name":"UserPromptSubmit","prompt":"  \n "}"#;
        let Some(Message::Hook { event, .. }) = hook_message(input, |_| None) else { panic!("no hook") };
        assert_eq!(event.prompt.as_deref(), Some(""));
    }

    #[test]
    fn a_status_line_without_limits_sends_nothing() {
        let with = br#"{"rate_limits":{"five_hour":{"used_percentage":8,"resets_at":100}}}"#;
        assert!(matches!(usage_message(with, 1), Some(Message::Usage { .. })));
        assert_eq!(usage_message(br#"{"model":{"id":"x"}}"#, 1), None);
    }

    #[test]
    fn a_message_arrives_whole_on_the_socket() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("rAgents.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        send(&socket, &Message::Forget { key: "notes".to_owned() }).unwrap();
        let mut text = String::new();
        listener.accept().unwrap().0.read_to_string(&mut text).unwrap();
        assert_eq!(text, r#"{"kind":"forget","key":"notes"}"#);
        assert_eq!(serde_json::from_str::<Message>(&text).unwrap(), Message::Forget { key: "notes".to_owned() });
    }
}
