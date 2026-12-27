//! The records rLibrary shows: one note per anime, manga, book, game,
//! movie or series in the vault's `03 Library/`, read from its frontmatter as `.claude/schema.md`
//! describes it. Reading never changes a note.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::NaiveDate;

use crate::frontmatter::{self, Read};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Anime,
    Manga,
    Book,
    Game,
    Movie,
    Series,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Anime, Kind::Manga, Kind::Book, Kind::Game, Kind::Movie, Kind::Series];

    pub fn of(name: &str) -> Option<Self> {
        Kind::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// Its folder in the vault's `03 Library`.
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Anime => "Anime",
            Kind::Manga => "Manga",
            Kind::Book => "Books",
            Kind::Game => "Games",
            Kind::Movie => "Movies",
            Kind::Series => "Series",
        }
    }

    /// AniList is its source, so a change goes there before the note.
    pub fn on_anilist(self) -> bool {
        matches!(self, Kind::Anime | Kind::Manga)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Anime => "anime",
            Kind::Manga => "manga",
            Kind::Book => "book",
            Kind::Game => "game",
            Kind::Movie => "movie",
            Kind::Series => "series",
        }
    }

    /// The field that holds how far there is to go: episodes, chapters or pages.
    pub fn total_field(self) -> Option<&'static str> {
        match self {
            Kind::Anime | Kind::Series => Some("episodes"),
            Kind::Manga => Some("chapters"),
            Kind::Book => Some("pages"),
            Kind::Game | Kind::Movie => None,
        }
    }

    /// What one step of progress is called, for the status line.
    pub fn unit(self) -> &'static str {
        self.total_field().unwrap_or("episodes")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Planning,
    Current,
    Completed,
    Paused,
    Dropped,
    Repeating,
}

impl Status {
    pub const ALL: [Status; 6] =
        [Status::Current, Status::Planning, Status::Completed, Status::Paused, Status::Dropped, Status::Repeating];

    pub fn of(name: &str) -> Option<Self> {
        Status::ALL.into_iter().find(|status| status.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Status::Planning => "planning",
            Status::Current => "current",
            Status::Completed => "completed",
            Status::Paused => "paused",
            Status::Dropped => "dropped",
            Status::Repeating => "repeating",
        }
    }

    /// AniList's name for it.
    pub fn anilist(self) -> &'static str {
        match self {
            Status::Planning => "PLANNING",
            Status::Current => "CURRENT",
            Status::Completed => "COMPLETED",
            Status::Paused => "PAUSED",
            Status::Dropped => "DROPPED",
            Status::Repeating => "REPEATING",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub path: PathBuf,
    pub kind: Kind,
    pub title: String,
    pub aliases: Vec<String>,
    pub status: Option<Status>,
    pub score: Option<f64>,
    pub progress: Option<u32>,
    /// Episodes, chapters or pages, whichever the kind counts.
    pub total: Option<u32>,
    pub started: Option<NaiveDate>,
    pub finished: Option<NaiveDate>,
    pub repeat: Option<u32>,
    pub year: Option<i32>,
    pub cover: Option<String>,
    /// AniList's id, which an anime's or manga's changes go to.
    pub anilist_id: Option<u64>,
    /// Steam's id, which starts the game.
    pub steam_appid: Option<u64>,
    /// A few more words for the status line: format, author, platform, hours.
    pub details: Vec<String>,
}

impl Record {
    /// The record in `text`, a note at `path`; `None` when it is not one.
    pub fn parse(path: &Path, text: &str) -> Option<Self> {
        let (Some(frontmatter), _) = frontmatter::split(text) else { return None };
        let fields = frontmatter::read(frontmatter);
        let get = |key: &str| fields.iter().find(|(name, _)| name == key).map(|(_, value)| value);
        let one = |key: &str| get(key).and_then(Read::one).map(str::trim).filter(|text| !text.is_empty());
        let many = |key: &str| get(key).map(Read::many).unwrap_or_default();
        let number = |key: &str| one(key).and_then(|text| text.parse::<u32>().ok());
        let date = |key: &str| one(key).and_then(|text| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok());
        let kind = Kind::of(one("type")?)?;
        let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let mut details = Vec::new();
        details.extend(one("format").map(str::to_owned));
        details.extend(one("season").map(str::to_owned));
        for list in ["author", "director", "creator", "developer", "platform", "studios"] {
            let names = many(list);
            if !names.is_empty() {
                details.push(names.join(", "));
            }
        }
        if let Some(hours) = one("hours") {
            details.push(format!("{hours} h"));
        }
        if let Some(runtime) = one("runtime") {
            details.push(format!("{runtime} min"));
        }
        Some(Self {
            path: path.to_owned(),
            kind,
            title: one("title").map_or(stem, str::to_owned),
            aliases: many("aliases"),
            status: one("status").and_then(Status::of),
            score: one("score").and_then(|text| text.parse().ok()),
            progress: number("progress"),
            total: kind.total_field().and_then(number),
            started: date("started"),
            finished: date("finished"),
            repeat: number("repeat"),
            year: one("year").and_then(|text| text.parse().ok()),
            cover: one("cover").map(str::to_owned),
            anilist_id: one("anilist_id").and_then(|text| text.parse().ok()),
            steam_appid: one("steam_appid").and_then(|text| text.parse().ok()),
            details,
        })
    }

