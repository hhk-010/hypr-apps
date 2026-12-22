//! The files rView steps through: every picture and video in the folder of
//! the file it opened, in the order a person would sort them, so `photo 2`
//! comes before `photo 10`.

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Pictures rView decodes itself, with the `image` crate.
pub const PICTURES: &[&str] = &[
    "avif", "bmp", "gif", "ico", "jfif", "jpe", "jpeg", "jpg", "pbm", "pgm", "png", "pnm", "ppm", "qoi", "svg", "svgz",
    "tga", "tif", "tiff", "webp",
];

/// Videos, which libmpv plays.
pub const VIDEOS: &[&str] =
    &["3gp", "avi", "flv", "m2ts", "m4v", "mkv", "mov", "mp4", "mpeg", "mpg", "mts", "ogv", "ts", "webm", "wmv"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Video,
}

impl Kind {
    /// What a file is by its extension, or `None` for a file rView skips.
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        if PICTURES.contains(&extension.as_str()) {
            Some(Self::Picture)
        } else if VIDEOS.contains(&extension.as_str()) {
            Some(Self::Video)
        } else {
            None
        }
    }

    /// A file opened on purpose is shown even with an extension rView does
    /// not know; libmpv plays far more kinds of file than are listed here.
    pub fn of_chosen(path: &Path) -> Self {
        Self::of(path).unwrap_or(Self::Video)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    files: Vec<PathBuf>,
    current: usize,
}

impl Folder {
    /// The folder of `path`, at `path`; or, for a folder, its first file.
    pub fn open(path: &Path) -> io::Result<Self> {
        let (folder, chosen) = if path.is_dir() { (path, None) } else { (path.parent().unwrap_or(path), Some(path)) };
        let listed = fs::read_dir(folder)?
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_dir()))
            .map(|entry| entry.path());
        Self::from_files(listed.collect(), chosen).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, format!("no pictures or videos in {}", folder.display()))
        })
    }

    /// The pictures and videos among `files`, sorted, at `chosen`, which is
    /// kept whatever its kind. `None` when nothing is left to show.
    pub fn from_files(files: Vec<PathBuf>, chosen: Option<&Path>) -> Option<Self> {
        let mut files: Vec<PathBuf> =
            files.into_iter().filter(|file| Kind::of(file).is_some() || Some(file.as_path()) == chosen).collect();
        if let Some(chosen) = chosen
            && !files.iter().any(|file| file == chosen)
        {
            files.push(chosen.to_owned());
        }
        // Each name is lowered once, not twice for every comparison.
        let mut keyed: Vec<(String, PathBuf)> = files.into_iter().map(|file| (sort_key(&file), file)).collect();
        keyed.sort_by(|(a, _), (b, _)| natural_order(a, b));
        let files: Vec<PathBuf> = keyed.into_iter().map(|(_, file)| file).collect();
        let current = chosen.and_then(|chosen| files.iter().position(|file| file == chosen)).unwrap_or(0);
        (!files.is_empty()).then_some(Self { files, current })
    }

    pub fn current(&self) -> &Path {
        &self.files[self.current]
    }

    /// Counted from zero.
    pub fn index(&self) -> usize {
        self.current
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Moves `by` files, stopping at either end. Says whether it moved.
    pub fn step(&mut self, by: i32) -> bool {
        let target = (self.current as i64 + i64::from(by)).clamp(0, self.files.len() as i64 - 1) as usize;
        self.go_to(target)
    }

    /// Goes to the file at `index`, counted from zero, or the last one. Says whether it moved.
    pub fn go_to(&mut self, index: usize) -> bool {
        let target = index.min(self.files.len() - 1);
        let moved = target != self.current;
        self.current = target;
        moved
    }

    /// The files near the current one, nearest first and the next before the
    /// previous, to be made ready before they are asked for.
    pub fn around(&self, reach: usize) -> Vec<&Path> {
        let mut near = Vec::new();
        for distance in 1..=reach {
            if let Some(next) = self.files.get(self.current + distance) {
                near.push(next.as_path());
            }
            if let Some(previous) = self.current.checked_sub(distance).and_then(|index| self.files.get(index)) {
                near.push(previous.as_path());
            }
        }
        near
    }
}

fn sort_key(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().to_lowercase()
}

