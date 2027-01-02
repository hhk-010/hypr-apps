//! The desktop's font, as fontconfig gives it for `sans-serif` and `monospace`,
//! so every window's text looks like the rest of the desktop. Neither egui nor
//! GPUI asks fontconfig: egui brings a font of its own, and GPUI takes the
//! first installed one of a list of its own, which may be Windows' Segoe UI.
//!
//! It follows the desktop as the palette does: once fontconfig's settings
//! change, fontconfig is asked again.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::SystemTime;

/// fontconfig's names for the font of the desktop's text and of its code.
pub const TEXT: &str = "sans-serif";
pub const CODE: &str = "monospace";

/// The font fontconfig picks for a pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Font {
    pub family: String,
    pub file: PathBuf,
    /// Which of the fonts in the file, as one file may hold every weight.
    pub index: u32,
}

/// What fontconfig gives every other program for `pattern`, or `None` without
/// fontconfig.
pub fn find(pattern: &str) -> Option<Font> {
    let format = "--format=%{index}\n%{file}\n%{family[0]}";
    let output = Command::new("fc-match").args([format, pattern]).output().ok()?;
    let found = output.status.success().then(|| parse(&String::from_utf8_lossy(&output.stdout))).flatten()?;
    found.file.is_file().then_some(found)
}

fn parse(answer: &str) -> Option<Font> {
    let mut lines = answer.lines();
    let index: u32 = lines.next()?.parse().ok()?;
    let file = PathBuf::from(lines.next()?);
    let family = lines.next().filter(|family| !family.is_empty())?.to_owned();
    // The upper half numbers a variable font's named weights, not its fonts.
    Some(Font { family, file, index: index & 0xffff })
}

/// Tells when fontconfig's settings have changed.
struct Watched(Mutex<Option<Option<SystemTime>>>);

impl Watched {
    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// True the first time, and then once after each change.
    fn changed(&self, folder: &Path) -> bool {
        let newest = newest_in(folder);
        let mut seen = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        seen.replace(newest) != Some(newest)
    }
}

static SETTINGS: Watched = Watched::new();

fn settings_folder() -> PathBuf {
    settings::config_root().join("fontconfig")
}

/// The date of the newest change in the folder: of a file's contents, a linked
/// one's included, or of the folder, for a file replaced or taken away.
fn newest_in(folder: &Path) -> Option<SystemTime> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let changed = |path: PathBuf| fs::metadata(path).and_then(|about| about.modified()).ok();
    files.chain([folder.to_owned()]).filter_map(changed).max()
}

/// The family of the desktop's text, for GPUI, which finds its files itself.
/// Called for each frame: all it costs then is a look at the settings' dates.
#[cfg(feature = "gpui")]
pub fn text_family() -> Option<String> {
    static FAMILY: Mutex<Option<String>> = Mutex::new(None);
    let mut family = FAMILY.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if SETTINGS.changed(&settings_folder())
        && let Some(found) = find(TEXT)
    {
        *family = Some(found.family);
    }
    family.clone()
}

#[cfg(feature = "egui")]
pub use with_egui::{Use, follow, follow_text};

#[cfg(feature = "egui")]
mod with_egui {
    use std::sync::Arc;

