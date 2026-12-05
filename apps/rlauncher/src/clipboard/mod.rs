//! Clipboard history: text, pictures, and files copied in Explorer.

pub mod formats;
pub mod store;
pub mod system;
pub mod watcher;

use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};

use store::{ClipContent, ClipEntry};
use system::Block;

/// Puts a history entry back on the clipboard, ready to paste, marked with
/// its id so the watcher lifts it rather than storing it again. `image_file`
/// is where the entry's picture is stored, if it is one.
pub fn copy_to_clipboard(entry: &ClipEntry, image_file: &Path) -> Result<()> {
    let mut blocks = blocks_for(&entry.content, image_file)?;
    blocks.push(system::history_entry_block(entry.id));
    system::write(&blocks)
}

fn blocks_for(content: &ClipContent, image_file: &Path) -> Result<Vec<Block>> {
    match content {
        ClipContent::Text { text } => Ok(vec![system::text_block(text)]),
        ClipContent::Files { paths } => {
            let existing: Vec<PathBuf> = paths.iter().filter(|path| path.exists()).cloned().collect();
            ensure!(!existing.is_empty(), "the copied files no longer exist");
            Ok(system::file_blocks(&existing))
        }
        ClipContent::Image { .. } => {
            let (png, image) = store::load_image(image_file)?;
            system::image_blocks(&png, &image, image_file)
        }
    }
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};
    use windows::Win32::System::Ole::{CF_DIB, CF_HDROP};

    use super::*;

    fn format_of(blocks: &[Block], format: u32) -> Option<&[u8]> {
        blocks.iter().find(|(each, _)| *each == format).map(|(_, bytes)| bytes.as_slice())
    }

    #[test]
    fn a_picture_is_put_back_as_an_image_and_as_its_file_for_terminals() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("742.png");
        let image = RgbaImage::from_pixel(3, 2, Rgba([10, 20, 30, 255]));
        std::fs::write(&file, formats::encode_png(&image).unwrap()).unwrap();
        let content = ClipContent::Image { width: 3, height: 2, hash: 0 };
        let blocks = blocks_for(&content, &file).unwrap();
        let dib = format_of(&blocks, u32::from(CF_DIB.0)).expect("a bitmap for programs without PNG");
        assert_eq!(formats::dib_to_image(dib).unwrap(), image);
        let files = format_of(&blocks, u32::from(CF_HDROP.0)).expect("the file, pasted as a path");
        assert_eq!(formats::decode_file_list(files).unwrap(), [file]);
    }

    #[test]
    fn a_picture_whose_file_is_gone_is_an_error() {
        let content = ClipContent::Image { width: 3, height: 2, hash: 0 };
        assert!(blocks_for(&content, Path::new(r"C:\no such folder\1.png")).is_err());
    }
}
