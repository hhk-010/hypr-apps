//! The two dialogs a viewer uses: picking a file to open, and saying why it
//! stopped, since it may have no console to say it in. Each system draws its
//! own, so the file dialog looks like every other one on the desktop.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win32;

#[cfg(all(target_os = "linux", feature = "file-dialog"))]
pub use linux::pick_file;
#[cfg(target_os = "linux")]
pub use linux::show_error;
#[cfg(all(windows, feature = "file-dialog"))]
pub use win32::pick_file;
#[cfg(windows)]
pub use win32::show_error;

/// The kind of file a dialog asks for.
#[derive(Debug, Clone, Copy)]
pub struct Filter {
    /// The dialog's title, such as "Open a PDF".
    pub title: &'static str,
    /// What the files are called in the dialog's list of types.
    pub name: &'static str,
    /// Extensions in lower case, without the dot.
    pub extensions: &'static [&'static str],
}

impl Filter {
    /// The extensions in lower and upper case, for systems where a filter
    /// tells them apart.
    pub fn both_cases(&self) -> Vec<String> {
        self.extensions.iter().flat_map(|extension| [extension.to_string(), extension.to_uppercase()]).collect()
    }
}

/// Without a console a panic would close the window without a word.
pub fn report_panics(app: &'static str) {
    std::panic::set_hook(Box::new(move |panic| show_error(app, &format!("{app} stopped: {panic}"))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_offers_each_extension_in_both_cases() {
        let filter = Filter { title: "", name: "Pictures", extensions: &["png", "jpg"] };
        assert_eq!(filter.both_cases(), ["png", "PNG", "jpg", "JPG"]);
    }
}