/// Compares names with runs of digits taken as numbers, so `2` sorts before `10`.
pub fn natural_order(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let number = |chars: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();
                    while let Some(digit) = chars.next_if(char::is_ascii_digit) {
                        digits.push(digit);
                    }
                    digits
                };
                let (x, y) = (number(&mut a), number(&mut b));
                let (x_value, y_value) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                // A longer number without its leading zeros is the larger one.
                let order =
                    x_value.len().cmp(&y_value.len()).then_with(|| x_value.cmp(y_value)).then(x.len().cmp(&y.len()));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                a.next();
                b.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(|name| Path::new("pics").join(name)).collect()
    }

    fn names(folder: &Folder) -> Vec<String> {
        folder.files.iter().map(|file| sort_key(file)).collect()
    }

    #[test]
    fn numbers_in_names_sort_by_their_value() {
        let mut names = vec!["photo 10.jpg", "photo 2.jpg", "photo 1.jpg", "Photo 3.jpg", "photo 02.jpg"];
        names.sort_by(|a, b| natural_order(&a.to_lowercase(), &b.to_lowercase()));
        assert_eq!(names, ["photo 1.jpg", "photo 2.jpg", "photo 02.jpg", "Photo 3.jpg", "photo 10.jpg"]);
    }

    #[test]
    fn huge_numbers_still_sort_by_value() {
        assert_eq!(natural_order("a99999999999999999999999", "a100000000000000000000000"), Ordering::Less);
    }

    #[test]
    fn only_pictures_and_videos_are_kept_and_sorted() {
        let folder = Folder::from_files(paths(&["notes.txt", "b.MP4", "a10.png", "a9.jpg"]), None).unwrap();
        assert_eq!(names(&folder), ["a9.jpg", "a10.png", "b.mp4"]);
        assert_eq!(folder.index(), 0);
    }

    #[test]
    fn the_chosen_file_is_current_and_kept_whatever_its_kind() {
        let chosen = Path::new("pics").join("clip.xyz");
        let folder = Folder::from_files(paths(&["a.png", "clip.xyz", "z.png"]), Some(&chosen)).unwrap();
        assert_eq!(names(&folder), ["a.png", "clip.xyz", "z.png"]);
        assert_eq!(folder.current(), chosen);
        assert_eq!(Kind::of_chosen(&chosen), Kind::Video);
    }

    #[test]
    fn a_folder_with_nothing_to_show_gives_none() {
        assert_eq!(Folder::from_files(paths(&["notes.txt"]), None), None);
    }

    #[test]
    fn kinds_go_by_extension_whatever_its_case() {
        assert_eq!(Kind::of(Path::new("a.JPG")), Some(Kind::Picture));
        assert_eq!(Kind::of(Path::new("a.mkv")), Some(Kind::Video));
        assert_eq!(Kind::of(Path::new("a.txt")), None);
        assert_eq!(Kind::of(Path::new("jpg")), None);
    }

    #[test]
    fn steps_stop_at_either_end() {
        let mut folder = Folder::from_files(paths(&["1.png", "2.png", "3.png"]), None).unwrap();
        assert!(folder.step(1));
        assert_eq!(folder.index(), 1);
        assert!(folder.step(5));
        assert_eq!(folder.index(), 2);
        assert!(!folder.step(1), "already at the last file");
        assert!(folder.step(-9));
        assert_eq!(folder.index(), 0);
        assert!(folder.go_to(99));
        assert_eq!(folder.index(), 2);
    }

    #[test]
    fn around_gives_the_nearest_files_next_first() {
        let chosen = Path::new("pics").join("3.png");
        let folder = Folder::from_files(paths(&["1.png", "2.png", "3.png", "4.png"]), Some(&chosen)).unwrap();
        let around: Vec<String> = folder.around(2).into_iter().map(sort_key).collect();
        assert_eq!(around, ["4.png", "2.png", "1.png"]);
    }

    /// The types shared-mime-info gives each extension, its older names
    /// included, since xdg-mime does not know that they mean the same.
    #[test]
    fn the_install_offers_rview_for_every_kind_it_shows() {
        let script = include_str!("../install.sh").replace("\\\n", "");
        let types = script.lines().find_map(|line| line.strip_prefix("types=\"")).unwrap().trim_end_matches('"');
        let offered: Vec<&str> = types.split(';').collect();
        for extension in PICTURES.iter().chain(VIDEOS) {
            let kinds: &[&str] = match *extension {
                "avif" => &["image/avif"],
                "bmp" => &["image/bmp"],
                "gif" => &["image/gif"],
                "ico" => &["image/vnd.microsoft.icon", "image/x-icon"],
                "jfif" | "jpe" | "jpeg" | "jpg" => &["image/jpeg"],
                "pbm" => &["image/x-portable-bitmap"],
                "pgm" => &["image/x-portable-graymap"],
                "png" => &["image/png"],
                "pnm" => &["image/x-portable-anymap"],
                "ppm" => &["image/x-portable-pixmap"],
                "qoi" => &["image/qoi"],
                "svg" => &["image/svg+xml"],
                "svgz" => &["image/svg+xml-compressed"],
                "tga" => &["image/x-tga"],
                "tif" | "tiff" => &["image/tiff"],
                "webp" => &["image/webp"],
                "3gp" => &["video/3gpp"],
                "avi" => &["video/vnd.avi", "video/x-msvideo"],
                "flv" => &["video/x-flv"],
                "m2ts" | "mts" | "ts" => &["video/mp2t"],
                "m4v" => &["video/mp4", "video/x-m4v"],
                "mkv" => &["video/matroska", "video/x-matroska"],
                "mov" => &["video/quicktime"],
                "mp4" => &["video/mp4"],
                "mpeg" | "mpg" => &["video/mpeg"],
                "ogv" => &["video/ogg"],
                "webm" => &["video/webm"],
                "wmv" => &["video/x-ms-wmv"],
                other => panic!("name {other}'s MIME types here and in install.sh"),
            };
            for kind in kinds {
                assert!(offered.contains(kind), "install.sh does not offer rView for {kind} ({extension})");
            }
        }
    }

    #[test]
    fn opening_a_file_lists_its_folder() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["b.png", "a.png", "c.txt"] {
            fs::write(folder.path().join(name), b"").unwrap();
        }
        fs::create_dir(folder.path().join("d.png")).unwrap();
        let opened = Folder::open(&folder.path().join("b.png")).unwrap();
        assert_eq!(names(&opened), ["a.png", "b.png"]);
        assert_eq!(opened.index(), 1);
        let whole = Folder::open(folder.path()).unwrap();
        assert_eq!(whole.current(), folder.path().join("a.png"));
    }
}
