//! On Linux: the palette Noctalia writes from rLauncher's template, else the
//! light or dark preference and accent in GNOME's settings, which Noctalia and
//! most desktops keep in step with their own.

use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use super::SystemTheme;
use crate::config::{Colours, Rgb};
use crate::{log, paths};

/// A broken palette file is reported once, not on every opening.
static REPORTED: AtomicBool = AtomicBool::new(false);

pub fn read() -> Option<SystemTheme> {
    let file = paths::system_colours_file();
    if let Ok(text) = fs::read_to_string(&file) {
        match palette(&text) {
            Ok(colours) => return Some(SystemTheme::Palette(colours)),
            Err(problem) if !REPORTED.swap(true, Ordering::Relaxed) => {
                log::warn(format!("{} is not a palette: {problem}", file.display()));
            }
            Err(_) => {}
        }
    }
    let light = match gnome_setting("color-scheme")?.as_str() {
        "prefer-light" => true,
        "prefer-dark" => false,
        // "default" leaves the choice to each program.
        _ => return None,
    };
    let accent = gnome_setting("accent-color").and_then(|name| named_accent(&name));
    Some(SystemTheme::Mode { light, accent })
}

fn palette(text: &str) -> Result<Colours, toml::de::Error> {
    toml::from_str(text)
}

/// One of `org.gnome.desktop.interface`'s settings, without its quotes;
/// `None` where there is no gsettings or no such key.
fn gnome_setting(key: &str) -> Option<String> {
    let output = Command::new("gsettings").args(["get", "org.gnome.desktop.interface", key]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout).ok()?;
    Some(value.trim().trim_matches('\'').to_owned())
}

/// GNOME names its accent rather than giving a colour; these are the colours
/// GNOME draws each name in.
fn named_accent(name: &str) -> Option<Rgb> {
    let colour = match name {
        "blue" => Rgb(0x35, 0x84, 0xe4),
        "teal" => Rgb(0x21, 0x90, 0xa4),
        "green" => Rgb(0x3a, 0x94, 0x4a),
        "yellow" => Rgb(0xc8, 0x88, 0x00),
        "orange" => Rgb(0xed, 0x5b, 0x00),
        "red" => Rgb(0xe6, 0x2d, 0x42),
        "pink" => Rgb(0xd5, 0x61, 0x99),
        "purple" => Rgb(0x91, 0x41, 0xac),
        "slate" => Rgb(0x6f, 0x83, 0x96),
        _ => return None,
    };
    Some(colour)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system_theme::LIGHT;

    #[test]
    fn the_template_noctalia_fills_in_reads_as_a_palette() {
        let template = include_str!("../../noctalia/rlauncher.toml");
        let mut filled = String::new();
        for line in template.lines() {
            // Each colour is a token such as {{colors.primary.default.hex}}.
            let line = match (line.find("{{"), line.find("}}")) {
                (Some(start), Some(end)) => format!("{}#123abc{}", &line[..start], &line[end + 2..]),
                _ => line.to_owned(),
            };
            filled.push_str(&line);
            filled.push('\n');
        }
        let colours = palette(&filled).unwrap();
        assert_eq!(colours.accent, Rgb(0x12, 0x3a, 0xbc));
        assert_eq!(colours.warning, Rgb(0x12, 0x3a, 0xbc));
    }

    #[test]
    fn a_palette_without_a_warning_colour_gets_the_usual_one() {
        let text = "background = \"#e1e2e7\"\nsurface = \"#c4c8da\"\nborder = \"#a8aecb\"\n\
                    text = \"#343b58\"\nmuted = \"#68709a\"\naccent = \"#2E7DE9\"\n";
        let colours = palette(text).unwrap();
        assert_eq!(colours.accent, LIGHT.accent, "capital hex digits read too");
        assert_eq!(colours.warning, Rgb(0xf7, 0x76, 0x8e));
    }

    #[test]
    fn a_palette_missing_a_colour_or_with_a_stray_key_is_refused() {
        assert!(palette("background = \"#000000\"").is_err());
        let text = "background = \"#000000\"\nsurface = \"#000000\"\nborder = \"#000000\"\ntext = \"#000000\"\n\
                    muted = \"#000000\"\naccent = \"#000000\"\nshadow = \"#000000\"\n";
        assert!(palette(text).is_err());
    }

    #[test]
    fn gnome_accent_names_are_colours_and_unknown_ones_are_not() {
        assert_eq!(named_accent("blue"), Some(Rgb(0x35, 0x84, 0xe4)));
        assert_eq!(named_accent("chartreuse"), None);
    }
}
