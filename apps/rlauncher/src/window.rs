//! The launcher window's dealings with the system that shows it: where it
//! goes, how it hides, and pasting into the window it was opened from.
//! Windows moves and hides the window itself; on Hyprland the compositor
//! does, asked through its socket.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win32;

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(windows)]
pub use win32::*;

/// The name the window is known by: its Wayland app id, which Hyprland's
/// window rules match as its class.
pub const APP_ID: &str = "rLauncher";

/// What the window should measure, in egui points, and how many pixels a
/// point is on the monitor it is on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub width: f32,
    /// How tall it is now.
    pub height: f32,
    /// How tall the search bar is, and the most the whole window grows to.
    pub bar: f32,
    pub full: f32,
    pub pixels_per_point: f32,
}

/// A monitor's usable area, without the bars along its edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// The window's two heights, in the units the system places windows in: its
/// search bar, which sits on top, and the tallest the whole window gets.
#[derive(Debug, Clone, Copy)]
pub struct Heights {
    pub bar: i32,
    pub full: i32,
}

/// How far down the screen the middle of the search bar sits, as Raycast
/// places its own bar (measured from a 2160-pixel screen: 900 down).
const BAR_CENTRE_NUMERATOR: i32 = 5;
const BAR_CENTRE_DENOMINATOR: i32 = 12;

/// Top-left corner that puts the bar's middle 5/12 of the way down `area`. On
/// a screen too short for the window at its full height below that, it moves
/// up just enough to fit.
pub fn placement(area: Area, width: i32, heights: Heights) -> (i32, i32) {
    let x = area.left + (area.right - area.left - width).max(0) / 2;
    let bar_centre = (area.bottom - area.top) * BAR_CENTRE_NUMERATOR / BAR_CENTRE_DENOMINATOR;
    let raycast_top = area.top + bar_centre - heights.bar / 2;
    let y = raycast_top.min(area.bottom - heights.full).max(area.top);
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> Area {
        Area { left, top, right, bottom }
    }

    const HEIGHTS: Heights = Heights { bar: 56, full: 480 };

    #[test]
    fn the_search_bar_sits_where_raycast_puts_its_bar() {
        // Raycast's bar on a 4K screen at 200%: 110 pixels tall, 845 down.
        let (_, y) = placement(area(0, 0, 3840, 2160), 760, Heights { bar: 112, full: 960 });
        assert_eq!(y, 844);
        assert_eq!(y + 112 / 2, 900);
    }

    #[test]
    fn the_search_bar_is_centred_across() {
        assert_eq!(placement(area(0, 0, 1920, 1080), 760, HEIGHTS), (580, 422));
    }

    #[test]
    fn placement_follows_a_monitor_that_does_not_start_at_zero() {
        assert_eq!(placement(area(-1920, 100, 0, 1180), 760, HEIGHTS), (-1340, 522));
    }

    #[test]
    fn on_a_short_screen_the_window_moves_up_until_it_fits() {
        assert_eq!(placement(area(0, 0, 1366, 600), 760, HEIGHTS), (303, 120));
    }

    #[test]
    fn a_window_larger_than_the_screen_starts_at_its_corner() {
        assert_eq!(placement(area(0, 0, 640, 400), 760, HEIGHTS), (0, 0));
    }
}
