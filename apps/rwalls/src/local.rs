//! The pictures in the wallpaper folder and the folders in it, the newest
//! first, so one just picked from Wallhaven is at the top of the Local tab.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What rWalls can decode and crop, and Noctalia can show.
pub const EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub path: PathBuf,
    pub name: String,
    /// The folder it is in, inside the wallpaper folder; empty for the
    /// wallpaper folder itself.
    pub folder: String,
    pub modified: SystemTime,
    pub bytes: u64,
}

impl Picture {
    /// What tells this version of the file from an older one, for its
    /// thumbnail's place in the cache.
    pub fn version(&self) -> String {
        let since = self.modified.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
        format!("{}\n{}\n{}", self.path.display(), since.as_nanos(), self.bytes)
    }
}

pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

/// The pictures in `folder` and in the folders directly in it, newest first;
/// a folder that is not there yet has none. One level is enough to sort
/// wallpapers by, and a link back to a folder above cannot send it round.
pub fn list(folder: &Path) -> Result<Vec<Picture>, String> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Could not read {}: {error}", folder.display())),
    };
    let entries: Vec<fs::DirEntry> = entries.filter_map(Result::ok).collect();
    let mut pictures = pictures_among(&entries, "");
    for entry in &entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        // One that cannot be read leaves the others to show. A picture's
        // path fails here at once, as it is no folder.
        if !name.starts_with('.')
            && let Ok(inside) = fs::read_dir(entry.path())
        {
            pictures.extend(pictures_among(&inside.filter_map(Result::ok).collect::<Vec<_>>(), &name));
        }
    }
    pictures.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    Ok(pictures)
}

fn pictures_among(entries: &[fs::DirEntry], folder: &str) -> Vec<Picture> {
    entries
        .iter()
        .filter(|entry| is_picture(&entry.path()))
        .filter_map(|entry| {
            // Followed, so a link to a picture elsewhere is shown as the picture.
            let metadata = fs::metadata(entry.path()).ok().filter(|metadata| metadata.is_file())?;
            Some(Picture {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: entry.path(),
                folder: folder.to_owned(),
                modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                bytes: metadata.len(),
            })
        })
        .collect()
}

/// The folders in the wallpaper folder that hold `pictures`, by name.
pub fn folders(pictures: &[Picture]) -> Vec<&str> {
    let mut folders: Vec<&str> =
        pictures.iter().map(|picture| picture.folder.as_str()).filter(|folder| !folder.is_empty()).collect();
    folders.sort_unstable();
    folders.dedup();
    folders
}

/// The folder `step` on from `shown`, round through all of them together,
/// which is `None`.
pub fn next_folder(folders: &[&str], shown: Option<&str>, step: i32) -> Option<String> {
    let at = shown.and_then(|shown| folders.iter().position(|folder| *folder == shown)).map_or(0, |at| at + 1);
    let next = (at as i64 + i64::from(step)).rem_euclid(folders.len() as i64 + 1) as usize;
    next.checked_sub(1).map(|at| folders[at].to_owned())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn pictures_are_listed_newest_first_and_other_files_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        for (name, age) in [("old.jpg", 30), ("new.PNG", 1), ("middle.webp", 10), ("notes.txt", 0)] {
            let path = folder.path().join(name);
            fs::write(&path, b"x").unwrap();
            fs::File::options().write(true).open(&path).unwrap().set_modified(now - Duration::from_secs(age)).unwrap();
        }
        fs::create_dir(folder.path().join("folder.jpg")).unwrap();
        let names: Vec<String> = list(folder.path()).unwrap().into_iter().map(|picture| picture.name).collect();
        assert_eq!(names, ["new.PNG", "middle.webp", "old.jpg"]);
    }

    #[test]
    fn the_folders_in_it_are_listed_too_one_level_down() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["loose.jpg", "omarchy/a.webp", "ultrawide/b.webp", "omarchy/deep/c.jpg", ".hidden/d.jpg"] {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"x").unwrap();
        }
        fs::create_dir(folder.path().join("empty")).unwrap();
        std::os::unix::fs::symlink(folder.path(), folder.path().join("omarchy/round")).unwrap();
        let pictures = list(folder.path()).unwrap();
        let mut found: Vec<(&str, &str)> =
            pictures.iter().map(|picture| (picture.folder.as_str(), picture.name.as_str())).collect();
        found.sort_unstable();
        assert_eq!(found, [("", "loose.jpg"), ("omarchy", "a.webp"), ("ultrawide", "b.webp")]);
        assert_eq!(folders(&pictures), ["omarchy", "ultrawide"]);
    }

    #[test]
    fn the_folders_go_round_through_all_of_them_together() {
        let folders = ["omarchy", "ultrawide"];
        assert_eq!(next_folder(&folders, None, 1).as_deref(), Some("omarchy"));
        assert_eq!(next_folder(&folders, Some("omarchy"), 1).as_deref(), Some("ultrawide"));
        assert_eq!(next_folder(&folders, Some("ultrawide"), 1), None);
        assert_eq!(next_folder(&folders, None, -1).as_deref(), Some("ultrawide"));
        assert_eq!(next_folder(&folders, Some("gone"), 1).as_deref(), Some("omarchy"));
        assert_eq!(next_folder(&[], None, 1), None);
    }

    #[test]
    fn a_folder_not_made_yet_has_no_pictures() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(list(&folder.path().join("Wallpapers")), Ok(Vec::new()));
    }
}
