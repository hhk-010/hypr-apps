//! What rPDF, rView and the GPUI apps share, so they look and answer keys the
//! same way: Vim keys with counts and a typed line, the status line and the row
//! of key hints under it, the palette, the file dialog and the crash message,
//! and the window. Without the `egui` feature only the parts that draw nothing
//! are here, for the apps drawn with GPUI, which take its status line, hints
//! and key reader from the `gpui` feature.

pub mod bars;
pub mod dialog;
#[cfg(feature = "gpui")]
pub mod gpui;
pub mod keys;
pub mod palette;

use std::path::Path;

#[cfg(feature = "egui")]
use eframe::egui::ViewportBuilder;

/// Opens the window `name`, the size given in points, and runs `app` in it
/// until it closes. A crash, or a window that cannot open, is reported in a
/// dialog, since a viewer started from a file manager has no console.
#[cfg(feature = "egui")]
pub fn run(
    name: &'static str,
    size: [f32; 2],
    app: impl FnOnce(&eframe::CreationContext<'_>) -> Box<dyn eframe::App> + 'static,
) {
    dialog::report_panics(name);
    let viewport = ViewportBuilder::default()
        .with_title(name)
        .with_app_id(name)
        .with_inner_size(size)
        .with_min_inner_size([320.0, 240.0]);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    if let Err(problem) = eframe::run_native(name, options, Box::new(move |cc| Ok(app(cc)))) {
        dialog::show_error(name, &format!("{name} could not open its window: {problem}"));
    }
}

/// A file's name without its folder, for the status line and the title.
pub fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn file_names_are_shown_without_their_folder() {
        assert_eq!(file_name(Path::new(r"D:\Books\Rust.pdf")), "Rust.pdf");
        assert_eq!(file_name(Path::new(r"C:\")), r"C:\");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn file_names_are_shown_without_their_folder() {
        assert_eq!(file_name(Path::new("/home/me/Books/Rust.pdf")), "Rust.pdf");
        assert_eq!(file_name(Path::new("/")), "/");
    }
}
