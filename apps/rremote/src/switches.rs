//! What the phone can switch on this PC. The page names a switch and a value,
//! both from the lists here, and never a command. Every switch is set and none
//! is toggled, so a second tap or a page left open for an hour cannot do the
//! opposite of what it says.
//!
//! Night light is the one that cannot be read: `nightlight-force-toggle`, the
//! PC's own key, changes it in Noctalia's memory and nothing prints that.

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use projects::git::within;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const KEEP: Duration = Duration::from_secs(2);
const TIMEOUT: Duration = Duration::from_secs(5);
const SPEAKER: &str = "@DEFAULT_AUDIO_SINK@";

/// What the page may ask for, as `{"switch": "caffeine", "to": "on"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "switch", content = "to", rename_all = "snake_case")]
pub enum Change {
    Caffeine(To),
    DoNotDisturb(To),
    NightLight(To),
    Mute(To),
    Volume(Percent),
    Power(Profile),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum To {
    On,
    Off,
}

/// At most 100: louder than that distorts, and nobody at the phone hears it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "u8")]
pub struct Percent(u8);

impl TryFrom<u8> for Percent {
    type Error = &'static str;

    fn try_from(percent: u8) -> Result<Self, Self::Error> {
        if percent <= 100 { Ok(Self(percent)) } else { Err("the volume goes up to 100") }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Profile {
    PowerSaver,
    Balanced,
    Performance,
}

impl Profile {
    const ALL: [Profile; 3] = [Profile::PowerSaver, Profile::Balanced, Profile::Performance];

    fn name(self) -> &'static str {
        match self {
            Profile::PowerSaver => "power-saver",
            Profile::Balanced => "balanced",
            Profile::Performance => "performance",
        }
    }
}

/// What each switch is at now; `None` for one that does not say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct State {
    caffeine: Option<bool>,
    do_not_disturb: Option<bool>,
    mute: Option<bool>,
    /// In percent.
    volume: Option<u32>,
    power: Option<Profile>,
}

/// The programs that hold the switches; tests give stand-ins.
pub struct Programs {
    pub noctalia: PathBuf,
    pub inhibit: PathBuf,
    pub wpctl: PathBuf,
    pub power: PathBuf,
}

impl Default for Programs {
    fn default() -> Self {
        Self {
            noctalia: "noctalia".into(),
            inhibit: "systemd-inhibit".into(),
            wpctl: "wpctl".into(),
            power: "powerprofilesctl".into(),
        }
    }
}

pub struct Switches {
    programs: Programs,
    last: Mutex<Option<(Instant, State)>>,
}

impl Switches {
    pub fn new(programs: Programs) -> Self {
        Self { programs, last: Mutex::default() }
    }

    pub fn state(&self) -> State {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, state)) = last.as_ref().filter(|(at, _)| at.elapsed() < KEEP) {
            return *state;
        }
        let state = self.read();
        *last = Some((Instant::now(), state));
        state
    }

    /// Each on a thread of its own, as each is a program to start.
    fn read(&self) -> State {
        let Programs { noctalia, inhibit, wpctl, power } = &self.programs;
        let ask = |program: &PathBuf, arguments: &[&str]| run(program, arguments).ok();
        thread::scope(|scope| {
            let inhibit = scope.spawn(|| ask(inhibit, &["--list", "--no-pager", "--json=short"]));
            let quiet = scope.spawn(|| ask(noctalia, &["msg", "notification-dnd-status"]));
            let power = scope.spawn(|| ask(power, &["get"]));
            let sound = ask(wpctl, &["get-volume", SPEAKER]).and_then(|text| sound(&text));
            let quiet = quiet.join().ok().flatten();
            let power = power.join().ok().flatten();
            State {
                caffeine: inhibit.join().ok().flatten().and_then(|list| caffeine(&list)),
                do_not_disturb: match quiet.as_deref().map(str::trim) {
                    Some("on") => Some(true),
                    Some("off") => Some(false),
                    _ => None,
                },
                mute: sound.map(|(_, mute)| mute),
                volume: sound.map(|(volume, _)| volume),
                power: power.and_then(|name| Profile::ALL.into_iter().find(|profile| profile.name() == name.trim())),
            }
        })
    }

    pub fn set(&self, change: Change) -> Result<(), String> {
        // Held to the end, so two taps are done one after the other.
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        *last = None;
        let Programs { noctalia, wpctl, .. } = &self.programs;
        let on_off = |to: To| if to == To::On { "on" } else { "off" };
        let one_zero = |to: To| if to == To::On { "1" } else { "0" };
        match change {
            Change::Caffeine(To::On) => run(noctalia, &["msg", "caffeine-enable"]),
            Change::Caffeine(To::Off) => run(noctalia, &["msg", "caffeine-disable"]),
            Change::DoNotDisturb(to) => run(noctalia, &["msg", "notification-dnd-set", on_off(to)]),
            Change::NightLight(to) => self.night_light(to == To::On),
            Change::Mute(to) => run(wpctl, &["set-mute", SPEAKER, one_zero(to)]),
            Change::Volume(Percent(percent)) => run(wpctl, &["set-volume", SPEAKER, &format!("{percent}%")]),
            Change::Power(profile) => run(noctalia, &["msg", "power-set", profile.name()]),
        }
        .map(drop)
    }

    /// Noctalia drops what the PC's key did only when the config changes. One
    /// that has the wanted value already, which the key may have overruled, is
    /// first set to the other.
    fn night_light(&self, on: bool) -> Result<String, String> {
        const FORCE: &str = "nightlight.force";
        let noctalia = &self.programs.noctalia;
        let set = |on: bool| run(noctalia, &["msg", "config-set", FORCE, if on { "true" } else { "false" }]);
        let now = run(noctalia, &["msg", "config-get", FORCE])?;
        if now.trim() == on.to_string() {
            set(!on)?;
        }
        set(on)
    }
}

