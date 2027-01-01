//! The Trash every desktop program shares, as freedesktop.org lays it out:
//! the file goes in `files/`, and where it came from in `info/`, so a file
//! manager or `gio trash --restore` can put it back long after rWalls closed.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::worker::move_file;

/// A file in the Trash, and what is needed to put it back.
#[derive(Debug)]
pub struct Trashed {
    pub from: PathBuf,
    file: PathBuf,
    info: PathBuf,
}

/// Moves `path` into `trash`, under a name nothing there has yet.
pub fn put(trash: &Path, path: &Path) -> Result<Trashed, String> {
    let problem = |error: &dyn std::fmt::Display| format!("Could not delete {}: {error}", path.display());
    let from = std::path::absolute(path).map_err(|error| problem(&error))?;
    fs::symlink_metadata(&from).map_err(|error| problem(&error))?;
    let (files, infos) = (trash.join("files"), trash.join("info"));
    for folder in [&files, &infos] {
        fs::create_dir_all(folder).map_err(|error| problem(&error))?;
    }
    let (file, info) = reserve(&files, &infos, &from).map_err(|error| problem(&error))?;
    let moved = move_file(&from, &file).and_then(|()| {
        // Copied to another disk, but its folder would not let go of it.
        if fs::symlink_metadata(&from).is_ok() {
            let _ = fs::remove_file(&file);
            return Err("its folder cannot be written to".to_owned());
        }
        Ok(())
    });
    match moved {
        Ok(()) => Ok(Trashed { from, file, info }),
        Err(error) => {
            let _ = fs::remove_file(&info);
            Err(problem(&error))
        }
    }
}

/// Puts it back where it was, unless another file has taken its place.
pub fn restore(trashed: &Trashed) -> Result<(), String> {
    let Trashed { from, file, info } = trashed;
    if fs::symlink_metadata(from).is_ok() {
        return Err(format!("Could not put it back: there is another {}", from.display()));
    }
    if fs::symlink_metadata(file).is_err() {
        return Err(format!("{} is no longer in the Trash", from.display()));
    }
    if let Some(folder) = from.parent() {
        fs::create_dir_all(folder).map_err(|error| format!("Could not make the folder: {error}"))?;
    }
    move_file(file, from)?;
    let _ = fs::remove_file(info);
    Ok(())
}

/// Writes the note of where the file came from, which also claims its name:
/// the note is made only if there is none, so two programs never share one.
fn reserve(files: &Path, infos: &Path, from: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    let part = |part: Option<&std::ffi::OsStr>| part.map(|part| part.to_string_lossy().into_owned());
    let stem = part(from.file_stem()).unwrap_or_default();
    let extension = part(from.extension()).map(|extension| format!(".{extension}")).unwrap_or_default();
    let mut number = 1;
    loop {
        let name = if number == 1 { format!("{stem}{extension}") } else { format!("{stem}.{number}{extension}") };
        number += 1;
        let (file, info) = (files.join(&name), infos.join(format!("{name}.trashinfo")));
        if fs::symlink_metadata(&file).is_ok() {
            continue;
        }
        let mut note = match fs::File::options().write(true).create_new(true).open(&info) {
            Ok(note) => note,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let when = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
        if let Err(error) = write!(note, "[Trash Info]\nPath={}\nDeletionDate={when}\n", encoded(from)) {
            let _ = fs::remove_file(&info);
            return Err(error);
        }
        return Ok((file, info));
    }
}

/// A path as the note writes it, escaped like a web address.
fn encoded(path: &Path) -> String {
    let mut text = String::new();
    for byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'/' | b'-' | b'_' | b'.' | b'~' | b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' => text.push(char::from(*byte)),
            _ => text.push_str(&format!("%{byte:02X}")),
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_goes_to_the_trash_with_a_note_of_where_it_was_and_comes_back() {
        let root = tempfile::tempdir().unwrap();
        let (trash, path) = (root.path().join("Trash"), root.path().join("a b+é.jpg"));
        fs::write(&path, b"picture").unwrap();
        let trashed = put(&trash, &path).unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read(trash.join("files/a b+é.jpg")).unwrap(), b"picture");
        let note = fs::read_to_string(trash.join("info/a b+é.jpg.trashinfo")).unwrap();
        let lines: Vec<&str> = note.lines().collect();
        assert_eq!(lines[0], "[Trash Info]");
        assert!(lines[1].starts_with("Path=/") && lines[1].ends_with("/a%20b%2B%C3%A9.jpg"), "{note}");
        assert_eq!(lines[2].len(), "DeletionDate=2027-01-01T00:00:00".len());
        restore(&trashed).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"picture");
        assert_eq!(fs::read_dir(trash.join("info")).unwrap().count(), 0);
        assert!(restore(&trashed).is_err(), "only once");
    }

    #[test]
    fn two_of_one_name_are_both_kept_and_neither_overwrites_a_new_one() {
        let root = tempfile::tempdir().unwrap();
        let (trash, path) = (root.path().join("Trash"), root.path().join("a.jpg"));
        fs::write(&path, b"first").unwrap();
        let first = put(&trash, &path).unwrap();
        fs::write(&path, b"second").unwrap();
        let second = put(&trash, &path).unwrap();
        assert_eq!(fs::read(trash.join("files/a.2.jpg")).unwrap(), b"second");
        fs::write(&path, b"third").unwrap();
        assert!(restore(&second).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"third");
        fs::remove_file(&path).unwrap();
        restore(&first).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first");
    }

    #[test]
    fn a_file_that_is_not_there_leaves_no_note() {
        let root = tempfile::tempdir().unwrap();
        let trash = root.path().join("Trash");
        assert!(put(&trash, &root.path().join("gone.jpg")).unwrap_err().starts_with("Could not delete"));
        assert!(!trash.join("info").exists());
    }
}
