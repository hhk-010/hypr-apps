//! A folder of pictures fetched or made before, each kept under the FNV-1a
//! hash of where it came from, so any address or file makes a file name and
//! the same one always the same name. rLibrary keeps its covers here and rWalls
//! its thumbnails; each fetches or draws the picture itself, since one asks
//! AniList and the others Wallhaven or a file, and hands back what it got.
//!
//! Only a picture that decodes is kept, and one read back that no longer
//! decodes counts as missing, so a page of HTML answered in a picture's place
//! is fetched again rather than shown as broken for good. A picture not used
//! for a while goes at the next start (`prune`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use image::DynamicImage;
use image::imageops::FilterType;

/// How long a picture not shown stays: every page browsed and every record
/// since removed would otherwise stay in the folder for good.
pub const KEPT_FOR: Duration = Duration::from_secs(60 * 24 * 60 * 60);
/// A picture read back is marked as used again at most this often, so showing
/// a grid does not write to every file in it each time.
const TOUCHED_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// FNV-1a, which unlike std's hasher stays the same between Rust releases.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Where the picture that came from `from` is kept in `cache`.
pub fn path_of(cache: &Path, from: &str) -> PathBuf {
    cache.join(format!("{:016x}", fnv1a(from.as_bytes())))
}

/// The picture kept for `from`, if there is one and it decodes, marked as
/// just used so `prune` keeps it.
pub fn read(cache: &Path, from: &str) -> Option<DynamicImage> {
    let path = path_of(cache, from);
    let picture = image::load_from_memory(&fs::read(&path).ok()?).ok()?;
    touch(&path);
    Some(picture)
}

/// Keeps `bytes`, a picture that decodes, for `from`. Written beside and
/// then moved into place, so a reader never sees half of it. A picture that
/// cannot be kept is still shown by the caller and made again next time, so
/// a failure here is let be.
pub fn keep(cache: &Path, from: &str, bytes: &[u8]) {
    let path = path_of(cache, from);
    let beside = path.with_extension("part");
    if fs::create_dir_all(cache).and_then(|()| fs::write(&beside, bytes)).is_ok() {
        let _ = fs::rename(&beside, &path);
    }
}

/// Removes the pictures in `cache` not used for longer than `kept_for`.
pub fn prune(cache: &Path, kept_for: Duration) {
    let Ok(entries) = fs::read_dir(cache) else { return };
    for entry in entries.filter_map(Result::ok) {
        let old = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|used| used.elapsed().is_ok_and(|age| age > kept_for));
        if old && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// `picture` made `width` pixels wide if it is wider, its height in
/// proportion.
pub fn shrink(picture: DynamicImage, width: u32) -> DynamicImage {
    if picture.width() <= width {
        return picture;
    }
    let height = (u64::from(picture.height()) * u64::from(width) / u64::from(picture.width())).max(1) as u32;
    picture.resize_exact(width, height, FilterType::Triangle)
}

/// Marks a kept picture as just used.
fn touch(path: &Path) {
    let used = fs::metadata(path).and_then(|metadata| metadata.modified()).ok();
    if used.is_none_or(|used| used.elapsed().is_ok_and(|age| age > TOUCHED_EVERY)) {
        let _ = fs::File::options().write(true).open(path).and_then(|file| file.set_modified(SystemTime::now()));
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::RgbaImage;

    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        RgbaImage::new(width, height).write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        bytes
    }

    #[test]
    fn a_kept_picture_is_read_back() {
        let cache = tempfile::tempdir().unwrap();
        let folder = cache.path().join("covers");
        keep(&folder, "https://example.invalid/a.png", &png(3, 2));
        let picture = read(&folder, "https://example.invalid/a.png").unwrap();
        assert_eq!((picture.width(), picture.height()), (3, 2));
        assert!(read(&folder, "https://example.invalid/b.png").is_none());
    }

    #[test]
    fn a_kept_file_that_does_not_decode_counts_as_missing() {
        let cache = tempfile::tempdir().unwrap();
        fs::write(path_of(cache.path(), "a"), b"<html>Not found</html>").unwrap();
        assert!(read(cache.path(), "a").is_none());
    }

    #[test]
    fn the_same_source_is_kept_under_the_same_name() {
        let cache = Path::new("/c");
        assert_eq!(path_of(cache, "a"), path_of(cache, "a"));
        assert_ne!(path_of(cache, "a"), path_of(cache, "b"));
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn a_wide_picture_is_shrunk_in_proportion_and_a_narrow_one_kept() {
        let wide = DynamicImage::ImageRgba8(RgbaImage::new(720, 1044));
        assert_eq!(shrink(wide, 360).height(), 522);
        let narrow = DynamicImage::ImageRgba8(RgbaImage::new(100, 50));
        assert_eq!(shrink(narrow, 360).width(), 100);
    }

    #[test]
    fn pictures_not_shown_for_long_go_and_one_read_back_stays() {
        let cache = tempfile::tempdir().unwrap();
        let long_ago = SystemTime::now() - Duration::from_secs(90 * 24 * 60 * 60);
        for name in ["old", "used", "new"] {
            keep(cache.path(), name, &png(4, 4));
        }
        for name in ["old", "used"] {
            let path = path_of(cache.path(), name);
            fs::File::options().write(true).open(path).unwrap().set_modified(long_ago).unwrap();
        }
        assert!(read(cache.path(), "used").is_some());
        prune(cache.path(), KEPT_FOR);
        let left: Vec<bool> = ["old", "used", "new"].map(|name| path_of(cache.path(), name).exists()).into();
        assert_eq!(left, [false, true, true]);
    }
}
