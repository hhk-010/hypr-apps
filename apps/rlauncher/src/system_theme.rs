//! The system's colours, so rLauncher looks like the rest of the desktop and
//! follows it from light to dark. Each system says less or more: Windows and a
//! plain Linux desktop name light or dark and an accent, while Noctalia writes
//! its whole palette for rLauncher through a template.

use crate::config::{Colours, Rgb, ThemeConfig};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win32;

#[cfg(target_os = "linux")]
pub use linux::read;
#[cfg(windows)]
pub use win32::read;

#[derive(Debug, Clone, PartialEq)]
pub enum SystemTheme {
    /// Every colour, from a shell that themes its apps. Windows has none.
    #[cfg_attr(windows, allow(dead_code))]
    Palette(Colours),
    /// Only light or dark, and the accent if the system has one.
    Mode { light: bool, accent: Option<Rgb> },
}

/// The light look, for a system set to light: the day twin of the default
/// dark colours.
pub const LIGHT: Colours = Colours {
    background: Rgb(0xe1, 0xe2, 0xe7),
    surface: Rgb(0xc4, 0xc8, 0xda),
    border: Rgb(0xa8, 0xae, 0xcb),
    text: Rgb(0x34, 0x3b, 0x58),
    muted: Rgb(0x68, 0x70, 0x9a),
    accent: Rgb(0x2e, 0x7d, 0xe9),
    warning: Rgb(0xc6, 0x43, 0x43),
};

/// The colours to draw with: the system's when the config follows it and
/// the system says something, else the config's own.
pub fn colours(config: &ThemeConfig, system: Option<&SystemTheme>) -> Colours {
    let own = config.colours();
    if !config.follow_system {
        return own;
    }
    match system {
        None => own,
        Some(SystemTheme::Palette(palette)) => *palette,
        Some(SystemTheme::Mode { light, accent }) => {
            let base = if *light { LIGHT } else { own };
            Colours { accent: accent.unwrap_or(base.accent), ..base }
        }
    }
}

/// Whether text on `background` should be dark, by its perceived brightness.
pub fn is_light(background: Rgb) -> bool {
    let Rgb(red, green, blue) = background;
    299 * u32::from(red) + 587 * u32::from(green) + 114 * u32::from(blue) > 128_000
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette() -> Colours {
        Colours { background: Rgb(1, 2, 3), ..LIGHT }
    }

    #[test]
    fn a_palette_from_the_system_replaces_every_colour() {
        let config = ThemeConfig::default();
        assert_eq!(colours(&config, Some(&SystemTheme::Palette(palette()))), palette());
    }

    #[test]
    fn a_light_system_gets_the_light_look_with_its_accent() {
        let config = ThemeConfig::default();
        let light = colours(&config, Some(&SystemTheme::Mode { light: true, accent: Some(Rgb(9, 9, 9)) }));
        assert_eq!(light, Colours { accent: Rgb(9, 9, 9), ..LIGHT });
        let light = colours(&config, Some(&SystemTheme::Mode { light: true, accent: None }));
        assert_eq!(light, LIGHT);
    }

    #[test]
    fn a_dark_system_keeps_the_configs_own_colours_with_its_accent() {
        let config = ThemeConfig::default();
        let dark = colours(&config, Some(&SystemTheme::Mode { light: false, accent: Some(Rgb(9, 9, 9)) }));
        assert_eq!(dark, Colours { accent: Rgb(9, 9, 9), ..config.colours() });
    }

    #[test]
    fn the_configs_colours_win_when_it_does_not_follow_the_system_or_the_system_is_silent() {
        let config = ThemeConfig { follow_system: false, ..ThemeConfig::default() };
        assert_eq!(colours(&config, Some(&SystemTheme::Palette(palette()))), config.colours());
        let config = ThemeConfig::default();
        assert_eq!(colours(&config, None), config.colours());
    }

    #[test]
    fn backgrounds_are_told_light_or_dark() {
        assert!(is_light(LIGHT.background));
        assert!(!is_light(ThemeConfig::default().background));
        assert!(is_light(Rgb(255, 255, 255)) && !is_light(Rgb(0, 0, 0)));
    }
}
