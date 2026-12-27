//! The thread that brings covers in: from the cache folder when one was
//! fetched before, else from its address, kept in the cache for next time if
//! it is a picture (`crates/picture-cache`, shared with rWalls' thumbnails,
//! which also clears out covers not shown for two months). As rView's loader
//! does, the window sends the covers it wants, those on
//! screen first, and a newer list replaces the queue, so scrolling past a
//! hundred cards fetches only where the grid stopped.

use std::collections::VecDeque;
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
        picture_cache::prune(&cache, picture_cache::KEPT_FOR);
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
            let cover = cover(&agent, &cache, &url);
            if outbox.send(Reply { url, cover }).is_err() {
                return;
            }
            wake();
        }
    });
    (requests, replies)
}

/// The cover at `url`, from the cache or else fetched. What is fetched is
/// kept only once it has decoded, so an error page answered with a 200 is
/// asked for again next time rather than kept as a broken cover.
fn cover(agent: &ureq::Agent, cache: &Path, url: &str) -> Result<Cover, String> {
    if let Some(picture) = picture_cache::read(cache, url) {
        return Ok(shrunk(picture));
    }
    let bytes = agent
        .get(url)
        .call()
        .and_then(|mut response| response.body_mut().read_to_vec())
        .map_err(|error| format!("Could not fetch the cover: {error}"))?;
    let picture = image::load_from_memory(&bytes).map_err(|error| format!("Not a picture: {error}"))?;
    picture_cache::keep(cache, url, &bytes);
    Ok(shrunk(picture))
}

fn shrunk(picture: image::DynamicImage) -> Cover {
    let rgba = picture_cache::shrink(picture, WIDTH).into_rgba8();
    Cover { size: [rgba.width() as usize, rgba.height() as usize], rgba: rgba.into_raw() }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Cursor;

    use fake_server::{FakeServer, Reply as Canned};
    use picture_cache::path_of;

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
        fs::write(path_of(cache.path(), url), png(720, 1044)).unwrap();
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
    fn an_answer_that_is_not_a_picture_is_not_kept() {
        let cache = tempfile::tempdir().unwrap();
        let server = FakeServer::start(vec![Canned::json(200, serde_json::json!({ "not": "a picture" }))]);
        let url = format!("{}/cover.jpg", server.address());
        let (requests, replies) = spawn(cache.path().to_owned(), || {});
        requests.send(vec![url.clone()]).unwrap();
        assert!(replies.recv_timeout(Duration::from_secs(10)).unwrap().cover.is_err());
        assert!(!path_of(cache.path(), &url).exists());
    }
}
