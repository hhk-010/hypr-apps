//! The installed apps, read from the same shell folder the Start menu lists:
//! desktop programs and Store apps alike.

use std::ffi::c_void;

use anyhow::Result;
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};

use crate::item::Item;

/// Start menu entries nobody launches from a launcher.
const CLUTTER_PREFIXES: [&str; 2] = ["uninstall", "remove "];

/// Every app, sorted by name. The calling thread must have COM initialised.
pub fn installed() -> Result<Vec<Item>> {
    let entries: IEnumShellItems = unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?
    };
    let mut apps = Vec::new();
    while let Some(entry) = next_entry(&entries) {
        apps.extend(app_item(&entry));
    }
    Ok(tidy(apps))
}

fn next_entry(entries: &IEnumShellItems) -> Option<IShellItem> {
    let mut slot = [None];
    let mut fetched = 0u32;
    unsafe { entries.Next(&mut slot, Some(&mut fetched)) }.ok()?;
    slot[0].take().filter(|_| fetched == 1)
}

/// The name shown to the user, and the id that `shell:AppsFolder\<id>` opens.
fn app_item(entry: &IShellItem) -> Option<Item> {
    let name = display_name(entry, SIGDN_NORMALDISPLAY)?;
    let id = display_name(entry, SIGDN_PARENTRELATIVEPARSING)?;
    Some(Item::app(&name, &id))
}

fn display_name(entry: &IShellItem, form: SIGDN) -> Option<String> {
    unsafe {
        let text = entry.GetDisplayName(form).ok()?;
        let name = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const c_void));
        name.filter(|name| !name.trim().is_empty())
    }
}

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
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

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

    /// Reads the real app list of this PC; every Windows install has these.
    #[test]
    fn this_pc_lists_its_apps_with_ids() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let apps = installed().unwrap();
        assert!(apps.len() > 10, "only {} apps found", apps.len());
        assert!(apps.iter().all(|app| !app.title.is_empty() && !app.target.is_empty()));
        assert!(apps.iter().any(|app| app.title == "Notepad"), "Notepad is missing");
        assert!(apps.windows(2).all(|pair| pair[0].title.to_lowercase() <= pair[1].title.to_lowercase()));
    }
}
