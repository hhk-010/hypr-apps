//! The colours every app here is drawn in, as `0xRRGGBB`, so a window drawn
//! with egui and one drawn with GPUI match. `bars` has them as egui colours.
//!
//! They follow the desktop: Noctalia writes its palette for rLauncher each time
//! it changes, and `refresh` reads that same file. Without it (no Noctalia, or
//! rLauncher not installed) they are Tokyo Night's.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

/// One of the palette's colours, which may change while the app runs, so it is
/// asked for each time something is drawn.
pub struct Colour(AtomicU32);

impl Colour {
    const fn new(rgb: u32) -> Colour {
        Colour(AtomicU32::new(rgb))
    }

    pub fn get(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }

    fn set(&self, rgb: u32) {
        self.0.store(rgb, Ordering::Relaxed);
    }
}

/// A colour that means something, such as green for "on": the same under every
/// palette, but darker on a light one, where the pale shade would not be read.
pub struct Fixed(pub u32);

impl Fixed {
    pub fn get(&self) -> u32 {
        if is_light(BACKGROUND.get()) { shade(self.0, 55) } else { self.0 }
    }
}

pub static BACKGROUND: Colour = Colour::new(TOKYO_NIGHT.background);
pub static BAR: Colour = Colour::new(TOKYO_NIGHT.bar);
pub static TEXT: Colour = Colour::new(TOKYO_NIGHT.text);
pub static MUTED: Colour = Colour::new(TOKYO_NIGHT.muted);
pub static PROBLEM: Colour = Colour::new(TOKYO_NIGHT.problem);
pub static SELECTED: Colour = Colour::new(TOKYO_NIGHT.selected);
pub static EDGE: Colour = Colour::new(TOKYO_NIGHT.selected);
pub static BORDER: Colour = Colour::new(TOKYO_NIGHT.border);
pub static ACCENT: Colour = Colour::new(TOKYO_NIGHT.accent);

#[derive(Debug, Clone, Copy, PartialEq)]
struct Palette {
    background: u32,
    bar: u32,
    text: u32,
    muted: u32,
    problem: u32,
    selected: u32,
    border: u32,
    accent: u32,
}

const TOKYO_NIGHT: Palette = Palette {
    background: 0x1a1b26,
    bar: 0x16161e,
    text: 0xc0caf5,
    muted: 0x737aa2,
    problem: 0xf7768e,
    selected: 0x292e42,
    border: 0x414868,
    accent: 0x7aa2f7,
};

/// When the palette in use was written; the outer `None` before the first look.
static SEEN: Mutex<Option<Option<SystemTime>>> = Mutex::new(None);

/// Takes the desktop's colours again if they changed. Called at the top of each
/// frame: all it costs then is a look at the file's date.
pub fn refresh() {
    let file = file();
    let written = fs::metadata(&file).and_then(|about| about.modified()).ok();
    let mut seen = SEEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if *seen == Some(written) {
        return;
    }
    let palette = match written {
        None => TOKYO_NIGHT,
        // A file caught half written is left for the next frame.
        Some(_) => match fs::read_to_string(&file).ok().as_deref().and_then(parse) {
            Some(palette) => palette,
            None => return,
        },
    };
    *seen = Some(written);
    BACKGROUND.set(palette.background);
    BAR.set(palette.bar);
    TEXT.set(palette.text);
    MUTED.set(palette.muted);
    PROBLEM.set(palette.problem);
    SELECTED.set(palette.selected);
    EDGE.set(palette.selected);
    BORDER.set(palette.border);
    ACCENT.set(palette.accent);
}

/// rLauncher's `system-colours.toml`, filled in from
/// `apps/rlauncher/noctalia/rlauncher.toml`.
fn file() -> PathBuf {
    settings::config_root().join("rLauncher").join("system-colours.toml")
}

/// The palette in the file's `name = "#rrggbb"` lines, or `None` if one is
/// missing.
fn parse(text: &str) -> Option<Palette> {
    let colour = |name: &str| {
        let value = text.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == name).then(|| value.trim().trim_matches('"'))
        })?;
        let digits = value.strip_prefix('#').filter(|digits| digits.len() == 6)?;
        u32::from_str_radix(digits, 16).ok()
    };
    let background = colour("background")?;
    Some(Palette {
        background,
        // A shade darker, as the bars stand out from the view: the file has no
        // colour for them.
        bar: shade(background, 85),
        text: colour("text")?,
        muted: colour("muted")?,
        problem: colour("warning")?,
        selected: colour("surface")?,
        border: colour("border")?,
        accent: colour("accent")?,
    })
}

/// The colour with `percent` of its light.
fn shade(rgb: u32, percent: u32) -> u32 {
    let part = |shift: u32| ((rgb >> shift & 0xff) * percent / 100) << shift;
    part(16) | part(8) | part(0)
}

/// Whether text on this background should be dark, by its perceived brightness.
fn is_light(rgb: u32) -> bool {
    299 * (rgb >> 16 & 0xff) + 587 * (rgb >> 8 & 0xff) + 114 * (rgb & 0xff) > 128_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_noctalia_fills_in_for_rlauncher_has_every_colour() {
        let template = include_str!("../../../apps/rlauncher/noctalia/rlauncher.toml");
        let filled: String = template
            .lines()
            .map(|line| match (line.find("{{"), line.find("}}")) {
                (Some(start), Some(end)) => format!("{}#646464{}\n", &line[..start], &line[end + 2..]),
                _ => format!("{line}\n"),
            })
            .collect();
        let palette = parse(&filled).unwrap();
        assert_eq!((palette.background, palette.accent, palette.bar), (0x646464, 0x646464, 0x555555));
    }

    #[test]
    fn a_file_missing_a_colour_or_with_half_of_one_is_not_a_palette() {
        assert_eq!(parse("background = \"#131313\""), None);
        assert_eq!(parse(""), None);
        let whole = "background = \"#131313\"\nsurface = \"#2A2A2A\"\nborder = \"#474747\"\ntext = \"#e2e2e2\"\n\
                     muted = \"#c6c6c6\"\naccent = \"#f7bd48\"\nwarning = \"#ffb4ab\"\n";
        assert_eq!(parse(whole).unwrap().selected, 0x2a2a2a);
        assert_eq!(parse(&whole.replace("#ffb4ab", "#ffb")), None);
    }

    #[test]
    fn tokyo_nights_own_bar_is_about_the_shade_worked_out_for_others() {
        assert_eq!(shade(0x1a1b26, 85), 0x161620);
    }

    #[test]
    fn a_light_background_is_told_from_a_dark_one() {
        assert!(is_light(0xfdf8f0));
        assert!(!is_light(0x131313));
        assert!(!is_light(TOKYO_NIGHT.background));
        assert_eq!(Fixed(0x9ece6a).get(), 0x9ece6a, "as it is on the dark default");
    }
}