/// What `program` printed, or why it did not do it.
fn run(program: &PathBuf, arguments: &[&str]) -> Result<String, String> {
    let name = program.file_name().unwrap_or_default().to_string_lossy();
    let mut command = Command::new(program);
    command.args(arguments);
    let Some(finished) = within(command, TIMEOUT)? else { return Err(format!("{name} did not answer.")) };
    // Noctalia says "error: …" when it refuses, whatever its exit code.
    let refusal = [&finished.said, &finished.printed].into_iter().find(|text| text.starts_with("error"));
    match refusal {
        None if finished.status.success() => Ok(finished.printed),
        _ => Err(format!("{name}: {}", refusal.unwrap_or(&finished.said).trim())),
    }
}

/// Caffeine is a lock on idling that Noctalia holds with logind.
fn caffeine(list: &str) -> Option<bool> {
    let list: Vec<Value> = serde_json::from_str(list).ok()?;
    let is = |lock: &Value, key: &str, value: &str| lock.get(key).and_then(Value::as_str) == Some(value);
    Some(list.iter().any(|lock| is(lock, "who", "noctalia") && is(lock, "why", "Caffeine")))
}

/// `Volume: 0.30`, with ` [MUTED]` after it.
fn sound(text: &str) -> Option<(u32, bool)> {
    let (volume, rest) = text.trim().strip_prefix("Volume: ").map(|text| text.split_once(' ').unwrap_or((text, "")))?;
    Some(((volume.parse::<f64>().ok()? * 100.0).round() as u32, rest.contains("MUTED")))
}

#[cfg(test)]
pub mod tests {
    use std::fs;
    use std::path::Path;

    use fake_server::script;

    use super::*;

    /// Switches whose programs write down what they are asked in `folder`/log.
    pub fn switches(folder: &Path) -> Switches {
        let log = format!("echo \"$(basename \"$0\") $*\" >> '{}/log'\n", folder.display());
        let noctalia = format!(
            "{log}case \"$2\" in notification-dnd-status) echo on;; config-get) echo false;; *) echo ok;; esac"
        );
        let inhibit = r#"echo '[{"who":"UPower","what":"sleep","why":"Pause","mode":"delay"},{"who":"noctalia","what":"idle","why":"Caffeine","mode":"block"}]'"#;
        Switches::new(Programs {
            noctalia: script(folder, "noctalia", &noctalia),
            inhibit: script(folder, "systemd-inhibit", inhibit),
            wpctl: script(folder, "wpctl", &format!("{log}echo 'Volume: 0.30 [MUTED]'")),
            power: script(folder, "powerprofilesctl", "echo balanced"),
        })
    }

