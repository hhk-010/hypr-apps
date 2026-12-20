//! The thread that decodes pictures, so a large photo never holds up the
//! window. The window says which pictures it wants, the one on screen first
//! and then its neighbours; the thread decodes them in that order, and between
//! pictures takes in any newer list, which replaces the old one, so after a
//! quick run of `n` it decodes only where the window stopped.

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
        let (mut generation, mut largest) = (0, 1);
        loop {
            let first = if wanted.is_empty() {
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
            }
            let Some(path) = wanted.pop_front() else { continue };
            let picture = picture::decode(&path, largest);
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
        requests.send(Request { generation: 7, paths: vec![second.clone(), first.clone()], largest: 64 }).unwrap();
        let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!((reply.generation, &reply.path), (7, &second));
        assert_eq!(reply.picture.unwrap().size, [5, 2]);
        let reply = replies.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(reply.path, first);
    }

    #[test]
    fn a_picture_that_will_not_decode_comes_back_as_a_problem() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("missing.png");
        let (requests, replies) = spawn(|| {});
        requests.send(Request { generation: 1, paths: vec![path.clone()], largest: 64 }).unwrap();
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
        requests.send(Request { generation: 1, paths: vec![path], largest: 64 }).unwrap();
        replies.recv_timeout(Duration::from_secs(10)).unwrap();
        wakes.recv_timeout(Duration::from_secs(10)).unwrap();
    }
}
