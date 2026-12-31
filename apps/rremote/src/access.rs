//! Who may ask. rRemote listens on 127.0.0.1 only, so a request comes from
//! this PC or through Tailscale Serve, which adds who sent it in
//! `Tailscale-User-Login` and drops any such header the sender wrote.
//!
//! - Through Serve, the login must be the one this PC is signed in with. Other
//!   people on the tailnet, devices shared with it and tagged devices are
//!   refused, and so is the internet: Funnel's requests carry no login.
//!   A guest is one of those people whose login is in the config, and sees only
//!   what `server` lets guests see.
//! - Straight from this PC, the host must be localhost. A web page elsewhere
//!   that points its own name at 127.0.0.1 (DNS rebinding) could otherwise read
//!   the answers through this PC's browser, and write the login header itself,
//!   which is why the host Serve answers for is checked as well.
//!
//! What changes something needs more than that: any page open in the owner's
//! browser can send a POST here, and it comes with the owner's login. The
//! browser says which page sent it in `Origin`, which must be rRemote's own.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;
use servers::ask::{self, PROGRAM_TIMEOUT};

/// How long an answer from `tailscale` holds: signing in with another account
/// counts within a minute, and the phone's polling does not run it each time.
const KEEP: Duration = Duration::from_secs(60);

/// What a request says about where it came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sender {
    pub host: Option<String>,
    pub logins: Vec<String>,
    /// The page that sent it, which a browser adds to every POST.
    pub origin: Option<String>,
    /// A proxy passed it on: it has a header only a proxy adds.
    pub forwarded: bool,
}

/// The account this PC is signed in to Tailscale with, and its name there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub login: String,
    pub host: String,
}

/// Whom a request is from, of those let in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Owner,
    Guest,
}

pub struct Door {
    tailscale: PathBuf,
    /// The logins of `[guests]` in the config.
    guests: Vec<String>,
    owner: Mutex<Option<(Instant, Owner)>>,
}

impl Door {
    pub fn new(tailscale: PathBuf, guests: Vec<String>) -> Self {
        Self { tailscale, guests, owner: Mutex::default() }
    }

    /// `None` for someone to turn away.
    pub fn who(&self, sender: &Sender) -> Option<Who> {
        if is_this_pc(sender) {
            return Some(Who::Owner);
        }
        let owner = self.owner()?;
        if is_from(sender, &owner.host, &owner.login) {
            return Some(Who::Owner);
        }
        self.guests.iter().any(|guest| is_from(sender, &owner.host, guest)).then_some(Who::Guest)
    }

    /// Asked again until it is known: Tailscale may be signed in later.
    fn owner(&self) -> Option<Owner> {
        let mut kept = self.owner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, owner)) = kept.as_ref().filter(|(at, _)| at.elapsed() < KEEP) {
            return Some(owner.clone());
        }
        let output = ask::output(&self.tailscale, &["status", "--json"], PROGRAM_TIMEOUT);
        let owner = serde_json::from_str(&output).ok().and_then(|report| owner(&report));
        *kept = owner.clone().map(|owner| (Instant::now(), owner));
        owner
    }
}

/// Whether rRemote's own page sent it. The host must have been admitted first:
/// this only compares the two.
pub fn is_own_page(sender: &Sender) -> bool {
    // Tailscale Serve is HTTPS, and straight from this PC is not.
    let scheme = if sender.forwarded { "https://" } else { "http://" };
    let origin = sender.origin.as_deref().and_then(|origin| origin.strip_prefix(scheme));
    matches!((origin, sender.host.as_deref()), (Some(origin), Some(host)) if origin.eq_ignore_ascii_case(host))
}

fn owner(report: &Value) -> Option<Owner> {
    let me = report.get("Self")?;
    let user = me.get("UserID")?.to_string();
    let login = report.get("User")?.get(user)?.get("LoginName")?.as_str()?;
    let host = me.get("DNSName")?.as_str()?.trim_end_matches('.');
    (!login.is_empty() && !host.is_empty()).then(|| Owner { login: login.to_owned(), host: host.to_owned() })
}

fn is_this_pc(sender: &Sender) -> bool {
    !sender.forwarded
        && sender.logins.is_empty()
        && matches!(sender.host.as_deref().map(without_port), Some("localhost" | "127.0.0.1"))
}

/// Passed on by Serve, which answers for `host`, from the account `login`.
fn is_from(sender: &Sender, host: &str, login: &str) -> bool {
    let asked = sender.host.as_deref().map(without_port).unwrap_or_default();
    asked.trim_end_matches('.').eq_ignore_ascii_case(host)
        && matches!(sender.logins.as_slice(), [one] if !one.is_empty() && one.eq_ignore_ascii_case(login))
}

fn without_port(host: &str) -> &str {
    host.rsplit_once(':').map_or(host, |(name, _)| name)
}

#[cfg(test)]
mod tests {
    use fake_server::script;

    use super::*;

