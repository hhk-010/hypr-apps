//! The clipboard history on disk. `history.json` lists the entries, newest
//! first; each image entry also has a full-size PNG and a small preview in
//! `images/`.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use image::RgbaImage;
use serde::{Deserialize, Serialize};

use super::formats;
use crate::config::ClipboardConfig;
use crate::log;

/// Longest side of the picture shown in the preview pane.
const PREVIEW_MAX_SIDE: u32 = 720;
const HASH_SEED: u64 = 0xcbf2_9ce4_8422_2325;
const HASH_PRIME: u64 = 0x0000_0100_0000_01b3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipEntry {
    pub id: u64,
    /// Seconds since 1970, updated when the same thing is copied again.
    pub copied_at: u64,
    pub content: ClipContent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClipContent {
    Text {
        text: String,
    },
    /// The pixels live in the entry's PNG; `hash` spots the same picture.
    Image {
        width: u32,
        height: u32,
        hash: u64,
    },
    /// Files copied in Explorer: PDFs, documents, anything. Only the paths
    /// are kept, never a copy of the files.
    Files {
        paths: Vec<PathBuf>,
    },
}

/// What was just read off the clipboard, before it is stored.
#[derive(Debug, Clone, PartialEq)]
pub enum Captured {
    Text(String),
    /// The pixels, and the PNG they came in when the copy was one, which is
    /// stored as it is rather than encoded again.
    Image(RgbaImage, Option<Vec<u8>>),
    Files(Vec<PathBuf>),
}

/// The clipboard section of the config, in the units the checks need.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    pub enabled: bool,
    pub max_entries: usize,
    pub max_text_bytes: usize,
    pub max_image_pixels: u64,
}

impl From<&ClipboardConfig> for Limits {
    fn from(config: &ClipboardConfig) -> Self {
        Self {
            enabled: config.enabled,
            max_entries: config.max_entries,
            max_text_bytes: config.max_text_kb.saturating_mul(1024),
            max_image_pixels: (config.max_image_megapixels as u64).saturating_mul(1_000_000),
        }
    }
}

impl Limits {
    pub fn allows_text(&self, bytes: usize) -> bool {
        bytes <= self.max_text_bytes
    }

    pub fn allows_image(&self, width: u32, height: u32) -> bool {
        u64::from(width) * u64::from(height) <= self.max_image_pixels
    }

    fn allows(&self, captured: &Captured) -> bool {
        match captured {
            Captured::Text(text) => !text.trim().is_empty() && self.allows_text(text.len()),
            Captured::Image(image, _) => {
                image.width() > 0 && image.height() > 0 && self.allows_image(image.width(), image.height())
            }
            // history.json can only hold names that are Unicode; one that is
            // not would stop every later save.
            Captured::Files(paths) => !paths.is_empty() && paths.iter().all(|path| path.to_str().is_some()),
        }
    }
}

impl Captured {
    fn describe(&self) -> ClipContent {
        match self {
            Self::Text(text) => ClipContent::Text { text: text.clone() },
            Self::Files(paths) => ClipContent::Files { paths: paths.clone() },
            Self::Image(image, _) => {
                ClipContent::Image { width: image.width(), height: image.height(), hash: pixel_hash(image) }
            }
        }
    }
}

/// FNV-1a over eight bytes at a time: stable across runs and fast enough for
/// a full-screen screenshot.
fn pixel_hash(image: &RgbaImage) -> u64 {
    let size = u64::from(image.width()) << 32 | u64::from(image.height());
    image.as_raw().chunks(8).fold(HASH_SEED ^ size, |hash, chunk| {
        let mut word = [0u8; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        (hash ^ u64::from_le_bytes(word)).wrapping_mul(HASH_PRIME)
    })
}

/// An image encoded for disk, done before the store is locked.
struct EncodedImage {
    full: Vec<u8>,
    preview: Vec<u8>,
}

impl EncodedImage {
    /// A picture copied as PNG keeps that file, since encoding a screenshot
    /// again is the slowest part of recording it.
    fn encode(image: &RgbaImage, png: Option<&[u8]>) -> Result<Self> {
        let preview = formats::preview_of(image, PREVIEW_MAX_SIDE);
        let full = match png {
            Some(png) => png.to_vec(),
            None => formats::encode_png(image)?,
        };
        Ok(Self { full, preview: formats::encode_png(&preview)? })
    }
}

#[derive(Serialize)]
struct HistoryToSave<'a> {
    next_id: u64,
    entries: Vec<&'a ClipEntry>,
}

