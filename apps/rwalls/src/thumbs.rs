//! The threads that bring thumbnails in, as rShelf's covers come: from the
//! cache folder when one was made before, else from Wallhaven or the picture
//! itself, kept in the cache for next time under the FNV-1a hash of where it
//! came from. The window says which it wants, those on screen first, and a
//! newer list replaces what is still waiting, so paging past a hundred
//! wallpapers fetches only where the grid stopped. A few threads share the
//! list, since Wallhaven answers each thumbnail slowly and the plugin also
//! fetched several at once.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

use image::DynamicImage;
use image::imageops::FilterType;

/// Thumbnails are shrunk to this many pixels wide: a tile on a screen scaled
/// twice, and Wallhaven's own are smaller.
pub const WIDTH: u32 = 480;
const THREADS: usize = 4;
/// A thumbnail not shown for this long goes from the cache: every Wallhaven
/// page browsed and every fitted copy since swept from the folder would
/// otherwise stay there for good.
const KEPT_FOR: Duration = Duration::from_secs(60 * 24 * 60 * 60);
/// A thumbnail read back is marked as used again at most this often, so
/// showing the grid does not write to every file in it each time.
const TOUCHED_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A picture in the wallpaper folder; `version` tells a changed file apart.
    File { path: PathBuf, version: String },
    /// A thumbnail on Wallhaven.
    Web(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub key: String,
    pub source: Source,
}

/// Pixels in GPUI's order, blue, green, red, alpha.
pub struct Thumbnail {
    pub size: (u32, u32),
    pub bgra: Vec<u8>,
}

pub struct Reply {
    pub key: String,
    pub thumbnail: Result<Thumbnail, String>,
}

/// What is still wanted, what is being made now (so a newer list that asks
/// for it again does not make it twice), and whether the window is gone.
struct Queue {
    wanted: VecDeque<Wanted>,
    making: HashSet<String>,
    closed: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
}

