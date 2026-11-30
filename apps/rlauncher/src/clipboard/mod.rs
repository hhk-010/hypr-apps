//! Clipboard history: text, pictures, and files copied in Explorer.

pub mod formats;
pub mod store;
pub mod system;
pub mod watcher;

use std::path::PathBuf;

use anyhow::{Result, ensure};

use store::{ClipContent, ClipEntry};

/// Puts a history entry back on the clipboard, ready to paste. `image_file`
/// is where the entry's picture is stored, if it is one.
pub fn copy_to_clipboard(entry: &ClipEntry, image_file: PathBuf) -> Result<()> {
    match &entry.content {
        ClipContent::Text { text } => system::write_text(text),
        ClipContent::Files { paths } => {
            let existing: Vec<PathBuf> = paths.iter().filter(|path| path.exists()).cloned().collect();
            ensure!(!existing.is_empty(), "the copied files no longer exist");
            system::write_files(&existing)
        }
        ClipContent::Image { .. } => {
            let (png, image) = store::load_image(&image_file)?;
            system::write_image(&png, &image)
        }
    }
}