    pub fn log(folder: &Path) -> Vec<String> {
        fs::read_to_string(folder.join("log")).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    fn change(json: &str) -> Result<Change, String> {
        serde_json::from_str(json).map_err(|error| error.to_string())
    }

    #[test]
    fn only_a_listed_switch_can_be_set() {
        assert_eq!(change(r#"{"switch": "caffeine", "to": "on"}"#), Ok(Change::Caffeine(To::On)));
        assert_eq!(change(r#"{"switch": "volume", "to": 40}"#), Ok(Change::Volume(Percent(40))));
        assert_eq!(change(r#"{"switch": "power", "to": "power-saver"}"#), Ok(Change::Power(Profile::PowerSaver)));
        for other in [
            r#"{"switch": "wifi", "to": "off"}"#,
            r#"{"switch": "caffeine", "to": "toggle"}"#,
            r#"{"switch": "caffeine; reboot", "to": "on"}"#,
            r#"{"switch": "volume", "to": 101}"#,
            r#"{"switch": "volume", "to": "40%; reboot"}"#,
            r#"{"switch": "power", "to": "--help"}"#,
            r#"{"switch": "caffeine"}"#,
        ] {
            assert!(change(other).is_err(), "{other}");
        }
    }

    #[test]
    fn a_switch_is_set_and_never_toggled() {
        let folder = tempfile::tempdir().unwrap();
        let switches = switches(folder.path());
        for change in [
            Change::Caffeine(To::On),
            Change::Caffeine(To::Off),
            Change::DoNotDisturb(To::Off),
            Change::Mute(To::On),
            Change::Volume(Percent(40)),
            Change::Power(Profile::Performance),
        ] {
            switches.set(change).unwrap();
        }
        assert_eq!(
            log(folder.path()),
            [
                "noctalia msg caffeine-enable",
                "noctalia msg caffeine-disable",
                "noctalia msg notification-dnd-set off",
                "wpctl set-mute @DEFAULT_AUDIO_SINK@ 1",
                "wpctl set-volume @DEFAULT_AUDIO_SINK@ 40%",
                "noctalia msg power-set performance",
            ]
        );
    }

    #[test]
    fn night_light_overrules_the_pcs_own_key() {
        let folder = tempfile::tempdir().unwrap();
        let switches = switches(folder.path());
        // The stand-in's config says false.
        switches.set(Change::NightLight(To::On)).unwrap();
        switches.set(Change::NightLight(To::Off)).unwrap();
        let sets: Vec<String> = log(folder.path()).into_iter().filter(|line| line.contains("config-set")).collect();
        let set = |to: &str| format!("noctalia msg config-set nightlight.force {to}");
        assert_eq!(sets, [set("true"), set("true"), set("false")]);
    }

    #[test]
    fn each_switch_says_what_it_is_at() {
        let folder = tempfile::tempdir().unwrap();
        let state = switches(folder.path()).state();
        let expected = State {
            caffeine: Some(true),
            do_not_disturb: Some(true),
            mute: Some(true),
            volume: Some(30),
            power: Some(Profile::Balanced),
        };
        assert_eq!(state, expected);
        assert_eq!(caffeine("[]"), Some(false));
        assert_eq!(sound("Volume: 1.05\n"), Some((105, false)));
    }

    #[test]
    fn a_switch_this_pc_does_not_have_is_unknown_and_refusals_are_told() {
        let folder = tempfile::tempdir().unwrap();
        let missing = || folder.path().join("missing");
        let noctalia = script(folder.path(), "noctalia", "echo 'error: caffeine protocol unavailable'");
        let programs = Programs { noctalia, inhibit: missing(), wpctl: missing(), power: missing() };
        let switches = Switches::new(programs);
        assert_eq!(switches.state(), State::default());
        let refused = switches.set(Change::Caffeine(To::On)).unwrap_err();
        assert_eq!(refused, "noctalia: error: caffeine protocol unavailable");
        assert!(switches.set(Change::Mute(To::On)).is_err());
    }

    #[test]
    fn a_change_is_seen_at_the_next_look() {
        let folder = tempfile::tempdir().unwrap();
        let switches = switches(folder.path());
        assert_eq!(switches.state().volume, Some(30));
        script(folder.path(), "wpctl", "echo 'Volume: 0.40'");
        assert_eq!(switches.state().volume, Some(30), "kept a moment");
        switches.set(Change::Volume(Percent(40))).unwrap();
        assert_eq!((switches.state().volume, switches.state().mute), (Some(40), Some(false)));
    }
}