impl Shared {
    fn queue(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The window's end: `want` replaces the list; dropping it stops the threads.
pub struct Thumbnails {
    shared: Arc<Shared>,
}

impl Thumbnails {
    pub fn want(&self, list: Vec<Wanted>) {
        let mut queue = self.shared.queue();
        queue.wanted = list.into_iter().filter(|wanted| !queue.making.contains(&wanted.key)).collect();
        self.shared.changed.notify_all();
    }
}

impl Drop for Thumbnails {
    fn drop(&mut self) {
        self.shared.queue().closed = true;
        self.shared.changed.notify_all();
    }
}

pub fn spawn(cache: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> (Thumbnails, Receiver<Reply>) {
    let queue = Queue { wanted: VecDeque::new(), making: HashSet::new(), closed: false };
    let shared = Arc::new(Shared { queue: Mutex::new(queue), changed: Condvar::new() });
    let (outbox, replies) = channel();
    let wake = Arc::new(wake);
    {
        let cache = cache.clone();
        thread::spawn(move || prune(&cache, KEPT_FOR));
    }
    for _ in 0..THREADS {
        let (shared, outbox, wake, cache) = (shared.clone(), outbox.clone(), wake.clone(), cache.clone());
        thread::spawn(move || work(&shared, &outbox, &*wake, &cache));
    }
    (Thumbnails { shared }, replies)
}

fn work(shared: &Shared, outbox: &Sender<Reply>, wake: &(dyn Fn() + Send + Sync), cache: &Path) {
    let agent = crate::wallhaven::agent();
    loop {
        let next = {
            let mut queue = shared.queue();
            loop {
                if queue.closed {
                    return;
                }
                if let Some(next) = queue.wanted.pop_front() {
                    queue.making.insert(next.key.clone());
                    break next;
                }
                queue = shared.changed.wait(queue).unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };
        let thumbnail = make(&agent, cache, &next.source);
        // Sent before it is let go of, so a list asked for in between leaves it out.
        let sent = outbox.send(Reply { key: next.key.clone(), thumbnail }).is_ok();
        shared.queue().making.remove(&next.key);
        if !sent {
            return;
        }
        wake();
    }
}

/// Where a thumbnail is kept: where it came from, hashed, so anything makes a
/// file name and the same source always the same name.
pub fn cached_path(cache: &Path, from: &str) -> PathBuf {
    // FNV-1a, which unlike std's hasher stays the same between Rust releases.
    let hash =
        from.bytes().fold(0xcbf29ce484222325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3));
    cache.join(format!("{hash:016x}"))
}

fn make(agent: &ureq::Agent, cache: &Path, source: &Source) -> Result<Thumbnail, String> {
    let from = match source {
        Source::File { version, .. } => version.as_str(),
        Source::Web(address) => address.as_str(),
    };
    let path = cached_path(cache, from);
    if let Ok(bytes) = fs::read(&path)
        && let Ok(picture) = image::load_from_memory(&bytes)
    {
        touch(&path);
        return Ok(to_bgra(shrink(picture)));
    }
    let (picture, kept) = match source {
        Source::Web(address) => {
            let mut response = agent.get(address).call().map_err(|error| format!("Could not fetch: {error}"))?;
            if response.status() != 200 {
                return Err(format!("Wallhaven answered {}", response.status().as_u16()));
            }
            let bytes = response.body_mut().read_to_vec().map_err(|error| format!("Could not fetch: {error}"))?;
            let picture = image::load_from_memory(&bytes).map_err(|error| format!("Not a picture: {error}"))?;
            (shrink(picture), bytes)
        }
        Source::File { path, .. } => {
            let picture = image::ImageReader::open(path)
                .and_then(|reader| reader.with_guessed_format())
                .map_err(|error| format!("Could not read: {error}"))?
                .decode()
                .map_err(|error| format!("Not a picture: {error}"))?;
            // A large picture takes a while to decode, so the shrunk one is what is kept.
            let picture = shrink(picture);
            let mut bytes = Vec::new();
            DynamicImage::ImageRgb8(picture.to_rgb8())
                .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
                .map_err(|error| format!("Could not keep the thumbnail: {error}"))?;
            (picture, bytes)
        }
    };
    // A thumbnail that cannot be kept is still shown; it is made again next time.
    let beside = path.with_extension("part");
    if fs::create_dir_all(cache).and_then(|()| fs::write(&beside, &kept)).is_ok() {
        let _ = fs::rename(&beside, &path);
    }
    Ok(to_bgra(picture))
}

/// Marks a thumbnail in the cache as just used, so `prune` keeps it.
fn touch(path: &Path) {
    let used = fs::metadata(path).and_then(|metadata| metadata.modified()).ok();
    if used.is_none_or(|used| used.elapsed().is_ok_and(|age| age > TOUCHED_EVERY)) {
        let _ = fs::File::options().write(true).open(path).and_then(|file| file.set_modified(SystemTime::now()));
    }
}

/// Removes the thumbnails in `cache` not used for longer than `kept_for`.
fn prune(cache: &Path, kept_for: Duration) {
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

fn shrink(picture: DynamicImage) -> DynamicImage {
    if picture.width() <= WIDTH {
        return picture;
    }
    let height = (u64::from(picture.height()) * u64::from(WIDTH) / u64::from(picture.width())).max(1) as u32;
    picture.resize_exact(WIDTH, height, FilterType::Triangle)
}

/// GPUI draws pictures from blue, green, red and alpha.
pub fn to_bgra(picture: DynamicImage) -> Thumbnail {
    let mut rgba = picture.into_rgba8();
    let size = rgba.dimensions();
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Thumbnail { size, bgra: rgba.into_raw() }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use image::{Rgb, RgbImage};

    use super::*;

    fn jpeg(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb([200, 30, 10])))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .unwrap();
        bytes
    }

    #[test]
    fn a_picture_in_the_folder_is_shrunk_kept_and_read_back_from_the_cache() {
        let folder = tempfile::tempdir().unwrap();
        let picture = folder.path().join("big.jpg");
        fs::write(&picture, jpeg(1920, 1080)).unwrap();
        let cache = folder.path().join("cache");
        let (thumbnails, replies) = spawn(cache.clone(), || {});
        let source = Source::File { path: picture.clone(), version: "big.jpg\n1".to_owned() };
        thumbnails.want(vec![Wanted { key: "big".to_owned(), source: source.clone() }]);
        let reply = replies.recv_timeout(Duration::from_secs(20)).unwrap();
        let thumbnail = reply.thumbnail.unwrap();
        assert_eq!((reply.key.as_str(), thumbnail.size), ("big", (480, 270)));
        // Blue first: the red picture's first byte is its blue.
        assert!(thumbnail.bgra[0] < 60 && thumbnail.bgra[2] > 150, "{:?}", &thumbnail.bgra[..4]);
        assert!(cached_path(&cache, "big.jpg\n1").exists());
        // Gone from the folder, it still comes from the cache.
        fs::remove_file(&picture).unwrap();
        thumbnails.want(vec![Wanted { key: "again".to_owned(), source }]);
        assert!(replies.recv_timeout(Duration::from_secs(20)).unwrap().thumbnail.is_ok());
    }

    #[test]
    fn a_wallhaven_thumbnail_is_fetched_once() {
        let folder = tempfile::tempdir().unwrap();
        let server = crate::testing::PictureServer::start(jpeg(300, 200));
        let address = format!("{}/lg/94/94x38z.jpg", server.address);
        let (thumbnails, replies) = spawn(folder.path().to_owned(), || {});
        thumbnails.want(vec![Wanted { key: "94x38z".to_owned(), source: Source::Web(address.clone()) }]);
        assert_eq!(replies.recv_timeout(Duration::from_secs(20)).unwrap().thumbnail.unwrap().size, (300, 200));
        assert_eq!(fs::read(cached_path(folder.path(), &address)).unwrap(), jpeg(300, 200));
        assert_eq!(server.served(), 1);
    }

    #[test]
    fn what_is_not_a_picture_comes_back_as_a_problem() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("broken.jpg");
        fs::write(&path, b"not a picture").unwrap();
        let (thumbnails, replies) = spawn(folder.path().join("cache"), || {});
        thumbnails.want(vec![Wanted { key: "b".to_owned(), source: Source::File { path, version: "b".to_owned() } }]);
        assert!(replies.recv_timeout(Duration::from_secs(20)).unwrap().thumbnail.is_err());
    }

    #[test]
    fn thumbnails_not_shown_for_long_go_from_the_cache_and_one_read_back_stays() {
        let cache = tempfile::tempdir().unwrap();
        let long_ago = SystemTime::now() - Duration::from_secs(90 * 24 * 60 * 60);
        for name in ["old", "used", "new"] {
            fs::write(cache.path().join(name), jpeg(4, 4)).unwrap();
        }
        for name in ["old", "used"] {
            fs::File::options().write(true).open(cache.path().join(name)).unwrap().set_modified(long_ago).unwrap();
        }
        touch(&cache.path().join("used"));
        prune(cache.path(), KEPT_FOR);
        let mut left: Vec<String> = fs::read_dir(cache.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["new", "used"]);
    }

    #[test]
    fn the_same_source_is_kept_under_the_same_name() {
        let cache = Path::new("/c");
        assert_eq!(cached_path(cache, "a"), cached_path(cache, "a"));
        assert_ne!(cached_path(cache, "a"), cached_path(cache, "b"));
    }
}
