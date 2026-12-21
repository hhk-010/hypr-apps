//! The pictures in the wallpaper folder, the newest first, so one just picked
//! from Wallhaven is at the top of the Local tab.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What rWalls can decode and crop, and Noctalia can show.
pub const EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub path: PathBuf,
    pub name: String,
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

/// The pictures directly in `folder`, newest first; a folder that is not
/// there yet has none.
pub fn list(folder: &Path) -> Result<Vec<Picture>, String> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Could not read {}: {error}", folder.display())),
    };
    let mut pictures: Vec<Picture> = entries
        .filter_map(Result::ok)
        .filter(|entry| is_picture(&entry.path()))
        .filter_map(|entry| {
            // Followed, so a link to a picture elsewhere is shown as the picture.
            let metadata = fs::metadata(entry.path()).ok().filter(|metadata| metadata.is_file())?;
            Some(Picture {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: entry.path(),
                modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                bytes: metadata.len(),
            })
        })
        .collect();
    pictures.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    Ok(pictures)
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
    fn a_folder_not_made_yet_has_no_pictures() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(list(&folder.path().join("Wallpapers")), Ok(Vec::new()));
    }
}
