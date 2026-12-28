//! The terminal rMatrix runs in: taken over at the start and always put back,
//! whether it ends by a key, a signal or a crash.

use std::io::{self, IsTerminal, Write};
use std::sync::OnceLock;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::stdio::{stdin, stdout};
use rustix::termios::{OptionalActions, Termios, tcgetattr, tcgetwinsize, tcsetattr};

/// A screen of its own, no cursor, and no moving to the next line at the end
/// of one, which would scroll the last row.
const TAKE: &[u8] = b"\x1b[?1049h\x1b[?25l\x1b[?7l";
const GIVE_BACK: &[u8] = b"\x1b[?2026l\x1b[0m\x1b[?7h\x1b[?25h\x1b[?1049l";

/// How the terminal was before.
static BEFORE: OnceLock<Termios> = OnceLock::new();

pub struct Terminal(());

impl Terminal {
    pub fn take() -> io::Result<Terminal> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(io::Error::other("it needs a terminal to rain in"));
        }
        let before = tcgetattr(stdin())?;
        let mut raw = before.clone();
        raw.make_raw();
        let _ = BEFORE.set(before);
        // The release build aborts on a panic, so nothing is dropped then.
        let report = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            give_back();
            report(panic);
        }));
        tcsetattr(stdin(), OptionalActions::Flush, &raw)?;
        let terminal = Terminal(());
        terminal.write(TAKE)?;
        Ok(terminal)
    }

    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(bytes)?;
        out.flush()
    }

    /// Its width and height in cells.
    pub fn size(&self) -> io::Result<(usize, usize)> {
        let size = tcgetwinsize(stdout())?;
        Ok((size.ws_col.into(), size.ws_row.into()))
    }

    /// What was typed or answered within `limit`; nothing when that passed or
    /// a signal came.
    pub fn read(&self, limit: Duration) -> io::Result<Vec<u8>> {
        let input = stdin();
        let limit = Timespec::try_from(limit).map_err(io::Error::other)?;
        match poll(&mut [PollFd::new(&input, PollFlags::IN)], Some(&limit)) {
            Ok(0) | Err(Errno::INTR) => return Ok(Vec::new()),
            Ok(_) => {}
            Err(error) => return Err(error.into()),
        }
        let mut bytes = vec![0; 1024];
        match rustix::io::read(input, &mut bytes) {
            // Ready with nothing to read: the terminal is gone.
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(length) => {
                bytes.truncate(length);
                Ok(bytes)
            }
            Err(Errno::INTR) => Ok(Vec::new()),
            Err(error) => Err(error.into()),
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        give_back();
    }
}

/// Nothing here can be helped if it fails: the terminal is gone then.
fn give_back() {
    let mut out = io::stdout().lock();
    let _ = out.write_all(GIVE_BACK).and_then(|()| out.flush());
    if let Some(before) = BEFORE.get() {
        // Flush drops what was typed and not read, so the shell never sees it.
        let _ = tcsetattr(stdin(), OptionalActions::Flush, before);
    }
}
