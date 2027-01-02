//! Movement inside the window: the highlight gliding between rows and the
//! results fading in. Short and without a bounce, as the window changes on
//! every key. How long it takes is egui's `animation_time`, which
//! [`super::theme::set_animations`] sets; at 0 everything is where it is going
//! at once. Nothing waits for it: keys act on the row that is selected, not
//! on where the highlight is drawn.

use eframe::egui::Rangef;
use eframe::egui::emath::inverse_lerp;

/// The control points of the curve, a fast start and a soft landing. It is
/// `quick` in the dotfiles' Hyprland config, so the two feel alike.
const CURVE: [(f32, f32); 2] = [(0.15, 0.0), (0.1, 1.0)];
/// Halvings when looking for a place on the curve; enough for a pixel.
const CURVE_STEPS: usize = 16;

/// How far along a movement is, from 0 to 1, when `share` of its time is over.
pub fn eased(share: f32) -> f32 {
    if share <= 0.0 || share >= 1.0 {
        return share.clamp(0.0, 1.0);
    }
    let along = |first: f32, second: f32, t: f32| {
        let left = 1.0 - t;
        3.0 * left * left * t * first + 3.0 * left * t * t * second + t * t * t
    };
    // The curve gives time and place for a t; find the t of this time.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..CURVE_STEPS {
        let middle = (low + high) / 2.0;
        if along(CURVE[0].0, CURVE[1].0, middle) < share { low = middle } else { high = middle }
    }
    along(CURVE[0].1, CURVE[1].1, (low + high) / 2.0)
}

/// How far along a movement that began at `started` is at `now`, both in
/// seconds.
pub fn progress(started: f64, now: f64, seconds: f32) -> f32 {
    let share = inverse_lerp(started..=started + f64::from(seconds), now);
    // With no time to take there is nothing between the start and the end.
    eased(share.map_or(1.0, |share| share as f32))
}

/// The top and bottom of the selected row's highlight, on its way from the
/// row selected before.
#[derive(Debug, Default)]
pub struct Glide {
    way: Option<Way>,
}

#[derive(Debug, Clone, Copy)]
struct Way {
    from: Rangef,
    to: Rangef,
    started: f64,
}

impl Glide {
    /// Where to draw the highlight now that it belongs at `to`. A new target
    /// is left for from wherever the highlight is. With `jump`, or further
    /// than `reach`, it is there at once.
    pub fn towards(&mut self, to: Rangef, jump: bool, reach: f32, now: f64, seconds: f32) -> Rangef {
        let arrived = Way { from: to, to, started: now };
        let way = match self.way {
            Some(way) if !jump && way.to == to => way,
            Some(way) if !jump && (way.to.min - to.min).abs() <= reach => {
                Way { from: way.at(now, seconds), to, started: now }
            }
            _ => arrived,
        };
        self.way = Some(way);
        way.at(now, seconds)
    }
}

impl Way {
    fn at(&self, now: f64, seconds: f32) -> Rangef {
        let along = progress(self.started, now, seconds);
        if along >= 1.0 {
            return self.to;
        }
        let between = |from: f32, to: f32| from + (to - from) * along;
        Rangef::new(between(self.from.min, self.to.min), between(self.from.max, self.to.max))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECONDS: f32 = 0.1;
    const REACH: f32 = 400.0;

    fn row(index: usize) -> Rangef {
        let top = index as f32 * 40.0;
        Rangef::new(top, top + 40.0)
    }

    #[test]
    fn the_curve_starts_fast_lands_softly_and_never_overshoots() {
        assert_eq!((eased(0.0), eased(1.0), eased(-1.0), eased(2.0)), (0.0, 1.0, 0.0, 1.0));
        assert!(eased(0.5) > 0.85, "{}", eased(0.5));
        let places: Vec<f32> = (0..=100).map(|share| eased(share as f32 / 100.0)).collect();
        assert!(places.windows(2).all(|pair| pair[0] <= pair[1] + 1e-4), "{places:?}");
        assert!(places.iter().all(|place| (0.0..=1.0).contains(place)));
    }

    #[test]
    fn the_highlight_glides_to_the_next_row_and_arrives_in_time() {
        let mut glide = Glide::default();
        assert_eq!(glide.towards(row(0), false, REACH, 1.0, SECONDS), row(0), "the first row is not glided to");
        assert_eq!(glide.towards(row(1), false, REACH, 2.0, SECONDS), row(0));
        let halfway = glide.towards(row(1), false, REACH, 2.05, SECONDS);
        assert!(halfway.min > 0.0 && halfway.min < 40.0, "{halfway:?}");
        assert_eq!(glide.towards(row(1), false, REACH, 2.2, SECONDS), row(1));
    }

    #[test]
    fn a_key_pressed_on_the_way_goes_on_from_where_the_highlight_is() {
        let mut glide = Glide::default();
        glide.towards(row(0), false, REACH, 1.0, SECONDS);
        glide.towards(row(1), false, REACH, 2.0, SECONDS);
        let on_the_way = glide.towards(row(1), false, REACH, 2.03, SECONDS);
        assert_eq!(glide.towards(row(2), false, REACH, 2.03, SECONDS), on_the_way);
    }

    #[test]
    fn a_new_search_a_far_row_and_animations_off_jump() {
        let mut glide = Glide::default();
        glide.towards(row(5), false, REACH, 1.0, SECONDS);
        assert_eq!(glide.towards(row(0), true, REACH, 2.0, SECONDS), row(0), "a new search");
        assert_eq!(glide.towards(row(50), false, REACH, 3.0, SECONDS), row(50), "out of reach");
        assert_eq!(glide.towards(row(49), false, REACH, 4.0, 0.0), row(49), "animations off");
    }
}
