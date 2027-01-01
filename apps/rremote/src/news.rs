//! What is worth a buzz, and what it says: a session that has waited for you a
//! while, once for each wait, and a download that finished, once ever. Pure:
//! the times come from the caller.

use std::collections::HashMap;

use agents::{Activity, Session};
use serde::Serialize;
use servers::Finished;

/// More downloads than this at once, a season most likely, are one message.
const APART: usize = 3;
/// Characters of a prompt or a name, as a notification shows only a few lines.
const LONGEST: usize = 200;

/// One notification, as `worker.js` reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// The page a tap opens.
    pub page: &'static str,
    /// A later one with the same tag takes its place on the phone.
    pub tag: String,
}

impl Notice {
    /// Sent when a phone turns its bell on, so the whole way there is tried.
    pub fn hello() -> Self {
        Self {
            title: "Notifications are on".into(),
            body: "This is how your PC reaches this phone.".into(),
            page: "projects",
            tag: "hello".into(),
        }
    }
}

/// The sessions waiting now, by key.
#[derive(Debug, Default)]
pub struct Waits {
    looked: bool,
    waiting: HashMap<String, Wait>,
}

#[derive(Debug, Clone, Copy)]
struct Wait {
    since: u64,
    told: bool,
}

impl Waits {
    /// The sessions that have now waited `after` milliseconds. The wait counts
    /// from when it was first seen: rAgents moves a session's own time on with
    /// each hook, also while it still waits. One already waiting that long at
    /// the first look was told of by the copy before this one, or began before
    /// a phone was listening.
    pub fn news(&mut self, sessions: &[Session], now: u64, after: u64) -> Vec<Notice> {
        let first_look = !std::mem::replace(&mut self.looked, true);
        let mut still = HashMap::new();
        let mut news = Vec::new();
        for session in sessions.iter().filter(|session| session.state == Activity::Waiting) {
            let mut wait = self.waiting.get(&session.key).copied().unwrap_or_else(|| {
                let since = if first_look { session.at.min(now) } else { now };
                Wait { since, told: first_look && now - since >= after }
            });
            if !wait.told && now.saturating_sub(wait.since) >= after {
                wait.told = true;
                news.push(Notice {
                    title: format!("{} waits for you", short(&session.name)),
                    body: short(session.prompt.as_deref().unwrap_or_default()),
                    page: "projects",
                    tag: format!("session {}", session.key),
                });
            }
            still.insert(session.key.clone(), wait);
        }
        self.waiting = still;
        news
    }
}

/// The downloads that finished after `since` and before `now` (Unix seconds),
/// and the `since` of the next look. The second that is still running waits
/// for the next look, as another download may yet finish in it.
pub fn downloads(finished: &[Finished], since: u64, now: u64) -> (Vec<Notice>, u64) {
    let new: Vec<&Finished> = finished.iter().filter(|download| download.at > since && download.at < now).collect();
    let since = new.iter().map(|download| download.at).max().unwrap_or(since);
    let notice = |title: &str, body: String, tag: String| Notice { title: title.into(), body, page: "servers", tag };
    let notices = if new.len() > APART {
        let names: Vec<&str> = new.iter().take(APART).map(|download| download.name.as_str()).collect();
        let body = short(&format!("{} and {} more", names.join(", "), new.len() - APART));
        vec![notice(&format!("{} downloads finished", new.len()), body, format!("downloads {since}"))]
    } else {
        let one = |download: &&Finished| {
            notice("Download finished", short(&download.name), format!("download {}", short(&download.name)))
        };
        new.iter().map(one).collect()
    };
    (notices, since)
}

