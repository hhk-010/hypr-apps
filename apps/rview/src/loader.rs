//! The thread that decodes pictures, so a large photo never holds up the
//! window. The window says which pictures it wants, the one on screen first
//! and then its neighbours; the thread decodes them in that order, and between
//! pictures takes in any newer list, which replaces the old one, so after a
//! quick run of `n` it decodes only where the window stopped. An SVG on screen
//! can also be asked for again at the size it is drawn, which comes first.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use crate::picture::{self, Picture};

pub struct Request {
    /// Counts reloads, so a picture decoded before one is dropped.
    pub generation: u64,
    pub paths: Vec<PathBuf>,
    /// The largest side the graphics card takes, in pixels.
    pub largest: usize,
    /// An SVG to draw again at this many screen pixels, after a zoom.
    pub redraw: Option<(PathBuf, [usize; 2])>,
}

pub struct Reply {
    pub generation: u64,
    pub path: PathBuf,
    pub picture: Result<Picture, String>,
}

/// Starts the thread. `wake` is called after each reply, to have the window
/// look at it. The thread ends when the window drops its sender.
pub fn spawn(wake: impl Fn() + Send + 'static) -> (Sender<Request>, Receiver<Reply>) {
    let (requests, inbox) = channel::<Request>();
    let (outbox, replies) = channel();
    thread::spawn(move || {
        let mut wanted = VecDeque::new();
        let mut redraw = None;
        let (mut generation, mut largest) = (0, 1);
        loop {
            let first = if wanted.is_empty() && redraw.is_none() {
                match inbox.recv() {
                    Ok(request) => Some(request),
                    Err(_) => return,
                }
            } else {
                None
            };
            // Only the newest list counts.
            if let Some(request) = first.into_iter().chain(inbox.try_iter()).last() {
                generation = request.generation;
                largest = request.largest;
                wanted = request.paths.into();
                redraw = request.redraw;
            }
            let (path, picture) = match redraw.take() {
                Some((path, pixels)) => {
                    let picture = picture::draw_vector(&path, pixels, largest);
                    (path, picture)
                }
                None => {
                    let Some(path) = wanted.pop_front() else { continue };
                    let picture = picture::decode(&path, largest);
                    (path, picture)
                }
            };
            if outbox.send(Reply { generation, path, picture }).is_err() {
                return;
            }
            wake();
        }
    });
    (requests, replies)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::Duration;

    use crate::picture::tests::write_picture;

    #[test]
    fn pictures_come_back_in_the_order_asked_with_their_generation() {
        let folder = tempfile::tempdir().unwrap();
        let (first, second) = (folder.path().join("1.png"), folder.path().join("2.png"));
        write_picture(&first, 4, 3);
        write_picture(&second, 5, 2);
        let (requests, replies) = spawn(|| {});
        requests
            .send(Request { generation: 7, paths: vec![second.clone(), first.clone()], largest: 64, redraw: None })
            .unwrap();
        let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!((reply.generation, &reply.path), (7, &second));
        assert_eq!(reply.picture.unwrap().size, [5, 2]);
        let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(reply.path, first);
    }

    #[test]
    fn an_svg_drawn_again_comes_before_the_pictures_still_wanted() {
        let folder = tempfile::tempdir().unwrap();
        let (svg, png) = (folder.path().join("1.svg"), folder.path().join("2.png"));
        crate::picture::tests::write_vector(&svg, 10, 10);
        write_picture(&png, 4, 3);
        let (requests, replies) = spawn(|| {});
        let redraw = Some((svg.clone(), [50, 50]));
        requests.send(Request { generation: 2, paths: vec![png.clone()], largest: 64, redraw }).unwrap();
        let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(reply.path, svg);
        let picture = reply.picture.unwrap();
        assert_eq!((picture.size, picture.image.size), ([10, 10], [50, 50]));
        assert_eq!(replies.recv_timeout(Duration::from_secs(10)).unwrap().path, png);
    }

    #[test]
    fn a_picture_that_will_not_decode_comes_back_as_a_problem() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("missing.png");
        let (requests, replies) = spawn(|| {});
        requests.send(Request { generation: 1, paths: vec![path.clone()], largest: 64, redraw: None }).unwrap();
        let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(reply.path, path);
        assert!(reply.picture.is_err());
    }

    #[test]
    fn the_thread_wakes_the_window_after_each_reply() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("1.png");
        write_picture(&path, 2, 2);
        let (woken, wakes) = channel();
        let (requests, replies) = spawn(move || woken.send(()).unwrap());
        requests.send(Request { generation: 1, paths: vec![path], largest: 64, redraw: None }).unwrap();
        replies.recv_timeout(Duration::from_secs(10)).unwrap();
        wakes.recv_timeout(Duration::from_secs(10)).unwrap();
    }
}
