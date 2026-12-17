//! Colours, sizes and fonts of the window.

use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use eframe::egui::{self, Color32, FontData, FontFamily, FontId};
use eframe::epaint::text::{FontInsert, FontPriority, InsertFontFamily};

use crate::config::{Colours, Rgb};
use crate::system_theme;

pub const SEARCH_BAR_HEIGHT: f32 = 56.0;
pub const FOOTER_HEIGHT: f32 = 38.0;
pub const ROW_HEIGHT: f32 = 40.0;
/// The calculator's row is taller: the calculation sits above its result.
pub const ANSWER_ROW_HEIGHT: f32 = 62.0;
pub const SIDE_PADDING: f32 = 16.0;
pub const ICON_SIZE: f32 = 24.0;
pub const CORNER_RADIUS: u8 = 8;
pub const KEY_CORNER_RADIUS: u8 = 5;
/// Between two key caps in a row of them.
pub const KEY_GAP: f32 = 4.0;
/// How much of the full colour a hovered row's highlight gets.
const HOVER_STRENGTH: f32 = 0.45;
/// Dividing lines are the border colour, held back so they do not cut the
/// window into boxes.
const DIVIDER_STRENGTH: f32 = 0.55;

/// The system font, so text looks like the rest of the desktop, and its
/// semibold weight, for the few things that should stand out: the
/// calculator's result, the active view's name and the key caps. On Windows
/// these are font files; on Linux, fontconfig patterns for the font the
/// desktop uses.
#[cfg(windows)]
const UI_FONT: &str = "segoeui.ttf";
#[cfg(windows)]
const STRONG_FONT: &str = "seguisb.ttf";
#[cfg(target_os = "linux")]
const UI_FONT: &str = "sans-serif";
#[cfg(target_os = "linux")]
const STRONG_FONT: &str = "sans-serif:weight=semibold";
const STRONG_FAMILY: &str = "strong";
/// Set once the semibold font is loaded; until then strong text is regular.
static STRONG_FONT_LOADED: OnceLock<()> = OnceLock::new();

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub background: Color32,
    pub surface: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub divider: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub warning: Color32,
    /// Whether the background is light, for egui's own widgets.
    pub light: bool,
}

impl From<&Colours> for Theme {
    fn from(colours: &Colours) -> Self {
        let (surface, border) = (colour(colours.surface), colour(colours.border));
        Self {
            background: colour(colours.background),
            surface,
            hover: surface.gamma_multiply(HOVER_STRENGTH),
            border,
            divider: border.gamma_multiply(DIVIDER_STRENGTH),
            text: colour(colours.text),
            muted: colour(colours.muted),
            accent: colour(colours.accent),
            warning: colour(colours.warning),
            light: system_theme::is_light(colours.background),
        }
    }
}

fn colour(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

impl Theme {
    pub fn query_font() -> FontId {
        FontId::proportional(20.0)
    }

    pub fn title_font() -> FontId {
        FontId::proportional(14.5)
    }

    /// The same size as detail text, in the heavier weight.
    pub fn strong_detail_font() -> FontId {
        FontId::new(12.5, strong_family())
    }

    pub fn answer_font() -> FontId {
        FontId::new(22.0, strong_family())
    }

    pub fn key_font() -> FontId {
        FontId::new(11.5, strong_family())
    }

    pub fn detail_font() -> FontId {
        FontId::proportional(12.5)
    }

    pub fn code_font() -> FontId {
        FontId::monospace(12.5)
    }

    /// Makes egui's own widgets, such as the text cursor and scroll bars,
    /// follow the theme.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = if self.light { egui::Visuals::light() } else { egui::Visuals::dark() };
        visuals.panel_fill = self.background;
        visuals.window_fill = self.background;
        visuals.extreme_bg_color = self.background;
        visuals.override_text_color = Some(self.text);
        // The query box draws its placeholder in the weak colour.
        visuals.weak_text_color = Some(self.muted);
        visuals.selection.bg_fill = self.accent.gamma_multiply(0.4);
        visuals.selection.stroke.color = self.text;
        visuals.text_cursor.stroke.color = self.accent;
        // egui keeps one set of visuals for a light system theme and one for a
        // dark one; the window looks the same under both.
        ctx.set_visuals_of(egui::Theme::Light, visuals.clone());
        ctx.set_visuals_of(egui::Theme::Dark, visuals);
    }
}

/// Puts the system's UI font first, and its semibold weight in a family of
/// its own. egui's built-in fonts stay as the fallback when a file is
/// missing.
pub fn install_fonts(ctx: &egui::Context) {
    install_font(ctx, UI_FONT, FontFamily::Proportional);
    if install_font(ctx, STRONG_FONT, FontFamily::Name(STRONG_FAMILY.into())) {
        let _ = STRONG_FONT_LOADED.set(());
    }
}

/// True when the font file was found and handed to egui.
fn install_font(ctx: &egui::Context, font: &str, family: FontFamily) -> bool {
    let Some(bytes) = font_file(font).and_then(|file| fs::read(file).ok()) else {
        return false;
    };
    let first_choice = InsertFontFamily { family, priority: FontPriority::Highest };
    ctx.add_font(FontInsert::new(font, FontData::from_owned(bytes), vec![first_choice]));
    true
}

/// A family egui has not been given cannot be drawn with, so strong text
/// falls back to the regular family until its font is loaded.
fn strong_family() -> FontFamily {
    match STRONG_FONT_LOADED.get() {
        Some(()) => FontFamily::Name(STRONG_FAMILY.into()),
        None => FontFamily::Proportional,
    }
}

#[cfg(windows)]
fn font_file(file: &str) -> Option<PathBuf> {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
    Some(PathBuf::from(windows).join("Fonts").join(file))
}

/// The file fontconfig picks for `pattern`, as every other program gets it.
#[cfg(target_os = "linux")]
fn font_file(pattern: &str) -> Option<PathBuf> {
    let output = std::process::Command::new("fc-match").args(["--format=%{file}", pattern]).output().ok()?;
    let file = String::from_utf8(output.stdout).ok()?;
    Some(PathBuf::from(file.trim())).filter(|file| output.status.success() && file.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_takes_its_colours_from_the_config() {
        let theme = Theme::from(&crate::config::ThemeConfig::default().colours());
        assert_eq!(theme.background, Color32::from_rgb(0x1a, 0x1b, 0x26));
        assert_eq!(theme.accent, Color32::from_rgb(0x7a, 0xa2, 0xf7));
        assert_ne!(theme.hover, theme.surface);
        assert_ne!(theme.divider, theme.border);
        assert!(!theme.light);
        assert!(Theme::from(&system_theme::LIGHT).light);
    }

    #[cfg(windows)]
    #[test]
    fn the_windows_fonts_are_where_they_are_expected() {
        assert!(font_file(UI_FONT).unwrap().is_file());
        assert!(font_file(STRONG_FONT).unwrap().is_file());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn fontconfig_names_a_font_file_when_it_is_installed() {
        if std::process::Command::new("fc-match").arg("--version").output().is_err() {
            return;
        }
        assert!(font_file(UI_FONT).is_some());
        assert!(font_file("sans-serif:rlauncher-no-such-property=").is_none_or(|file| file.is_file()));
    }

    #[test]
    fn strong_text_is_regular_until_its_font_is_loaded() {
        assert_eq!(Theme::key_font().family, strong_family());
        if STRONG_FONT_LOADED.get().is_none() {
            assert_eq!(strong_family(), FontFamily::Proportional);
        }
    }
}
