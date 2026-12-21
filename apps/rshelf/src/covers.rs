//! The thread that brings covers in: from the cache folder when one was
//! fetched before, else from its address, saved to the cache for next time.
//! As rView's loader does, the window sends the covers it wants, those on
//! screen first, and a newer list replaces the queue, so scrolling past a
//! hundred cards fetches only where the grid stopped.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

/// Covers are shrunk to this many pixels wide, enough for a card on a
/// screen scaled twice.
pub const WIDTH: u32 = 360;

pub struct Cover {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

pub struct Reply {
    pub url: String,
    pub cover: Result<Cover, String>,
}

pub fn spawn(cache: PathBuf, wake: impl Fn() + Send + 'static) -> (Sender<Vec<String>>, Receiver<Reply>) {
    let (requests, inbox) = channel::<Vec<String>>();
    let (outbox, replies) = channel();
    thread::spawn(move || {
        let config = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build();
        let agent: ureq::Agent = config.into();
        let mut wanted = VecDeque::new();
        loop {
            let first = if wanted.is_empty() {
                match inbox.recv() {
                    Ok(list) => Some(list),
                    Err(_) => return,
                }
            } else {
                None
            };
            if let Some(list) = first.into_iter().chain(inbox.try_iter()).last() {
                wanted = list.into();
            }
            let Some(url) = wanted.pop_front() else { continue };
            let cover = fetch(&agent, &cache, &url).and_then(|bytes| shrink(&bytes));
            if outbox.send(Reply { url, cover }).is_err() {
                return;
            }
            wake();
        }
    });
    (requests, replies)
}

/// Where a cover's bytes are kept: its address hashed, so any address makes
/// a file name and the same one always the same name.
pub fn cached_path(cache: &Path, url: &str) -> PathBuf {
    // FNV-1a, which unlike std's hasher stays the same between Rust releases.
    let hash =
        url.bytes().fold(0xcbf29ce484222325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3));
    cache.join(format!("{hash:016x}"))
}

fn fetch(agent: &ureq::Agent, cache: &Path, url: &str) -> Result<Vec<u8>, String> {
    let path = cached_path(cache, url);
    if let Ok(bytes) = fs::read(&path) {
        return Ok(bytes);
    }
    let bytes = agent
        .get(url)
        .call()
        .and_then(|mut response| response.body_mut().read_to_vec())
        .map_err(|error| format!("Could not fetch the cover: {error}"))?;
    // A cover that cannot be kept is still shown; it is fetched again next time.
    let beside = path.with_extension("part");
    if fs::create_dir_all(cache).and_then(|()| fs::write(&beside, &bytes)).is_ok() {
        let _ = fs::rename(&beside, &path);
    }
    Ok(bytes)
}

fn shrink(bytes: &[u8]) -> Result<Cover, String> {
    let picture = image::load_from_memory(bytes).map_err(|error| format!("Not a picture: {error}"))?;
    let picture = if picture.width() > WIDTH {
        let height = (u64::from(picture.height()) * u64::from(WIDTH) / u64::from(picture.width())).max(1) as u32;
        picture.resize_exact(WIDTH, height, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    let rgba = picture.to_rgba8();
    Ok(Cover { size: [rgba.width() as usize, rgba.height() as usize], rgba: rgba.into_raw() })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::new(width, height).write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        bytes
    }

    #[test]
    fn a_cached_cover_is_read_from_the_cache_and_shrunk() {
        let cache = tempfile::tempdir().unwrap();
        let url = "https://example.invalid/cover.png";
        fs::write(cached_path(cache.path(), url), png(720, 1044)).unwrap();
        let (requests, replies) = spawn(cache.path().to_owned(), || {});
        requests.send(vec![url.to_owned()]).unwrap();
        let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(reply.url, url);
        assert_eq!(reply.cover.unwrap().size, [360, 522]);
    }

    #[test]
    fn a_cover_that_cannot_be_fetched_comes_back_as_a_problem() {
        let cache = tempfile::tempdir().unwrap();
        let (requests, replies) = spawn(cache.path().to_owned(), || {});
        requests.send(vec!["http://127.0.0.1:9/none.jpg".to_owned()]).unwrap();
        assert!(replies.recv_timeout(Duration::from_secs(30)).unwrap().cover.is_err());
    }

    #[test]
    fn the_same_address_is_kept_under_the_same_name() {
        let cache = Path::new("/c");
        assert_eq!(cached_path(cache, "a"), cached_path(cache, "a"));
        assert_ne!(cached_path(cache, "a"), cached_path(cache, "b"));
    }
}
