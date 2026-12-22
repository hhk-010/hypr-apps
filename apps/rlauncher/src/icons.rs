//! Fetches the icon theme's icon for an app or a file. That can be slow, so
//! icons are loaded on their own thread and arrive as events.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

mod linux;

pub use linux::{FOLDER_NAME, OWN_ICON_EXTENSIONS, load};

use crate::events::{UiEvent, UiSender};

/// RGBA with colour already multiplied by alpha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconPixels {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

pub struct IconRequest {
    /// Names the icon in the cache; several items can share one.
    pub key: String,
    /// What to find an icon for: a path, or [`FOLDER_NAME`].
    pub shell_name: String,
}

/// Starts the loader thread. Each request is answered with `UiEvent::Icon`.
pub fn spawn_loader(ui: UiSender) -> Sender<IconRequest> {
    let (requests, queue) = channel::<IconRequest>();
    thread::spawn(move || {
        let mut waiting = Vec::new();
        while let Some(request) = newest_request(&queue, &mut waiting) {
            let pixels = load(&request.shell_name);
            ui.send(UiEvent::Icon { key: request.key, pixels });
        }
    });
    requests
}

/// The request asked for last, since that is the row on screen right now;
/// older ones wait in `waiting`. Blocks while there is nothing to do, and
/// returns `None` once the window is gone and everything is served.
fn newest_request(queue: &Receiver<IconRequest>, waiting: &mut Vec<IconRequest>) -> Option<IconRequest> {
    waiting.extend(queue.try_iter());
    if waiting.is_empty() {
        waiting.extend(queue.recv().ok());
        waiting.extend(queue.try_iter());
    }
    waiting.pop()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(key: &str) -> IconRequest {
        IconRequest { key: key.to_owned(), shell_name: String::new() }
    }

    #[test]
    fn the_newest_request_is_served_first_and_none_is_lost() {
        let (requests, queue) = channel();
        let mut waiting = Vec::new();
        for key in ["first", "second", "third"] {
            requests.send(request(key)).unwrap();
        }
        assert_eq!(newest_request(&queue, &mut waiting).unwrap().key, "third");
        requests.send(request("fourth")).unwrap();
        let mut order = Vec::new();
        drop(requests);
        while let Some(next) = newest_request(&queue, &mut waiting) {
            order.push(next.key);
        }
        assert_eq!(order, ["fourth", "second", "first"]);
    }
}