    const SIGNED_IN: &str = r#"echo '{"Self": {"UserID": 7, "DNSName": "pc.tail1.ts.net."},
        "User": {"7": {"LoginName": "me@example.com"}, "8": {"LoginName": "friend@example.com"}}}'"#;

    fn sender(host: &str, login: Option<&str>) -> Sender {
        Sender {
            host: Some(host.to_owned()),
            logins: login.map(str::to_owned).into_iter().collect(),
            origin: None,
            forwarded: login.is_some(),
        }
    }

    fn admits(tailscale: &str, sender: &Sender) -> bool {
        let folder = tempfile::tempdir().unwrap();
        Door::new(script(folder.path(), "tailscale", tailscale), Vec::new()).who(sender).is_some()
    }

    #[test]
    fn a_guest_is_let_in_as_one_and_never_as_me() {
        let folder = tempfile::tempdir().unwrap();
        let guests = vec!["wife@example.com".to_owned(), "me@example.com".to_owned(), String::new()];
        let door = Door::new(script(folder.path(), "tailscale", SIGNED_IN), guests);
        let who = |host, login| door.who(&sender(host, login));
        assert_eq!(who("pc.tail1.ts.net:8443", Some("Wife@example.com")), Some(Who::Guest));
        assert_eq!(who("pc.tail1.ts.net", Some("me@example.com")), Some(Who::Owner));
        assert_eq!(who("pc.tail1.ts.net", Some("friend@example.com")), None);
        assert_eq!(who("pc.tail1.ts.net", Some("")), None);
        assert_eq!(who("evil.example", Some("wife@example.com")), None);
        assert_eq!(who("localhost", Some("wife@example.com")), None);
    }

    #[test]
    fn my_own_devices_are_let_in_through_tailscale() {
        assert!(admits(SIGNED_IN, &sender("pc.tail1.ts.net", Some("me@example.com"))));
        assert!(admits(SIGNED_IN, &sender("PC.tail1.ts.net:443", Some("Me@example.com"))));
    }

    #[test]
    fn anyone_else_on_the_tailnet_and_the_internet_are_not() {
        assert!(!admits(SIGNED_IN, &sender("pc.tail1.ts.net", Some("friend@example.com"))));
        // Funnel and tagged devices: passed on, with no login.
        assert!(!admits(SIGNED_IN, &Sender { forwarded: true, ..sender("pc.tail1.ts.net", None) }));
        let two = Sender {
            logins: vec!["me@example.com".into(), "friend@example.com".into()],
            ..sender("pc.tail1.ts.net", Some(""))
        };
        assert!(!admits(SIGNED_IN, &two));
    }

    #[test]
    fn a_request_passed_on_cannot_claim_to_be_this_pc() {
        assert!(!admits(SIGNED_IN, &Sender { forwarded: true, ..sender("localhost", None) }));
        assert!(!admits(SIGNED_IN, &sender("localhost", Some("friend@example.com"))));
    }

    #[test]
    fn this_pc_is_let_in_only_by_its_own_name() {
        assert!(admits("exit 1", &sender("localhost:7710", None)));
        assert!(admits("exit 1", &sender("127.0.0.1:7710", None)));
        // DNS rebinding: a page elsewhere whose name leads to 127.0.0.1.
        assert!(!admits(SIGNED_IN, &sender("evil.example:7710", None)));
        assert!(!admits(SIGNED_IN, &sender("evil.example:7710", Some("me@example.com"))));
        assert!(!admits(SIGNED_IN, &Sender::default()));
    }

    #[test]
    fn only_rremotes_own_page_may_change_something() {
        let from = |sender: Sender, origin: &str| is_own_page(&Sender { origin: Some(origin.to_owned()), ..sender });
        let phone = || sender("pc.tail1.ts.net", Some("me@example.com"));
        let here = || sender("localhost:7710", None);
        assert!(from(phone(), "https://pc.tail1.ts.net"));
        assert!(from(here(), "http://localhost:7710"));
        assert!(!is_own_page(&phone()) && !is_own_page(&here()));
        for other in ["https://evil.example", "http://pc.tail1.ts.net", "https://pc.tail1.ts.net:8443", "null", ""] {
            assert!(!from(phone(), other), "{other}");
        }
        // Another program's page on this PC.
        assert!(!from(here(), "http://localhost:3000"));
    }

    #[test]
    fn nobody_comes_through_while_tailscale_is_signed_out() {
        let phone = sender("pc.tail1.ts.net", Some("me@example.com"));
        assert!(!admits("exit 1", &phone));
        assert!(!admits(
            r#"echo '{"BackendState": "NeedsLogin", "Self": {"UserID": 0, "DNSName": ""}, "User": null}'"#,
            &phone
        ));
    }

    #[test]
    fn signing_in_later_counts_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let door = Door::new(script(folder.path(), "tailscale", "exit 1"), Vec::new());
        let phone = sender("pc.tail1.ts.net", Some("me@example.com"));
        assert_eq!(door.who(&phone), None);
        script(folder.path(), "tailscale", SIGNED_IN);
        assert_eq!(door.who(&phone), Some(Who::Owner));
    }
}
