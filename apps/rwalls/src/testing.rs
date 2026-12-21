//! What the tests share: a server for pictures, since the fake server only
//! answers JSON.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

pub struct PictureServer {
    pub address: String,
    served: Arc<AtomicUsize>,
}

impl PictureServer {
    /// Answers every request with `bytes` as a JPEG.
    pub fn start(bytes: Vec<u8>) -> Self {
        Self::serve(bytes, true)
    }

    /// The same, without saying how long the answer is, as some servers do.
    pub fn start_unsized(bytes: Vec<u8>) -> Self {
        Self::serve(bytes, false)
    }

    fn serve(bytes: Vec<u8>, sized: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let served = Arc::new(AtomicUsize::new(0));
        let count = served.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                    line.clear();
                }
                let mut stream = reader.into_inner();
                let length = if sized { format!("content-length: {}\r\n", bytes.len()) } else { String::new() };
                let head = format!("HTTP/1.1 200 OK\r\ncontent-type: image/jpeg\r\n{length}connection: close\r\n\r\n");
                // Counted first, so a test that has its answer sees it counted.
                count.fetch_add(1, Ordering::SeqCst);
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&bytes));
            }
        });
        Self { address, served }
    }

    pub fn served(&self) -> usize {
        self.served.load(Ordering::SeqCst)
    }
}
