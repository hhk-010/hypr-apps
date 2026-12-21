//! The monitor a wallpaper is cropped for: the focused one, in real pixels,
//! as Hyprland reports it. Its name is the connector Noctalia sets the
//! wallpaper on, so the crop and the monitor it lands on cannot disagree.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    /// The connector, such as `DP-1`.
    pub name: String,
    pub width: u32,
    pub height: u32,
}

/// The monitors Hyprland knows, the focused one first.
pub fn of_hyprland(monitors: &Value) -> Vec<Monitor> {
    let mut found: Vec<(bool, Monitor)> = monitors
        .as_array()
        .into_iter()
        .flatten()
        .filter(|monitor| monitor["disabled"].as_bool() != Some(true))
        .filter_map(|monitor| {
            let name = monitor["name"].as_str().filter(|name| !name.is_empty())?.to_owned();
            let (width, height) = (monitor["width"].as_u64()? as u32, monitor["height"].as_u64()? as u32);
            if width == 0 || height == 0 {
                return None;
            }
            // Hyprland gives the mode's size; a monitor turned a quarter shows it the other way up.
            let turned = monitor["transform"].as_u64().unwrap_or(0) % 2 == 1;
            let (width, height) = if turned { (height, width) } else { (width, height) };
            Some((monitor["focused"].as_bool() == Some(true), Monitor { name, width, height }))
        })
        .collect();
    // A stable sort keeps Hyprland's order among the rest.
    found.sort_by_key(|(focused, _)| !focused);
    found.into_iter().map(|(_, monitor)| monitor).collect()
}

/// The running Hyprland's monitors, the focused one first.
pub fn read() -> Result<Vec<Monitor>, String> {
    let hyprland = hyprland::Hyprland::connect().map_err(|error| error.to_string())?;
    let monitors = hyprland.json("monitors").map_err(|error| format!("Hyprland's monitors: {error}"))?;
    let monitors = of_hyprland(&monitors);
    if monitors.is_empty() { Err("Hyprland reports no monitor".to_owned()) } else { Ok(monitors) }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_focused_monitor_comes_first_in_real_pixels() {
        let monitors = json!([
            { "name": "eDP-1", "width": 2880, "height": 1800, "transform": 0, "focused": false },
            { "name": "DP-1", "width": 1440, "height": 2560, "transform": 1, "focused": true },
            { "name": "HDMI-A-1", "width": 1920, "height": 1080, "disabled": true, "focused": false },
        ]);
        assert_eq!(
            of_hyprland(&monitors),
            [
                Monitor { name: "DP-1".to_owned(), width: 2560, height: 1440 },
                Monitor { name: "eDP-1".to_owned(), width: 2880, height: 1800 },
            ]
        );
    }

    #[test]
    fn with_none_focused_hyprlands_order_stands() {
        let monitors = json!([
            { "name": "A", "width": 10, "height": 10 },
            { "name": "B", "width": 20, "height": 20 },
            { "name": "", "width": 20, "height": 20 },
        ]);
        let names: Vec<String> = of_hyprland(&monitors).into_iter().map(|monitor| monitor.name).collect();
        assert_eq!(names, ["A", "B"]);
    }
}
