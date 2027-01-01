//! The threads that bring thumbnails in, as rLibrary's covers come: from the
//! cache folder when one was made before, else from Wallhaven or the picture
//! itself, kept in the cache for next time under the FNV-1a hash of where it
//! came from (`crates/picture-cache`, shared with rLibrary). The window says which it wants, those on screen first, and a
//! newer list replaces what is still waiting, so paging past a hundred
//! wallpapers fetches only where the grid stopped. A few threads share the
//! list, since Wallhaven answers each thumbnail slowly and the plugin also
//! fetched several at once.

use std::collections::{HashSet, VecDeque};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use image::DynamicImage;

use crate::pairs;

/// Thumbnails are shrunk to this many pixels wide: a tile on a screen scaled
/// twice, and Wallhaven's own are smaller.
pub const WIDTH: u32 = 480;
/// A joined pair's tile is twice as wide.
const PAIR_WIDTH: u32 = 960;
const THREADS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A picture in the wallpaper folder; `version` tells a changed file apart.
    File { path: PathBuf, version: String },
    /// A thumbnail on Wallhaven.
    Web(String),
    /// Two of the folder's pictures joined for a monitor of this size.
    Pair { left: (PathBuf, String), right: (PathBuf, String), size: (u32, u32) },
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
        // Every Wallhaven page browsed and every picture since swept from the
        // folder would otherwise stay in the cache for good.
        thread::spawn(move || picture_cache::prune(&cache, picture_cache::KEPT_FOR));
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

fn make(agent: &ureq::Agent, cache: &Path, source: &Source) -> Result<Thumbnail, String> {
    small(agent, cache, source).map(to_bgra)
}

/// The thumbnail of a picture in the wallpaper folder, for comparing it.
pub fn small_file(agent: &ureq::Agent, cache: &Path, path: &Path, version: String) -> Option<DynamicImage> {
    small(agent, cache, &Source::File { path: path.to_owned(), version }).ok()
}

fn small(agent: &ureq::Agent, cache: &Path, source: &Source) -> Result<DynamicImage, String> {
    match source {
        Source::File { path, version } => kept(cache, version, || {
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
            Ok((picture, bytes))
        }),
        Source::Web(address) => kept(cache, address, || {
            let mut response = agent.get(address).call().map_err(|error| format!("Could not fetch: {error}"))?;
            if response.status() != 200 {
                return Err(format!("Wallhaven answered {}", response.status().as_u16()));
            }
            let bytes = response.body_mut().read_to_vec().map_err(|error| format!("Could not fetch: {error}"))?;
            let picture = image::load_from_memory(&bytes).map_err(|error| format!("Not a picture: {error}"))?;
            Ok((shrink(picture), bytes))
        }),
        // Made from its two halves' thumbnails, which are kept: quick enough to make again each time.
        Source::Pair { left, right, size } => {
            let half = |(path, version): &(PathBuf, String)| {
                small(agent, cache, &Source::File { path: path.clone(), version: version.clone() })
            };
            let height = (u64::from(PAIR_WIDTH) * u64::from(size.1) / u64::from(size.0)).max(1) as u32;
            Ok(DynamicImage::ImageRgb8(pairs::join(&half(left)?, &half(right)?, (PAIR_WIDTH, height))))
        }
    }
}

/// The thumbnail kept in the cache under `from`, or the one `bring` makes,
/// which is kept there as the bytes it gives.
fn kept(
    cache: &Path,
    from: &str,
    bring: impl FnOnce() -> Result<(DynamicImage, Vec<u8>), String>,
) -> Result<DynamicImage, String> {
    if let Some(picture) = picture_cache::read(cache, from) {
        return Ok(shrink(picture));
    }
    let (picture, bytes) = bring()?;
    picture_cache::keep(cache, from, &bytes);
    Ok(picture)
}

fn shrink(picture: DynamicImage) -> DynamicImage {
    picture_cache::shrink(picture, WIDTH)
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
    use std::fs;
    use std::time::Duration;

    use image::{Rgb, RgbImage};
    use picture_cache::path_of as cached_path;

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
}
