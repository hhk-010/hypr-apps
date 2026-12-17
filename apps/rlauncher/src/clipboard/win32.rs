//! The clipboard on Windows, which keeps the data itself and tells listening
//! windows when it changes.

pub mod formats;
pub mod system;
pub mod watcher;
