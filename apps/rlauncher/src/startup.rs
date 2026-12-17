//! Starts rLauncher at sign-in, kept in step with the config.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win32;

#[cfg(target_os = "linux")]
pub use linux::sync;
#[cfg(windows)]
pub use win32::sync;

/// Starts rLauncher without opening its window.
pub const BACKGROUND_FLAG: &str = "--background";
