//! What rLauncher hands to the programs it starts.

#[cfg(windows)]
mod win32;

#[cfg(windows)]
pub use win32::start_fresh;

/// On Hyprland rLauncher asks the compositor to start programs, so they get
/// the session's environment whatever rLauncher itself inherited, and there
/// is nothing to replace.
#[cfg(target_os = "linux")]
pub fn start_fresh() {}