#[derive(Deserialize, Default)]
struct SavedHistory {
    next_id: u64,
    entries: Vec<ClipEntry>,
}

pub struct ClipboardStore {
    folder: PathBuf,
    /// Newest first. Shared pointers make a snapshot for the window cheap.
    entries: Vec<Arc<ClipEntry>>,
    /// Never reused, so an id always means the same entry.
    next_id: u64,
    limits: Limits,
}

impl ClipboardStore {
    /// Opens the history in `folder`. A missing or damaged file starts empty;
    /// a damaged one is kept beside it as `history.json.broken`, since the
    /// next save would otherwise write over it.
    pub fn open(folder: PathBuf, limits: Limits) -> Self {
        let file = folder.join("history.json");
        let saved: SavedHistory = match fs::read_to_string(&file) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|problem| {
                log::warn(format!("clipboard history could not be read, so it starts empty: {problem}"));
                let _ = fs::rename(&file, folder.join("history.json.broken"));
                SavedHistory::default()
            }),
            Err(_) => SavedHistory::default(),
        };
        let newest_id = saved.entries.iter().map(|entry| entry.id).max().unwrap_or(0);
        let mut store = Self {
            folder,
            next_id: saved.next_id.max(newest_id + 1),
            entries: saved.entries.into_iter().map(Arc::new).collect(),
            limits,
        };
        store.drop_oldest_beyond_limit();
        store.delete_unlisted_images();
        store
    }

    /// Pictures whose entry never reached history.json, after a crash
    /// between writing them and saving, belong to nothing: a later entry may
    /// even be given their id. Clearing the history must not leave them.
    fn delete_unlisted_images(&self) {
        let Ok(files) = fs::read_dir(self.images_folder()) else { return };
        let listed = |id: u64| self.entries.iter().any(|entry| entry.id == id);
        for file in files.flatten() {
            let name = file.file_name();
            let id = name.to_str().and_then(|name| name.split('.').next()?.parse().ok());
            if !id.is_some_and(listed) {
                let _ = fs::remove_file(file.path());
            }
        }
    }

    pub fn entries(&self) -> Vec<Arc<ClipEntry>> {
        self.entries.clone()
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
        if self.drop_oldest_beyond_limit() {
            self.save_or_log();
        }
    }

    pub fn image_file(&self, id: u64) -> PathBuf {
        self.images_folder().join(format!("{id}.png"))
    }

    pub fn preview_file(&self, id: u64) -> PathBuf {
        self.images_folder().join(format!("{id}.preview.png"))
    }

    fn images_folder(&self) -> PathBuf {
        self.folder.join("images")
    }

    /// Moves the entry with this id to the top. False when there is none.
    pub fn bring_entry_to_top(&mut self, id: u64) -> Result<bool> {
        let position = self.entries.iter().position(|entry| entry.id == id);
        self.bring_to_top(position)
    }

    /// Moves an entry with this content to the top. False when there is none.
    fn bring_content_to_top(&mut self, content: &ClipContent) -> Result<bool> {
        let position = self.entries.iter().position(|entry| &entry.content == content);
        self.bring_to_top(position)
    }

    fn bring_to_top(&mut self, position: Option<usize>) -> Result<bool> {
        let Some(position) = position else { return Ok(false) };
        let mut entry = (*self.entries.remove(position)).clone();
        entry.copied_at = log::unix_seconds();
        self.entries.insert(0, Arc::new(entry));
        self.save()?;
        Ok(true)
    }

    fn insert(&mut self, content: ClipContent, image: Option<EncodedImage>) -> Result<()> {
        let id = self.next_id;
        self.next_id += 1;
        if let Some(image) = image {
            fs::create_dir_all(self.images_folder())?;
            fs::write(self.image_file(id), image.full)?;
            fs::write(self.preview_file(id), image.preview)?;
        }
        let entry = ClipEntry { id, copied_at: log::unix_seconds(), content };
        self.entries.insert(0, Arc::new(entry));
        self.drop_oldest_beyond_limit();
        self.save()
    }

    pub fn remove(&mut self, id: u64) {
        let Some(position) = self.entries.iter().position(|entry| entry.id == id) else {
            return;
        };
        let entry = self.entries.remove(position);
        self.delete_images_of(&entry);
        self.save_or_log();
    }

    /// Forgets everything copied so far, pictures that no entry lists
    /// included.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.delete_unlisted_images();
        self.save_or_log();
    }

    /// True when anything was dropped.
    fn drop_oldest_beyond_limit(&mut self) -> bool {
        let keep = self.limits.max_entries.min(self.entries.len());
        let dropped = self.entries.split_off(keep);
        for entry in &dropped {
            self.delete_images_of(entry);
        }
        !dropped.is_empty()
    }

    fn delete_images_of(&self, entry: &ClipEntry) {
        if matches!(entry.content, ClipContent::Image { .. }) {
            let _ = fs::remove_file(self.image_file(entry.id));
            let _ = fs::remove_file(self.preview_file(entry.id));
        }
    }

    /// Writes beside the file and renames over it, so a crash mid-write
    /// cannot leave half a history behind.
    fn save(&self) -> Result<()> {
        fs::create_dir_all(&self.folder)?;
        let history = HistoryToSave { next_id: self.next_id, entries: self.entries.iter().map(Arc::as_ref).collect() };
        let unfinished = self.folder.join("history.json.tmp");
        fs::write(&unfinished, serde_json::to_string(&history)?)?;
        fs::rename(&unfinished, self.folder.join("history.json"))?;
        Ok(())
    }

    fn save_or_log(&self) {
        if let Err(problem) = self.save() {
            log::warn(format!("clipboard history not saved: {problem}"));
        }
    }
}