    use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};
    use eframe::epaint::text::{Blob, VariationCoords};

    use super::*;

    /// A font of the desktop's for one of egui's families.
    pub struct Use {
        pub family: FontFamily,
        /// What to ask fontconfig for, such as `sans-serif:weight=semibold`.
        pub pattern: &'static str,
        /// The same weight in CSS's numbers, for a font that holds every
        /// weight as one: fontconfig names it, but the program has to set it.
        pub weight: f32,
    }

    /// Draws the window's text in the desktop's font. Called at the top of
    /// each frame, like `palette::refresh`.
    pub fn follow_text(ctx: &Context) {
        follow(ctx, &[Use { family: FontFamily::Proportional, pattern: TEXT, weight: 400.0 }]);
    }

    /// Gives each family its font, again once fontconfig's settings change.
    /// True when it gave them.
    pub fn follow(ctx: &Context, uses: &[Use]) -> bool {
        let changed = SETTINGS.changed(&settings_folder());
        if changed {
            ctx.set_fonts(definitions(uses, find));
        }
        changed
    }

    /// egui's own fonts with the desktop's in front of them, so that what the
    /// desktop's font lacks is still drawn.
    pub(super) fn definitions(uses: &[Use], find: impl Fn(&str) -> Option<Font>) -> FontDefinitions {
        let mut fonts = FontDefinitions::default();
        let own = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
        let mut read: Vec<(PathBuf, Blob)> = Vec::new();
        for wanted in uses {
            // A family must exist to be drawn with, with or without its font.
            let order = fonts.families.entry(wanted.family.clone()).or_insert_with(|| own.clone());
            let Some(font) = find(wanted.pattern) else { continue };
            let bytes = match read.iter().find(|(file, _)| *file == font.file) {
                Some((_, bytes)) => bytes.clone(),
                None => {
                    let Some(bytes) = fs::read(&font.file).ok().filter(|bytes| egui_can_read(bytes)) else { continue };
                    let bytes: Blob = Arc::new(bytes);
                    read.push((font.file, bytes.clone()));
                    bytes
                }
            };
            let mut data = FontData::from_blob(bytes, font.index);
            if data.variation_axes().iter().any(|axis| axis.tag.to_be_bytes() == *b"wght") {
                data.tweak.coords = VariationCoords::new([(b"wght", wanted.weight)]);
            }
            fonts.font_data.insert(wanted.pattern.to_owned(), Arc::new(data));
            order.insert(0, wanted.pattern.to_owned());
        }
        fonts
    }

    /// egui panics on a file that is no TrueType or OpenType font, and
    /// fontconfig may pick an older kind.
    fn egui_can_read(bytes: &[u8]) -> bool {
        [b"\0\x01\0\0", b"OTTO", b"ttcf", b"true"].iter().any(|kind| bytes.starts_with(*kind))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_weight_is_found_by_its_place_in_a_file_that_holds_them_all() {
        let font = parse("12\n/fonts/Inter.ttc\nInter").unwrap();
        assert_eq!(font, Font { family: "Inter".into(), file: "/fonts/Inter.ttc".into(), index: 12 });
        assert_eq!(parse("393216\n/fonts/Adwaita.ttf\nAdwaita Sans").unwrap().index, 0, "a variable font's semibold");
    }

    #[test]
    fn half_an_answer_is_no_font() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("0\n/fonts/Inter.ttc\n"), None);
        assert_eq!(parse("\n/fonts/Inter.ttc\nInter"), None);
    }

    #[test]
    fn fontconfig_names_an_installed_font() {
        if Command::new("fc-match").arg("--version").output().is_err() {
            return;
        }
        let font = find(TEXT).unwrap();
        assert!(font.file.is_file() && !font.family.contains(','), "{font:?}");
    }

    #[test]
    fn a_change_to_the_settings_is_noticed_once() {
        let folder = std::env::temp_dir().join(format!("viewer-font-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("look.conf");
        fs::write(&file, "Inter").unwrap();
        let watched = Watched::new();
        assert!(watched.changed(&folder), "nothing was asked yet");
        assert!(!watched.changed(&folder));
        let later = SystemTime::now() + Duration::from_secs(5);
        fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
        assert!(watched.changed(&folder));
        assert!(!watched.changed(&folder));
        fs::remove_dir_all(&folder).unwrap();
        assert!(watched.changed(&folder), "the settings are gone");
        assert!(!watched.changed(&folder));
    }

    #[cfg(feature = "egui")]
    mod with_egui {
        use eframe::egui::FontFamily;

        use super::super::with_egui::{Use, definitions};
        use super::*;

        fn strong() -> FontFamily {
            FontFamily::Name("strong".into())
        }

        fn uses() -> [Use; 2] {
            [
                Use { family: FontFamily::Proportional, pattern: TEXT, weight: 400.0 },
                Use { family: strong(), pattern: "sans-serif:weight=semibold", weight: 600.0 },
            ]
        }

        #[test]
        fn without_fontconfig_every_family_has_eguis_own_font() {
            let fonts = definitions(&uses(), |_| None);
            assert!(!fonts.families[&strong()].is_empty());
            assert_eq!(fonts.families[&strong()], fonts.families[&FontFamily::Proportional]);
        }

        #[test]
        fn a_file_egui_cannot_read_is_passed_over() {
            let here = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
            let fonts = definitions(&uses(), |_| Some(Font { family: "Old".into(), file: here.clone(), index: 0 }));
            assert!(!fonts.font_data.contains_key(TEXT));
        }

        #[test]
        fn each_weight_is_its_own_font_from_a_file_read_once() {
            let Some(font) = find(TEXT) else { return };
            let index = |pattern: &str| if pattern == TEXT { 0 } else { 3 };
            let fonts = definitions(&uses(), |pattern| Some(Font { index: index(pattern), ..font.clone() }));
            let (text, semibold) = (&fonts.font_data[TEXT], &fonts.font_data["sans-serif:weight=semibold"]);
            assert_eq!((text.index, semibold.index), (0, 3));
            assert!(std::sync::Arc::ptr_eq(&text.font, &semibold.font));
            assert_eq!(fonts.families[&FontFamily::Proportional][0], TEXT);
            assert_eq!(fonts.families[&strong()][0], "sans-serif:weight=semibold");
        }
    }
}
