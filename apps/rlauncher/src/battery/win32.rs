//! The battery as Windows sums it up: one, however many the PC has.

use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use super::{Battery, State};

/// `BatteryFlag` bits.
const CHARGING: u8 = 8;
const NO_BATTERY: u8 = 128;
const UNKNOWN_STATUS: u8 = 255;
/// `BatteryLifePercent` and `BatteryLifeTime` when Windows does not know.
const UNKNOWN_PERCENT: u8 = 255;
const UNKNOWN_TIME: u32 = u32::MAX;
/// `ACLineStatus`.
const ON_BATTERY: u8 = 0;
const PLUGGED_IN: u8 = 1;
const SECONDS_PER_MINUTE: u32 = 60;

pub fn read() -> Vec<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return Vec::new();
    }
    battery(&status).into_iter().collect()
}

fn battery(status: &SYSTEM_POWER_STATUS) -> Option<Battery> {
    let no_battery = status.BatteryFlag == UNKNOWN_STATUS || status.BatteryFlag & NO_BATTERY != 0;
    if no_battery || status.BatteryLifePercent == UNKNOWN_PERCENT {
        return None;
    }
    let percent = status.BatteryLifePercent.min(100);
    let state = match (status.ACLineStatus, status.BatteryFlag & CHARGING != 0) {
        (_, true) => State::Charging,
        (PLUGGED_IN, false) if percent == 100 => State::Full,
        (PLUGGED_IN, false) => State::NotCharging,
        (ON_BATTERY, false) => State::Discharging,
        _ => State::Unknown,
    };
    // Windows only knows the time left on battery, not the time to full.
    let minutes = (state == State::Discharging && status.BatteryLifeTime != UNKNOWN_TIME)
        .then_some(status.BatteryLifeTime / SECONDS_PER_MINUTE);
    Some(Battery { name: "Battery".to_owned(), percent, state, minutes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_has_no_battery() {
        let status = SYSTEM_POWER_STATUS { ACLineStatus: 1, BatteryFlag: NO_BATTERY, ..Default::default() };
        assert_eq!(battery(&status), None);
    }

    #[test]
    fn on_battery_windows_says_how_long_is_left() {
        let status = SYSTEM_POWER_STATUS {
            ACLineStatus: 0,
            BatteryFlag: 1,
            BatteryLifePercent: 64,
            BatteryLifeTime: 7200,
            ..Default::default()
        };
        let battery = battery(&status).unwrap();
        assert_eq!((battery.percent, battery.state, battery.minutes), (64, State::Discharging, Some(120)));
    }

    #[test]
    fn plugged_in_it_charges_or_is_full() {
        let charging = SYSTEM_POWER_STATUS {
            ACLineStatus: 1,
            BatteryFlag: CHARGING,
            BatteryLifePercent: 70,
            ..Default::default()
        };
        assert_eq!(battery(&charging).unwrap().state, State::Charging);
        let full = SYSTEM_POWER_STATUS { ACLineStatus: 1, BatteryLifePercent: 100, ..Default::default() };
        assert_eq!(battery(&full).unwrap().state, State::Full);
    }
}
