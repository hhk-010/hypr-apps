//! Hands things to the system to open: Windows' shell, or on Linux the
//! desktop entries, `xdg-open` and the file manager.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win32;

#[cfg(target_os = "linux")]
pub use linux::{open, open_path, quoted, reveal, shell_command};
#[cfg(windows)]
pub use win32::{apps_folder_name, open, open_path, quoted, reveal, shell_command};
