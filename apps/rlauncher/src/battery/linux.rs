//! Batteries as the kernel lists them under `/sys/class/power_supply`.

use std::fs;
use std::path::Path;

use super::{Battery, State};

const POWER_SUPPLIES: &str = "/sys/class/power_supply";
const MINUTES_PER_HOUR: f64 = 60.0;

pub fn read() -> Vec<Battery> {
    read_from(Path::new(POWER_SUPPLIES))
}

/// The laptop's own batteries, by name. A mouse or headset reports a
/// battery here too, but with the scope `Device`.
fn read_from(folder: &Path) -> Vec<Battery> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut batteries: Vec<Battery> = entries
        .flatten()
        .filter_map(|entry| {
            let supply = entry.path();
            let value = |name: &str| fs::read_to_string(supply.join(name)).ok().map(|text| text.trim().to_owned());
            if value("type").as_deref() != Some("Battery") || value("scope").as_deref() == Some("Device") {
                return None;
            }
            let percent = value("capacity")?.parse::<u8>().ok()?.min(100);
            let state = match value("status").as_deref() {
                Some("Charging") => State::Charging,
                Some("Discharging") => State::Discharging,
                Some("Full") => State::Full,
                Some("Not charging") => State::NotCharging,
                _ => State::Unknown,
            };
            let number = |name: &str| value(name).and_then(|text| text.parse::<f64>().ok());
            let minutes = minutes(state, &number);
            Some(Battery { name: entry.file_name().to_string_lossy().into_owned(), percent, state, minutes })
        })
        .collect();
    batteries.sort_by(|left, right| left.name.cmp(&right.name));
    batteries
}

/// The kernel gives energy and power (µWh, µW), or charge and current
/// (µAh, µA); either pair divides into hours. A rate of nothing means the
/// time is not known yet.
fn minutes(state: State, number: &impl Fn(&str) -> Option<f64>) -> Option<u32> {
    let (now, full, rate) = match number("power_now") {
        Some(power) => (number("energy_now")?, number("energy_full")?, power),
        None => (number("charge_now")?, number("charge_full")?, number("current_now")?),
    };
    let rate = rate.abs();
    if rate == 0.0 {
        return None;
    }
    let hours = match state {
        State::Discharging => now / rate,
        State::Charging => (full - now).max(0.0) / rate,
        State::Full | State::NotCharging | State::Unknown => return None,
    };
    Some((hours * MINUTES_PER_HOUR).round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supply(folder: &Path, name: &str, values: &[(&str, &str)]) {
        let supply = folder.join(name);
        fs::create_dir_all(&supply).unwrap();
        for (file, value) in values {
            fs::write(supply.join(file), format!("{value}\n")).unwrap();
        }
    }

    #[test]
    fn a_discharging_battery_lasts_its_energy_over_its_power() {
        let folder = tempfile::tempdir().unwrap();
        let values = [
            ("type", "Battery"),
            ("capacity", "82"),
            ("status", "Discharging"),
            ("energy_now", "38000000"),
            ("energy_full", "46000000"),
            ("power_now", "12000000"),
        ];
        supply(folder.path(), "BAT0", &values);
        supply(folder.path(), "AC", &[("type", "Mains"), ("online", "0")]);
        let batteries = read_from(folder.path());
        assert_eq!(
            batteries,
            [Battery { name: "BAT0".to_owned(), percent: 82, state: State::Discharging, minutes: Some(190) }]
        );
    }

    #[test]
    fn a_charging_battery_is_full_once_the_missing_charge_is_in() {
        let folder = tempfile::tempdir().unwrap();
        let values = [
            ("type", "Battery"),
            ("capacity", "50"),
            ("status", "Charging"),
            ("charge_now", "2000000"),
            ("charge_full", "4000000"),
            ("current_now", "-3000000"),
        ];
        supply(folder.path(), "BAT1", &values);
        assert_eq!(read_from(folder.path())[0].minutes, Some(40));
    }

    #[test]
    fn a_mouse_is_no_battery_and_a_missing_rate_leaves_the_time_unknown() {
        let folder = tempfile::tempdir().unwrap();
        let mouse = [("type", "Battery"), ("scope", "Device"), ("capacity", "20"), ("status", "Discharging")];
        supply(folder.path(), "hidpp_battery_0", &mouse);
        let values = [("type", "Battery"), ("capacity", "100"), ("status", "Full"), ("power_now", "0")];
        supply(folder.path(), "BAT0", &values);
        let batteries = read_from(folder.path());
        assert_eq!(batteries.len(), 1);
        assert_eq!((batteries[0].state, batteries[0].minutes), (State::Full, None));
        assert!(read_from(&folder.path().join("missing")).is_empty());
    }
}
