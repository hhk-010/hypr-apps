//! Locking, suspending, restarting, shutting down and signing out, and
//! emptying the bin of deleted files.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win32;

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(windows)]
pub use win32::*;
