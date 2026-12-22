//! The plan's limits as the header's two meters: how much of the 5-hour and
//! the weekly window is used, and when each resets. rAgents takes them from
//! Claude Code's status line and keeps them in its state file; none are there
//! until a session on a Pro, Max or Ultra plan has had a reply.

use chrono::{DateTime, TimeZone};
use serde::Deserialize;

/// One rate-limit window as Claude Code reports it.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Limit {
    /// From 0 to 100.
    pub used_percentage: f64,
    /// Unix seconds.
    pub resets_at: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub five_hour: Option<Limit>,
    pub seven_day: Option<Limit>,
}

/// How near its end a window is, by the bar's own steps (`claude.luau`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Calm,
    /// From 70%.
    High,
    /// From 90%.
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meter {
    pub name: &'static str,
    pub percent: u32,
    pub level: Level,
    /// When it resets, in local time: `3:40 PM`, or `Tue 3:40 PM` from a day away.
    pub resets: String,
}

/// The meters to show at `now`. A window that has reset is left out, as what
/// was read of it no longer holds; rAgents drops it too, but only while its
/// copy runs.
pub fn meters<Zone: TimeZone>(usage: &Usage, now: &DateTime<Zone>) -> Vec<Meter>
where
    Zone::Offset: std::fmt::Display,
{
    [("5h", usage.five_hour), ("Week", usage.seven_day)]
        .into_iter()
        .filter_map(|(name, limit)| {
            let limit = limit?;
            let resets = DateTime::from_timestamp(i64::try_from(limit.resets_at).ok()?, 0)?;
            let left = resets.signed_duration_since(now);
            if left.num_seconds() <= 0 {
                return None;
            }
            let format = if left.num_hours() < 24 { "%-I:%M %p" } else { "%a %-I:%M %p" };
            let percent = limit.used_percentage.round().clamp(0.0, 100.0) as u32;
            let level = match percent {
                90.. => Level::Full,
                70.. => Level::High,
                _ => Level::Calm,
            };
            Some(Meter {
                name,
                percent,
                level,
                resets: resets.with_timezone(&now.timezone()).format(format).to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    /// Thursday 1 January 1970, noon.
    const NOON: i64 = 12 * 3_600;
    const DAY: u64 = 86_400;

    fn shown(five_hour: Option<(f64, u64)>, seven_day: Option<(f64, u64)>) -> Vec<Meter> {
        let limit =
            |limit: Option<(f64, u64)>| limit.map(|(used_percentage, resets_at)| Limit { used_percentage, resets_at });
        let usage = Usage { five_hour: limit(five_hour), seven_day: limit(seven_day) };
        meters(&usage, &DateTime::<Utc>::from_timestamp(NOON, 0).unwrap())
    }

    #[test]
    fn a_reset_within_a_day_is_a_time_and_a_later_one_has_its_weekday() {
        let meters = shown(Some((3.6, NOON as u64 + 13_200)), Some((41.0, NOON as u64 + 4 * DAY)));
        let said: Vec<(&str, u32, &str)> =
            meters.iter().map(|meter| (meter.name, meter.percent, meter.resets.as_str())).collect();
        assert_eq!(said, [("5h", 4, "3:40 PM"), ("Week", 41, "Mon 12:00 PM")]);
    }

    #[test]
    fn a_window_that_has_reset_or_was_never_read_is_left_out() {
        assert_eq!(shown(None, None), []);
        let meters = shown(Some((99.0, NOON as u64)), Some((4.0, NOON as u64 + 60)));
        assert_eq!(meters.iter().map(|meter| meter.name).collect::<Vec<_>>(), ["Week"]);
    }

    #[test]
    fn the_levels_change_where_the_bars_colours_do() {
        let level = |percent| shown(Some((percent, NOON as u64 + 60)), None)[0].level;
        assert_eq!(
            [69.4, 69.5, 89.4, 89.5, 130.0].map(level),
            [Level::Calm, Level::High, Level::High, Level::Full, Level::Full]
        );
    }
}
