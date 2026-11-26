//! Colours, sizes and fonts of the window.

use std::env;
use std::fs;
use std::path::PathBuf;

use eframe::egui::{self, Color32, FontData, FontFamily, FontId};
use eframe::epaint::text::{FontInsert, FontPriority, InsertFontFamily};

use crate::config::{Rgb, ThemeConfig};

pub const SEARCH_BAR_HEIGHT: f32 = 58.0;
pub const HINT_BAR_HEIGHT: f32 = 32.0;
pub const ROW_HEIGHT: f32 = 44.0;
pub const SIDE_PADDING: f32 = 18.0;
pub const ICON_SIZE: f32 = 26.0;
pub const CORNER_RADIUS: u8 = 8;
/// How much of the full colour a hovered row's highlight gets.
const HOVER_STRENGTH: f32 = 0.45;
const WARNING: Color32 = Color32::from_rgb(0xf7, 0x76, 0x8e);

/// The system font, so text looks like the rest of Windows.
const UI_FONT_FILE: &str = "segoeui.ttf";

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub background: Color32,
    pub surface: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub warning: Color32,
}

impl From<&ThemeConfig> for Theme {
    fn from(config: &ThemeConfig) -> Self {
        let surface = colour(config.surface);
        Self {
            background: colour(config.background),
            surface,
            hover: surface.gamma_multiply(HOVER_STRENGTH),
            border: colour(config.border),
            text: colour(config.text),
            muted: colour(config.muted),
            accent: colour(config.accent),
            warning: WARNING,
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
        FontId::proportional(15.0)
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
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = self.background;
        visuals.window_fill = self.background;
        visuals.extreme_bg_color = self.background;
        visuals.override_text_color = Some(self.text);
        visuals.selection.bg_fill = self.accent.gamma_multiply(0.4);
        visuals.selection.stroke.color = self.text;
        visuals.text_cursor.stroke.color = self.accent;
        ctx.set_visuals(visuals);
    }
}

/// Puts the Windows UI font first; egui's built-in fonts stay as a fallback
/// when the file is missing.
pub fn install_fonts(ctx: &egui::Context) {
    let Ok(bytes) = fs::read(windows_fonts_folder().join(UI_FONT_FILE)) else {
        return;
    };
    let first_choice = InsertFontFamily { family: FontFamily::Proportional, priority: FontPriority::Highest };
    ctx.add_font(FontInsert::new("windows-ui", FontData::from_owned(bytes), vec![first_choice]));
}

fn windows_fonts_folder() -> PathBuf {
    let windows = env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(windows).join("Fonts")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_takes_its_colours_from_the_config() {
        let theme = Theme::from(&ThemeConfig::default());
        assert_eq!(theme.background, Color32::from_rgb(0x1a, 0x1b, 0x26));
        assert_eq!(theme.accent, Color32::from_rgb(0x7a, 0xa2, 0xf7));
        assert_ne!(theme.hover, theme.surface);
    }

    #[test]
    fn the_windows_font_is_where_it_is_expected() {
        assert!(windows_fonts_folder().join(UI_FONT_FILE).is_file());
    }
}