    /// The record as the note at `path` holds it now.
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|error| format!("Could not read {}: {error}", path.display()))?;
        Self::parse(path, &text).ok_or_else(|| format!("{} is no longer a record", path.display()))
    }

    /// Every word a search looks in: the title and the other titles.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.title.as_str()).chain(self.aliases.iter().map(String::as_str))
    }
}

/// The notes as last read, by path, with the time each was last changed, so
/// reading the library again (each time the window comes back) reads only the
/// notes that changed since: some 660 of them otherwise, on the window's thread.
#[derive(Default)]
pub struct Seen(HashMap<PathBuf, (SystemTime, Option<Record>)>);

/// Every record in the vault's library, and the notes that could not be read.
pub fn library(vault: &Path, seen: &mut Seen) -> (Vec<Record>, Vec<String>) {
    let mut records = Vec::new();
    let mut problems = Vec::new();
    let mut now = HashMap::new();
    for kind in Kind::ALL {
        let folder = vault.join("03 Library").join(kind.folder());
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
            .collect();
        paths.sort();
        for path in paths {
            let changed = fs::metadata(&path).and_then(|metadata| metadata.modified()).ok();
            let known = seen.0.remove(&path).filter(|(when, _)| Some(*when) == changed);
            let record = match known {
                Some((_, record)) => record,
                None => match fs::read_to_string(&path) {
                    Ok(text) => Record::parse(&path, &text),
                    Err(error) => {
                        problems.push(format!("{}: {error}", path.display()));
                        continue;
                    }
                },
            };
            records.extend(record.clone());
            if let Some(changed) = changed {
                now.insert(path, (changed, record));
            }
        }
    }
    seen.0 = now;
    (records, problems)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const ANIME: &str = "---\ntype: anime\ntitle: \"3-gatsu no Lion\"\naliases:\n  - March comes in like a lion\nstatus: current\nscore: 9.5\nprogress: 5\nepisodes: 22\nstarted: 2016-10-11\nformat: TV\nseason: \"2016 Fall\"\nyear: 2016\nstudios:\n  - Shaft\nanilist_id: 21366\ncover: \"https://example.com/lion.jpg\"\n---\nMy thoughts.\n";

    pub const BOOK: &str =
        "---\ntype: book\ntitle: Dune\nauthor:\n  - Frank Herbert\nstatus: current\nprogress: 120\npages: 412\n---\n";

    /// A vault with the anime and the book, and a note that is not a record.
    pub fn vault() -> tempfile::TempDir {
        let vault = tempfile::tempdir().unwrap();
        for (folder, name, text) in [
            ("Anime", "3 gatsu no Lion.md", ANIME),
            ("Books", "Dune.md", BOOK),
            ("Books", "Reading list.md", "Just words\n"),
        ] {
            let folder = vault.path().join("03 Library").join(folder);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(name), text).unwrap();
        }
        vault
    }

    #[test]
    fn an_anime_record_is_read_from_its_frontmatter() {
        let record = Record::parse(Path::new("/v/3 gatsu no Lion.md"), ANIME).unwrap();
        assert_eq!(record.kind, Kind::Anime);
        assert_eq!(record.title, "3-gatsu no Lion");
        assert_eq!(record.aliases, ["March comes in like a lion"]);
        assert_eq!(
            (record.status, record.score, record.progress, record.total),
            (Some(Status::Current), Some(9.5), Some(5), Some(22))
        );
        assert_eq!(record.started, NaiveDate::from_ymd_opt(2016, 10, 11));
        assert_eq!(record.anilist_id, Some(21366));
        assert_eq!(record.details, ["TV", "2016 Fall", "Shaft"]);
    }

    #[test]
    fn a_book_counts_pages_and_a_missing_title_is_the_file_name() {
        let record = Record::parse(Path::new("/v/Dune.md"), BOOK).unwrap();
        assert_eq!(
            (record.kind, record.total, record.details.clone()),
            (Kind::Book, Some(412), vec!["Frank Herbert".to_owned()])
        );
        let untitled = Record::parse(Path::new("/v/Celeste.md"), "---\ntype: game\nhours: 31\n---\n").unwrap();
        assert_eq!((untitled.title.as_str(), untitled.details), ("Celeste", vec!["31 h".to_owned()]));
    }

    #[test]
    fn a_manga_counts_chapters_and_a_series_episodes() {
        let manga =
            "---\ntype: manga\nprogress: 205\nchapters: 284\nauthor:\n  - Yuuto Suzuki\nanilist_id: 125828\n---\n";
        let manga = Record::parse(Path::new("/v/SAKAMOTO DAYS.md"), manga).unwrap();
        assert_eq!((manga.kind, manga.total, manga.kind.unit()), (Kind::Manga, Some(284), "chapters"));
        assert_eq!((manga.details, manga.anilist_id), (vec!["Yuuto Suzuki".to_owned()], Some(125828)));
        let series = "---\ntype: series\nepisodes: 62\ncreator:\n  - Vince Gilligan\n---\n";
        let series = Record::parse(Path::new("/v/Breaking Bad.md"), series).unwrap();
        assert_eq!((series.kind, series.total), (Kind::Series, Some(62)));
        assert_eq!(series.details, ["Vince Gilligan"]);
    }

    #[test]
    fn every_kind_is_found_by_its_name() {
        for kind in Kind::ALL {
            assert_eq!(Kind::of(kind.name()), Some(kind));
        }
        assert_eq!(Kind::of("podcast"), None);
    }

    #[test]
    fn notes_that_are_not_media_records_are_not_read() {
        assert_eq!(Record::parse(Path::new("/v/x.md"), "No frontmatter"), None);
        assert_eq!(Record::parse(Path::new("/v/x.md"), "---\ntype: project\n---\n"), None);
        assert_eq!(Record::parse(Path::new("/v/x.md"), "---\ntitle: x\n---\n"), None);
    }

    #[test]
    fn the_library_holds_every_record_in_its_folders() {
        let vault = vault();
        let (records, problems) = library(vault.path(), &mut Seen::default());
        let titles: Vec<&str> = records.iter().map(|record| record.title.as_str()).collect();
        assert_eq!((titles, problems.len()), (vec!["3-gatsu no Lion", "Dune"], 0));
    }

    #[test]
    fn reading_the_library_again_reads_only_the_notes_that_changed() {
        let vault = vault();
        let mut seen = Seen::default();
        library(vault.path(), &mut seen);
        let dune = vault.path().join("03 Library/Books/Dune.md");
        let lion = vault.path().join("03 Library/Anime/3 gatsu no Lion.md");
        // Dune is changed but keeps its time, so it is not read again; the lion's time moves on.
        let kept = fs::metadata(&dune).unwrap().modified().unwrap();
        fs::write(&dune, BOOK.replace("progress: 120", "progress: 121")).unwrap();
        fs::File::options().write(true).open(&dune).unwrap().set_modified(kept).unwrap();
        fs::write(&lion, ANIME.replace("progress: 5", "progress: 6")).unwrap();
        let later = kept + std::time::Duration::from_secs(5);
        fs::File::options().write(true).open(&lion).unwrap().set_modified(later).unwrap();
        let (records, _) = library(vault.path(), &mut seen);
        let progress: Vec<Option<u32>> = records.iter().map(|record| record.progress).collect();
        assert_eq!(progress, [Some(6), Some(120)]);
    }
}
