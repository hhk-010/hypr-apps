//! What rDictate tells the screen: Noctalia's OSD, the one pill in the middle
//! the old script used, or a notification on another shell. Each is shown on
//! a thread, so a slow shell never delays a recording.

use std::process::{Command, Stdio};
use std::thread;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cue {
    Listening,
    Muted,
    /// The press was too short to be meant.
    Cancelled,
    HeardNothing,
    Transcribing,
    Typed,
    Problem(String),
}

impl Cue {
    /// Its Tabler icon, as Noctalia names them, and its words.
    pub fn look(&self) -> (&'static str, String) {
        match self {
            Cue::Listening => ("microphone", "Listening…".to_owned()),
            Cue::Muted => ("microphone-off", "Microphone is muted".to_owned()),
            Cue::Cancelled => ("microphone-off", "Cancelled".to_owned()),
            Cue::HeardNothing => ("microphone-off", "Heard nothing".to_owned()),
            Cue::Transcribing => ("loader", "Transcribing…".to_owned()),
            Cue::Typed => ("check", "Typed".to_owned()),
            Cue::Problem(problem) => ("alert-triangle", problem.clone()),
        }
    }
}

pub fn show(cue: &Cue) {
    let (icon, words) = cue.look();
    thread::spawn(move || {
        let quiet = |command: &mut Command| {
            command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
        };
        let shown = quiet(Command::new("noctalia").args(["msg", "osd-show", icon, &words]));
        if !shown {
            // The synchronous hint makes each notification replace the last.
            quiet(Command::new("notify-send").args([
                "-a",
                "rDictate",
                "-t",
                "1500",
                "-h",
                "string:x-canonical-private-synchronous:rDictate",
                "rDictate",
                &words,
            ]));
        }
    });
}
