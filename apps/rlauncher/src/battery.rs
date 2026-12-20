//! The battery's state, for the power keyword: how full it is, whether it
//! charges, and how long until it is empty or full.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win32;

#[cfg(target_os = "linux")]
pub use linux::read;
#[cfg(windows)]
pub use win32::read;

use crate::item::Item;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Battery {
    /// The system's name for it, to tell two apart.
    pub name: String,
    pub percent: u8,
    pub state: State,
    /// Until empty while discharging, until full while charging; unknown
    /// while the system has not worked it out yet.
    pub minutes: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Charging,
    Discharging,
    Full,
    /// Plugged in, but held below full, as a charge limit does.
    NotCharging,
    Unknown,
}

/// A row for each battery; none for a PC without one. A laptop with two
/// names each.
pub fn items(batteries: &[Battery]) -> Vec<Item> {
    batteries
        .iter()
        .map(|battery| {
            let title = match batteries.len() {
                1 => format!("Battery {}%", battery.percent),
                _ => format!("Battery {} {}%", battery.name, battery.percent),
            };
            Item::status(&title, &describe(battery))
        })
        .collect()
}

fn describe(battery: &Battery) -> String {
    let time = battery.minutes.map(duration);
    match (battery.state, time) {
        (State::Discharging, Some(time)) => format!("On battery, {time} left"),
        (State::Discharging, None) => "On battery".to_owned(),
        (State::Charging, Some(time)) => format!("Charging, full in {time}"),
        (State::Charging, None) => "Charging".to_owned(),
        (State::Full, _) => "Full, plugged in".to_owned(),
        (State::NotCharging, _) => "Plugged in, not charging".to_owned(),
        (State::Unknown, _) => String::new(),
    }
}

/// `3 h 5 min`, `40 min`, or `2 h` on the hour.
fn duration(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::ItemKind;

    fn battery(state: State, minutes: Option<u32>) -> Battery {
        Battery { name: "BAT0".to_owned(), percent: 82, state, minutes }
    }

    #[test]
    fn a_battery_says_how_full_it_is_and_how_long_it_lasts() {
        let rows = items(&[battery(State::Discharging, Some(190))]);
        assert_eq!(rows[0].kind, ItemKind::Status);
        assert_eq!(rows[0].title, "Battery 82%");
        assert_eq!(rows[0].subtitle, "On battery, 3 h 10 min left");
        assert_eq!(describe(&battery(State::Charging, Some(40))), "Charging, full in 40 min");
        assert_eq!(describe(&battery(State::Charging, None)), "Charging");
        assert_eq!(describe(&battery(State::Discharging, Some(120))), "On battery, 2 h left");
        assert_eq!(describe(&battery(State::NotCharging, Some(5))), "Plugged in, not charging");
        assert_eq!(describe(&battery(State::Full, None)), "Full, plugged in");
    }

    #[test]
    fn two_batteries_are_told_apart_and_none_lists_nothing() {
        let second = Battery { name: "BAT1".to_owned(), percent: 40, ..battery(State::Full, None) };
        let rows = items(&[battery(State::Full, None), second]);
        assert_eq!(rows[1].title, "Battery BAT1 40%");
        assert!(items(&[]).is_empty());
    }
}
