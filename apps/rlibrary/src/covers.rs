//! The thread that brings covers in (`library::cover`, shared with rRemote), and
//! clears out those not shown for two months. As rView's loader does, the window sends the covers it wants, those on
//! screen first, and a newer list replaces the queue, so scrolling past a
//! hundred cards fetches only where the grid stopped.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use library::cover;

/// A cover's height for its width, as the vault's Bases cards show them.
pub const COVER_RATIO: f32 = 1.45;

pub struct Cover {
    pub size: [u32; 2],
    /// Blue, green, red and alpha, as GPUI draws pictures.
    pub bgra: Vec<u8>,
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
        let agent = cover::agent();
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
            let cover = cover::picture(&agent, &cache, &url).map(shrunk);
            if outbox.send(Reply { url, cover }).is_err() {
                return;
            }
            wake();
        }
    });
    (requests, replies)
}

fn shrunk(picture: image::DynamicImage) -> Cover {
    let (x, y, width, height) = filling(picture.width(), picture.height());
    let mut rgba = picture.crop_imm(x, y, width, height).into_rgba8();
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Cover { size: [rgba.width(), rgba.height()], bgra: rgba.into_raw() }
}

/// The part of a picture this big that has a card's shape, from its middle, as
/// left, top, width and height. GPUI would draw the rest past the card's edges.
fn filling(width: u32, height: u32) -> (u32, u32, u32, u32) {
    let wanted = ((height as f32 / COVER_RATIO).round() as u32).max(1);
    if width > wanted {
        return ((width - wanted) / 2, 0, wanted, height);
    }
    let wanted = ((width as f32 * COVER_RATIO).round() as u32).clamp(1, height.max(1));
    (0, (height - wanted.min(height)) / 2, width, wanted)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Cursor;
    use std::time::Duration;

    use picture_cache::path_of;

    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::new(width, height).write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        bytes
    }

    #[test]
    fn a_wide_cover_is_cut_at_the_sides_and_a_tall_one_at_the_top_and_bottom() {
        assert_eq!(filling(200, 145), (50, 0, 100, 145));
        assert_eq!(filling(100, 245), (0, 50, 100, 145));
        assert_eq!(filling(100, 145), (0, 0, 100, 145));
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
}
