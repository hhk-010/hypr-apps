//! The installed apps: on Windows the shell folder the Start menu lists, on
//! Linux the desktop entries every app menu lists.

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(windows)]
mod win32;

#[cfg(target_os = "linux")]
pub use linux::installed;
#[cfg(windows)]
pub use win32::installed;

use crate::item::Item;

/// Menu entries nobody launches from a launcher.
const CLUTTER_PREFIXES: [&str; 2] = ["uninstall", "remove "];

/// Drops uninstallers and exact repeats, and sorts by name.
fn tidy(mut apps: Vec<Item>) -> Vec<Item> {
    apps.retain(|app| !is_clutter(&app.title));
    apps.sort_by_key(|app| (app.title.to_lowercase(), app.target.to_lowercase()));
    apps.dedup_by(|later, earlier| later.target.eq_ignore_ascii_case(&earlier.target));
    apps
}

fn is_clutter(title: &str) -> bool {
    let title = title.to_lowercase();
    CLUTTER_PREFIXES.iter().any(|prefix| title.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidy_sorts_by_name_and_drops_uninstallers_and_repeats() {
        let apps = vec![
            Item::app("Zed", "zed"),
            Item::app("Uninstall Zed", "zed-uninstall"),
            Item::app("alpha", "alpha"),
            Item::app("Remove Alpha", "alpha-remove"),
            Item::app("Zed", "ZED"),
            Item::app("Remote Desktop", "rdp"),
        ];
        let titles: Vec<String> = tidy(apps).into_iter().map(|app| app.title).collect();
        assert_eq!(titles, ["alpha", "Remote Desktop", "Zed"]);
    }

    #[test]
    fn two_apps_sharing_a_name_are_both_kept() {
        let apps = vec![Item::app("Terminal", "terminal-preview"), Item::app("Terminal", "terminal")];
        assert_eq!(tidy(apps).len(), 2);
    }
}