fn short(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFTER: u64 = 30_000;
    const START: u64 = 1_000_000;

    fn session(state: Activity, at: u64) -> Session {
        Session {
            key: "fix-bar".into(),
            name: "fix-bar".into(),
            folder: "/p/bar".into(),
            state,
            at,
            prompt: Some("Fix the bar".into()),
            pane: None,
        }
    }

    /// A phone has been listening since `START`, with nothing waiting then.
    fn listening() -> Waits {
        let mut waits = Waits::default();
        assert_eq!(waits.news(&[session(Activity::Working, START)], START, AFTER), []);
        waits
    }

    #[test]
    fn a_wait_buzzes_once() {
        let mut waits = listening();
        let mut look = |seconds: u64| {
            // Its own time moves while it waits, which changes nothing.
            let now = START + seconds * 1000;
            waits.news(&[session(Activity::Waiting, now)], now, AFTER)
        };
        assert_eq!(look(2), []);
        assert_eq!(look(31), []);
        let news = look(32);
        assert_eq!(news.len(), 1);
        assert_eq!((news[0].title.as_str(), news[0].body.as_str()), ("fix-bar waits for you", "Fix the bar"));
        assert_eq!(look(34), []);
        assert_eq!(look(3000), []);
    }

    #[test]
    fn a_session_answered_quickly_does_not_buzz() {
        let mut waits = listening();
        assert_eq!(waits.news(&[session(Activity::Waiting, START)], START + 2000, AFTER), []);
        assert_eq!(waits.news(&[session(Activity::Working, START)], START + 20_000, AFTER), []);
        // The next question has a wait of its own.
        assert_eq!(waits.news(&[session(Activity::Waiting, START)], START + 40_000, AFTER), []);
        assert_eq!(waits.news(&[session(Activity::Waiting, START)], START + 70_000, AFTER).len(), 1);
    }

    #[test]
    fn a_finished_or_quiet_session_does_not_buzz() {
        let mut waits = listening();
        for state in [Activity::Done, Activity::Idle, Activity::Working] {
            assert_eq!(waits.news(&[session(state, START)], START + 90_000, AFTER), []);
        }
    }

    #[test]
    fn a_restart_does_not_repeat_a_wait_but_finishes_counting_a_new_one() {
        let mut waits = Waits::default();
        assert_eq!(waits.news(&[session(Activity::Waiting, START - 60_000)], START, AFTER), []);
        assert_eq!(waits.news(&[session(Activity::Waiting, START - 60_000)], START + 60_000, AFTER), []);
        let mut waits = Waits::default();
        assert_eq!(waits.news(&[session(Activity::Waiting, START - 10_000)], START, AFTER), []);
        assert_eq!(waits.news(&[session(Activity::Waiting, START - 10_000)], START + 20_000, AFTER).len(), 1);
    }

    #[test]
    fn a_wait_of_nothing_buzzes_at_once_and_a_clock_set_back_does_no_harm() {
        let mut waits = listening();
        assert_eq!(waits.news(&[session(Activity::Waiting, START)], START, 0).len(), 1);
        let mut waits = Waits::default();
        assert_eq!(waits.news(&[session(Activity::Waiting, START)], START - 5000, AFTER), []);
        assert_eq!(waits.news(&[session(Activity::Waiting, START)], START - 9000, AFTER), []);
    }

    fn finished(names: &[(&str, u64)]) -> Vec<Finished> {
        names.iter().map(|(name, at)| Finished { name: (*name).into(), at: *at }).collect()
    }

    #[test]
    fn a_download_buzzes_once_with_its_name() {
        let list = finished(&[("Linux.iso", 105), ("old", 90)]);
        let (news, since) = downloads(&list, 100, 110);
        assert_eq!(news.len(), 1);
        assert_eq!((news[0].title.as_str(), news[0].body.as_str()), ("Download finished", "Linux.iso"));
        assert_eq!((news[0].page, since), ("servers", 105));
        assert_eq!(downloads(&list, since, 140), (Vec::new(), 105));
    }

    #[test]
    fn a_download_finished_this_very_second_waits_for_the_next_look() {
        let (news, since) = downloads(&finished(&[("a", 110)]), 100, 110);
        assert_eq!((news.len(), since), (0, 100));
        assert_eq!(downloads(&finished(&[("b", 110), ("a", 110)]), since, 111).0.len(), 2);
    }

    #[test]
    fn a_whole_season_is_one_message() {
        let list = finished(&[("e5", 105), ("e4", 104), ("e3", 103), ("e2", 102), ("e1", 101)]);
        let (news, since) = downloads(&list, 100, 110);
        assert_eq!(news.len(), 1);
        assert_eq!((news[0].title.as_str(), news[0].body.as_str()), ("5 downloads finished", "e5, e4, e3 and 2 more"));
        assert_eq!(since, 105);
    }

    #[test]
    fn a_long_prompt_is_cut_between_characters() {
        assert_eq!(short(&"س".repeat(LONGEST)), "س".repeat(LONGEST));
        assert_eq!(short(&"س".repeat(LONGEST + 1)), format!("{}…", "س".repeat(LONGEST)));
    }
}
