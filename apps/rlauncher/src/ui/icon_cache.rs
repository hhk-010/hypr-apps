//! Icons already turned into textures, and requests for the ones still
//! missing.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::Sender;

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

use crate::icons::{FOLDER_NAME, IconPixels, IconRequest, OWN_ICON_EXTENSIONS, app_icon_name};
use crate::item::{Item, ItemKind};

/// Where an icon comes from: `key` names it in the cache and `shell_name` is
/// what the shell is asked about.
#[derive(Debug, PartialEq, Eq)]
pub struct IconSource {
    pub key: String,
    pub shell_name: String,
}

/// Commands have no icon. Files of one type share an icon, so a folder full
/// of PDFs costs a single request. A file without an extension has no type
/// until it is read (a script or a program), so it is asked about on its own.
pub fn source_for_item(item: &Item) -> Option<IconSource> {
    match item.kind {
        ItemKind::App => {
            Some(IconSource { key: format!("app:{}", item.target), shell_name: app_icon_name(&item.target) })
        }
        ItemKind::Folder => Some(IconSource { key: "folder".to_owned(), shell_name: FOLDER_NAME.to_owned() }),
        ItemKind::File => Some(source_for_file(Path::new(&item.target))),
        ItemKind::Command(_)
        | ItemKind::External
        | ItemKind::Web
        | ItemKind::Calculation
        | ItemKind::Status
        | ItemKind::Keyword
        | ItemKind::Hand
        | ItemKind::Login
        | ItemKind::Task
        | ItemKind::NewTask => None,
    }
}

pub fn source_for_file(path: &Path) -> IconSource {
    let extension = path.extension().map(|extension| extension.to_string_lossy().to_lowercase());
    let shell_name = path.to_string_lossy().into_owned();
    let key = match extension {
        Some(extension) if OWN_ICON_EXTENSIONS.contains(&extension.as_str()) => {
            format!("file:{}", shell_name.to_lowercase())
        }
        Some(extension) => format!("type:{extension}"),
        None => format!("file:{}", shell_name.to_lowercase()),
    };
    IconSource { key, shell_name }
}

pub struct IconCache {
    /// `None` while an icon is loading, and for good if there is none.
    textures: HashMap<String, Option<TextureHandle>>,
    requests: Sender<IconRequest>,
}

impl IconCache {
    pub fn new(requests: Sender<IconRequest>) -> Self {
        Self { textures: HashMap::new(), requests }
    }

    /// The icon if it has loaded; the first call for a key requests it.
    pub fn get(&mut self, source: IconSource) -> Option<&TextureHandle> {
        if !self.textures.contains_key(&source.key) {
            self.textures.insert(source.key.clone(), None);
            let _ = self.requests.send(IconRequest { key: source.key.clone(), shell_name: source.shell_name });
        }
        self.textures.get(&source.key)?.as_ref()
    }

    /// Keeps a loaded icon. Without pixels the key simply stays empty.
    pub fn store(&mut self, ctx: &egui::Context, key: String, pixels: Option<IconPixels>) {
        let Some(pixels) = pixels else { return };
        let image = ColorImage::from_rgba_premultiplied([pixels.width, pixels.height], &pixels.rgba);
        let texture = ctx.load_texture(&key, image, TextureOptions::LINEAR);
        self.textures.insert(key, Some(texture));
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc::channel;

    use super::*;
    use crate::item::Command;
    use crate::paths::native;

    fn path(windows_path: &str) -> PathBuf {
        PathBuf::from(native(windows_path))
    }

    #[cfg(windows)]
    #[test]
    fn apps_are_keyed_by_id_and_asked_for_through_the_apps_folder() {
        let source = source_for_item(&Item::app("Notepad", "Microsoft.Notepad!App")).unwrap();
        assert_eq!(source.key, "app:Microsoft.Notepad!App");
        assert_eq!(source.shell_name, r"shell:AppsFolder\Microsoft.Notepad!App");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn apps_are_keyed_and_asked_for_by_their_desktop_entry() {
        let source = source_for_item(&Item::app("Firefox", "/usr/share/applications/firefox.desktop")).unwrap();
        assert_eq!(source.key, "app:/usr/share/applications/firefox.desktop");
        assert_eq!(source.shell_name, "/usr/share/applications/firefox.desktop");
    }

    #[test]
    fn files_of_one_type_share_a_key_whatever_their_case() {
        let first = source_for_file(&path(r"D:\a\Report.PDF"));
        let second = source_for_file(&path(r"D:\b\other.pdf"));
        assert_eq!(first.key, "type:pdf");
        assert_eq!(first.key, second.key);
        assert_eq!(first.shell_name, native(r"D:\a\Report.PDF"));
    }

    #[cfg(windows)]
    #[test]
    fn programs_and_shortcuts_keep_their_own_icon() {
        let program = source_for_file(Path::new(r"D:\Tools\App.exe"));
        let other = source_for_file(Path::new(r"D:\Tools\Other.exe"));
        assert_eq!(program.key, r"file:d:\tools\app.exe");
        assert_ne!(program.key, other.key);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn desktop_entries_keep_their_own_icon() {
        let entry = source_for_file(Path::new("/home/me/Tools/App.desktop"));
        assert_eq!(entry.key, "file:/home/me/tools/app.desktop");
    }

    #[test]
    fn files_without_an_extension_are_each_asked_about() {
        let license = source_for_file(&path(r"D:\a\LICENSE"));
        assert_eq!(license.key, format!("file:{}", native(r"D:\a\LICENSE").to_lowercase()));
        assert_ne!(license.key, source_for_file(&path(r"D:\a\build")).key);
    }

    #[test]
    fn folders_share_an_icon_and_commands_have_none() {
        let folder = source_for_item(&Item::path(&path(r"D:\Docs"), true)).unwrap();
        assert_eq!(folder.key, "folder");
        assert_eq!(source_for_item(&Item::command(Command::Quit)), None);
    }

    #[test]
    fn an_icon_is_requested_once_and_missing_until_it_arrives() {
        let (requests, queue) = channel();
        let mut cache = IconCache::new(requests);
        let source = || source_for_file(&path(r"D:\a.pdf"));
        assert!(cache.get(source()).is_none());
        assert!(cache.get(source()).is_none());
        assert_eq!(queue.try_iter().count(), 1);
    }

    #[test]
    fn a_loaded_icon_is_returned_from_then_on() {
        let (requests, _queue) = channel();
        let mut cache = IconCache::new(requests);
        let ctx = egui::Context::default();
        let pixels = IconPixels { width: 1, height: 1, rgba: vec![9, 9, 9, 255] };
        cache.store(&ctx, "type:pdf".to_owned(), Some(pixels));
        cache.store(&ctx, "type:zip".to_owned(), None);
        assert!(cache.get(source_for_file(&path(r"D:\a.pdf"))).is_some());
    }
}