/// Stores what was copied, or lifts it to the top if it is already there.
/// False when the limits turn it away. The slow image encoding happens while
/// the store is unlocked, so the window never waits on it.
pub fn record(store: &Mutex<ClipboardStore>, captured: &Captured) -> Result<bool> {
    let content = captured.describe();
    {
        let mut store = store.lock().unwrap();
        if !store.limits.enabled || !store.limits.allows(captured) {
            return Ok(false);
        }
        if store.bring_content_to_top(&content)? {
            return Ok(true);
        }
    }
    let image = match captured {
        Captured::Image(image, png) => Some(EncodedImage::encode(image, png.as_deref())?),
        _ => None,
    };
    store.lock().unwrap().insert(content, image)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use image::Rgba;
    use tempfile::TempDir;

    use super::*;

    fn limits() -> Limits {
        Limits::from(&ClipboardConfig::default())
    }

    fn open(folder: &TempDir, limits: Limits) -> Mutex<ClipboardStore> {
        Mutex::new(ClipboardStore::open(folder.path().join("clipboard"), limits))
    }

    fn text(text: &str) -> Captured {
        Captured::Text(text.to_owned())
    }

    fn picture(seed: u8) -> Captured {
        Captured::Image(RgbaImage::from_pixel(4, 3, Rgba([seed, 0, 0, 255])), None)
    }

    fn contents(store: &Mutex<ClipboardStore>) -> Vec<ClipContent> {
        let entries = store.lock().unwrap().entries();
        entries.iter().map(|entry| entry.content.clone()).collect()
    }

    fn texts(store: &Mutex<ClipboardStore>) -> Vec<String> {
        let as_text = |content| match content {
            ClipContent::Text { text } => text,
            other => format!("{other:?}"),
        };
        contents(store).into_iter().map(as_text).collect()
    }

    #[test]
    fn newest_copy_comes_first() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, limits());
        for word in ["one", "two", "three"] {
            assert!(record(&store, &text(word)).unwrap());
        }
        assert_eq!(texts(&store), ["three", "two", "one"]);
    }

    #[test]
    fn copying_the_same_thing_again_moves_it_up_instead_of_repeating_it() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, limits());
        for word in ["one", "two", "one"] {
            record(&store, &text(word)).unwrap();
        }
        assert_eq!(texts(&store), ["one", "two"]);
        let entries = store.lock().unwrap().entries();
        assert_eq!(entries[0].id, 1, "the moved entry keeps its id");
    }

    #[test]
    fn an_entry_pasted_from_the_history_moves_up_by_its_id() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, limits());
        for word in ["one", "two", "three"] {
            record(&store, &text(word)).unwrap();
        }
        assert!(store.lock().unwrap().bring_entry_to_top(1).unwrap());
        assert!(!store.lock().unwrap().bring_entry_to_top(99).unwrap());
        assert_eq!(texts(&store), ["one", "three", "two"]);
        assert_eq!(texts(&open(&folder, limits())), ["one", "three", "two"]);
    }

    #[test]
    fn history_survives_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let files = Captured::Files(vec![PathBuf::from(r"D:\Docs\Report.pdf")]);
        {
            let store = open(&folder, limits());
            record(&store, &text("kept")).unwrap();
            record(&store, &files).unwrap();
            record(&store, &picture(1)).unwrap();
        }
        let store = open(&folder, limits());
        let reloaded = contents(&store);
        assert_eq!(reloaded.len(), 3);
        assert!(matches!(reloaded[0], ClipContent::Image { width: 4, height: 3, .. }));
        assert_eq!(reloaded[1], files.describe());
        assert_eq!(reloaded[2], ClipContent::Text { text: "kept".to_owned() });
    }

    #[test]
    fn images_are_written_with_a_preview_and_read_back_intact() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, limits());
        let Captured::Image(original, _) = picture(9) else { unreachable!() };
        record(&store, &Captured::Image(original.clone(), None)).unwrap();
        let store = store.lock().unwrap();
        let id = store.entries()[0].id;
        assert!(store.preview_file(id).is_file());
        let png = fs::read(store.image_file(id)).unwrap();
        assert_eq!(formats::decode_png(&png).unwrap(), original);
    }

    #[test]
    fn a_picture_copied_as_png_is_stored_byte_for_byte() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, limits());
        let Captured::Image(pixels, _) = picture(9) else { unreachable!() };
        // Not the bytes rLauncher's own encoder would write.
        let png = [formats::encode_png(&pixels).unwrap(), b"trailing".to_vec()].concat();
        record(&store, &Captured::Image(pixels, Some(png.clone()))).unwrap();
        let store = store.lock().unwrap();
        assert_eq!(fs::read(store.image_file(store.entries()[0].id)).unwrap(), png);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_whose_name_is_not_unicode_is_left_out_and_saving_goes_on() {
        use std::os::unix::ffi::OsStrExt;
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, limits());
        let latin1 = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/caf\xe9.txt"));
        assert!(!record(&store, &Captured::Files(vec![latin1])).unwrap());
        record(&store, &text("after")).unwrap();
        assert_eq!(texts(&open(&folder, limits())), ["after"]);
    }

    #[test]
    fn the_same_picture_is_stored_once_and_different_ones_apart() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, limits());
        for seed in [1, 2, 1] {
            record(&store, &picture(seed)).unwrap();
        }
        assert_eq!(contents(&store).len(), 2);
        assert_eq!(contents(&store)[0], picture(1).describe());
    }

    #[test]
    fn pictures_of_different_shape_but_same_bytes_hash_apart() {
        let wide = RgbaImage::from_pixel(6, 2, Rgba([7, 7, 7, 255]));
        let tall = RgbaImage::from_pixel(2, 6, Rgba([7, 7, 7, 255]));
        assert_ne!(pixel_hash(&wide), pixel_hash(&tall));
        assert_eq!(pixel_hash(&wide), pixel_hash(&wide.clone()));
    }

    #[test]
    fn oldest_entries_and_their_images_are_dropped_beyond_the_limit() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, Limits { max_entries: 2, ..limits() });
        record(&store, &picture(1)).unwrap();
        let first_image = store.lock().unwrap().image_file(1);
        assert!(first_image.is_file());
        record(&store, &text("two")).unwrap();
        record(&store, &text("three")).unwrap();
        assert_eq!(texts(&store), ["three", "two"]);
        assert!(!first_image.exists());
    }

    #[test]
    fn lowering_the_limit_trims_at_once_and_on_reopen() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, limits());
        for word in ["one", "two", "three"] {
            record(&store, &text(word)).unwrap();
        }
        store.lock().unwrap().set_limits(Limits { max_entries: 2, ..limits() });
        assert_eq!(texts(&store), ["three", "two"]);
        let reopened = open(&folder, Limits { max_entries: 1, ..limits() });
        assert_eq!(texts(&reopened), ["three"]);
    }

    #[test]
    fn limits_turn_away_oversized_blank_and_empty_copies() {
        let folder = tempfile::tempdir().unwrap();
        let tight = Limits { max_text_bytes: 4, max_image_pixels: 11, ..limits() };
        let store = open(&folder, tight);
        assert!(!record(&store, &text("12345")).unwrap());
        assert!(!record(&store, &text(" \r\n\t")).unwrap());
        assert!(!record(&store, &picture(1)).unwrap(), "4x3 is 12 pixels");
        assert!(!record(&store, &Captured::Files(Vec::new())).unwrap());
        assert!(!record(&store, &Captured::Image(RgbaImage::new(0, 0), None)).unwrap());
        assert!(record(&store, &text("1234")).unwrap());
        assert_eq!(texts(&store), ["1234"]);
    }

    #[test]
    fn nothing_is_recorded_while_switched_off() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, Limits { enabled: false, ..limits() });
        assert!(!record(&store, &text("secret")).unwrap());
        assert!(contents(&store).is_empty());
    }

    #[test]
    fn removing_an_entry_deletes_its_images_and_never_reuses_its_id() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, limits());
        record(&store, &picture(1)).unwrap();
        let image = store.lock().unwrap().image_file(1);
        store.lock().unwrap().remove(1);
        store.lock().unwrap().remove(99);
        assert!(!image.exists() && contents(&store).is_empty());
        record(&store, &text("next")).unwrap();
        assert_eq!(store.lock().unwrap().entries()[0].id, 2);
        let reopened = open(&folder, limits());
        record(&reopened, &text("after restart")).unwrap();
        assert_eq!(reopened.lock().unwrap().entries()[0].id, 3);
    }

    #[test]
    fn clearing_empties_the_history_and_the_image_folder() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, limits());
        record(&store, &picture(1)).unwrap();
        record(&store, &text("gone")).unwrap();
        store.lock().unwrap().clear();
        assert!(contents(&store).is_empty());
        let images = fs::read_dir(folder.path().join("clipboard").join("images")).unwrap();
        assert_eq!(images.count(), 0);
        assert!(contents(&open(&folder, limits())).is_empty());
    }

    #[test]
    fn pictures_no_entry_lists_are_deleted_on_opening_and_on_clearing() {
        let folder = tempfile::tempdir().unwrap();
        let store = open(&folder, limits());
        record(&store, &picture(1)).unwrap();
        let images = folder.path().join("clipboard").join("images");
        let kept = store.lock().unwrap().image_file(1);
        fs::write(images.join("7.png"), b"left by a crash").unwrap();
        let reopened = open(&folder, limits());
        assert!(kept.is_file());
        assert!(!images.join("7.png").exists());
        fs::write(images.join("8.preview.png"), b"left by a crash").unwrap();
        reopened.lock().unwrap().clear();
        assert_eq!(fs::read_dir(&images).unwrap().count(), 0);
    }

    #[test]
    fn damaged_history_file_starts_empty_and_recovers() {
        let folder = tempfile::tempdir().unwrap();
        let clipboard = folder.path().join("clipboard");
        fs::create_dir_all(&clipboard).unwrap();
        fs::write(clipboard.join("history.json"), "{broken").unwrap();
        let store = open(&folder, limits());
        assert!(contents(&store).is_empty());
        assert_eq!(fs::read_to_string(clipboard.join("history.json.broken")).unwrap(), "{broken");
        record(&store, &text("fresh")).unwrap();
        assert_eq!(texts(&open(&folder, limits())), ["fresh"]);
    }

    #[test]
    fn megapixel_and_kilobyte_settings_convert_to_exact_limits() {
        let config = ClipboardConfig { max_text_kb: 2, max_image_megapixels: 3, ..Default::default() };
        let limits = Limits::from(&config);
        assert!(limits.allows_text(2048) && !limits.allows_text(2049));
        assert!(limits.allows_image(3000, 1000) && !limits.allows_image(3000, 1001));
    }
}
