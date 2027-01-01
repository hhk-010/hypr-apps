//! The Obsidian vault on the phone: which notes there are, what a `[[link]]`
//! leads to, search, the reading list in `todo.md`, the library's records and
//! its Bases. It only reads; what the phone changes goes through `keeper`. A note is asked for by its path, and only the paths found by
//! walking the vault are answered, so no request reaches another file; hidden
//! folders (`.git`, `.obsidian`, `.claude`) are not walked.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use chrono::{Local, NaiveDate};
use library::cover;
use library::frontmatter::{self, Read};
use library::record::{self, Kind, Record, Seen, Status};
use library::shelf::{Shelf, Sort};
use serde::Serialize;

use crate::bases::{self, Around, Base, File};
use crate::markdown::{self, Node, Notes};

/// How long one look at the folder serves: a note and its links are one tap apart.
const KEEP: Duration = Duration::from_secs(3);
/// Search results, more than anyone scrolls through on a phone.
const MOST: usize = 60;
/// Characters of the line a search found.
const LINE: usize = 160;
/// The reading list, kept by the vault's own rules.
const TODO: &str = "todo.md";
/// Where the dashboards are, and the Base that lists the recipes.
const DASHBOARDS: &str = "Dashboards";
const RECIPES: &str = "Recipes.base";
/// How deep notes may show others in them, as two may show each other.
const DEEPEST: usize = 3;
/// JPEG, from 1 to 100: a cover is a few fingers wide.
const QUALITY: u8 = 80;

pub struct Vault {
    folder: PathBuf,
    covers: PathBuf,
    agent: ureq::Agent,
    index: Mutex<Index>,
}

#[derive(Default)]
struct Index {
    at: Option<Instant>,
    /// By path within the vault, with `/` between folders.
    notes: BTreeMap<String, Note>,
    /// The `.base` files' texts, by path.
    bases: BTreeMap<String, String>,
    /// Lower-case names, then other titles, to the paths that have them.
    names: HashMap<String, Vec<String>>,
    aliases: HashMap<String, Vec<String>>,
    records: Vec<Record>,
    seen: Seen,
}

struct Note {
    changed: Option<SystemTime>,
    size: u64,
    name: String,
    aliases: Vec<String>,
    properties: Vec<(String, Read)>,
    text: String,
}

/// A note in a list.
#[derive(Debug, PartialEq, Serialize)]
pub struct Entry {
    note: String,
    name: String,
    folder: String,
    /// The line a search found.
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Subfolder {
    path: String,
    name: String,
    notes: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct Home {
    /// The notes `todo.md` lists as not read yet, and what else it asks for.
    unread: Vec<Vec<Node>>,
    todo: Vec<Vec<Node>>,
    folders: Vec<Subfolder>,
    problem: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Folder {
    folders: Vec<Subfolder>,
    notes: Vec<Entry>,
}

#[derive(Debug, Serialize)]
pub struct Found {
    found: Vec<Entry>,
    /// There are more than are listed.
    more: bool,
}

#[derive(Debug, Serialize)]
pub struct Page {
    name: String,
    folder: String,
    facts: Vec<(String, Vec<Node>)>,
    cover: bool,
    blocks: Vec<Node>,
}

/// A Base, at one of its views.
#[derive(Debug, Serialize)]
pub struct Table {
    name: String,
    folder: String,
    views: Vec<String>,
    view: String,
    blocks: Vec<Node>,
}

/// Where the day's page leads.
#[derive(Debug, Serialize)]
pub struct Ways {
    dashboards: Vec<Entry>,
    recipes: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Library {
    records: Vec<Card>,
}

#[derive(Debug, Serialize)]
struct Card {
    note: String,
    title: String,
    kind: &'static str,
    status: Option<&'static str>,
    score: Option<f64>,
    progress: Option<u32>,
    total: Option<u32>,
    year: Option<i32>,
    cover: bool,
}

impl Vault {
    pub fn new(folder: PathBuf, covers: PathBuf) -> Self {
        Self { folder, covers, agent: cover::agent(), index: Mutex::default() }
    }

    pub fn home(&self) -> Home {
        let index = self.index();
        if index.notes.is_empty() {
            let problem =
                format!("There are no notes in {}. The vault's folder is set in config.toml.", self.folder.display());
            return Home { problem: Some(problem), ..Home::default() };
        }
        let text = index.notes.get(TODO).map(|note| note.text.as_str()).unwrap_or_default();
        let open = |section| {
            let find = |name: &str| index.find(name, TODO);
            open_items(text, section).into_iter().map(|item| markdown::read_line(item, &find)).collect()
        };
        Home { unread: open("to read"), todo: open("to do"), folders: index.folders(""), problem: None }
    }

    pub fn folder(&self, path: &str) -> Option<Folder> {
        let index = self.index();
        let folders = index.folders(path);
        let bases = index.bases.keys().filter(|base| folder_of(base) == path).map(|path| base_entry(path));
        let notes =
            index.notes.iter().filter(|(note, _)| folder_of(note) == path).map(|(path, note)| entry(path, note));
        let notes: Vec<Entry> = bases.chain(notes).collect();
        (!folders.is_empty() || !notes.is_empty()).then_some(Folder { folders, notes })
    }

    pub fn note(&self, path: &str) -> Option<Page> {
        let index = self.index();
        let note = index.notes.get(path)?;
        let inside = Inside { index: &index, from: path, this: path, today: Local::now().date_naive(), depth: 0 };
        let body = frontmatter::split(&note.text).1;
        let has_cover = note.properties.iter().any(|(key, _)| key == "cover");
        // The cover is shown, and the title is the note's name or close to it.
        let facts = note
            .properties
            .iter()
            .filter(|(key, _)| key != "cover" && key != "title")
            .map(|(key, value)| (key.clone(), facts(value).join(", ")))
            .filter(|(_, value)| !value.is_empty())
            .map(|(key, value)| (key, markdown::read_line(&value, &inside)))
            .collect();
        Some(Page {
            name: note.name.clone(),
            folder: folder_of(path).to_owned(),
            facts,
            cover: has_cover && index.record(&self.folder, path).is_some_and(|record| record.cover.is_some()),
            blocks: markdown::read(body, &inside),
        })
    }

    /// The Base at `path`, at the view called `view` or its first.
    pub fn base(&self, path: &str, view: &str) -> Option<Table> {
        let index = self.index();
        let text = index.bases.get(path)?;
        let inside = Inside { index: &index, from: path, this: "", today: Local::now().date_naive(), depth: 0 };
        let Entry { name, folder, .. } = base_entry(path);
        let (views, blocks) = match Base::read(text) {
            Ok(base) => (base.views(), inside.show(&base, Some(view).filter(|view| !view.is_empty()))),
            Err(problem) => (Vec::new(), bases::says(format!("This Base cannot be read: {problem}"))),
        };
        let view = views.iter().find(|name| name.eq_ignore_ascii_case(view)).or(views.first()).cloned();
        Some(Table { name, folder, view: view.unwrap_or_default(), views, blocks })
    }

    pub fn ways(&self) -> Ways {
        let index = self.index();
        let dashboards = index.notes.iter().filter(|(path, _)| folder_of(path) == DASHBOARDS);
        let dashboards = dashboards.map(|(path, note)| entry(path, note)).collect();
        Ways { dashboards, recipes: index.find(RECIPES, "") }
    }

    /// The vault was changed from here: the next look is a fresh one.
    pub fn forget(&self) {
        self.index.lock().unwrap_or_else(PoisonError::into_inner).at = None;
    }

    /// The notes with every word of `query`: in the name or another title
    /// first, one that starts with it before the rest, then in the text.
    pub fn search(&self, query: &str) -> Found {
        let query = query.trim().to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        if words.is_empty() {
            return Found { found: Vec::new(), more: false };
        }
        let index = self.index();
        let has_all = |text: &str| words.iter().all(|word| text.contains(word));
        let mut found: Vec<(u8, Entry)> = Vec::new();
        for (path, note) in &index.notes {
            let names: Vec<String> =
                std::iter::once(&note.name).chain(&note.aliases).map(|name| name.to_lowercase()).collect();
            if names.iter().any(|name| has_all(name)) {
                found.push((u8::from(!names.iter().any(|name| name.starts_with(&query))), entry(path, note)));
                continue;
            }
            let body = frontmatter::split(&note.text).1;
            if has_all(&body.to_lowercase()) {
                found.push((2, Entry { line: line_with(body, &words), ..entry(path, note) }));
            }
        }
        found.sort_by_key(|(rank, _)| *rank);
        let more = found.len() > MOST;
        Found { found: found.into_iter().take(MOST).map(|(_, entry)| entry).collect(), more }
    }

    /// The library's records, by rLibrary's own filters and sorts. A word that
    /// is none of theirs is no filter.
    pub fn library(&self, kind: &str, status: &str, sort: &str, query: &str) -> Library {
        let index = self.index();
        let sort = [Sort::Date, Sort::Score, Sort::Title, Sort::Year].into_iter().find(|by| by.name() == sort);
        let shelf = Shelf {
            kind: Kind::of(kind),
            status: Status::of(status),
            sort: sort.unwrap_or(Sort::Date),
            query: query.to_owned(),
            ..Shelf::default()
        };
        let card = |record: &Record| {
            Some(Card {
                note: within(&self.folder, &record.path)?,
                title: record.title.clone(),
                kind: record.kind.name(),
                status: record.status.map(Status::name),
                score: record.score,
                progress: record.progress,
                total: record.total,
                year: record.year,
                cover: record.cover.is_some(),
            })
        };
        let shown = shelf.shown(&index.records);
        Library { records: shown.into_iter().filter_map(|at| card(&index.records[at])).collect() }
    }

    /// A record's cover as a JPEG, fetched if rLibrary has not kept it yet. The
    /// address is the record's own, never one that is asked for.
    pub fn cover(&self, path: &str) -> Option<Result<Vec<u8>, String>> {
        let url = self.index().record(&self.folder, path)?.cover.clone()?;
        // The lock is gone by here: a slow fetch holds up nothing else.
        Some(cover::picture(&self.agent, &self.covers, &url).and_then(|picture| {
            let mut bytes = Cursor::new(Vec::new());
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, QUALITY);
            picture.into_rgb8().write_with_encoder(encoder).map_err(|error| error.to_string())?;
            Ok(bytes.into_inner())
        }))
    }

    /// The notes as they are now, or were a moment ago.
    fn index(&self) -> MutexGuard<'_, Index> {
        let mut index = self.index.lock().unwrap_or_else(PoisonError::into_inner);
        if index.at.is_none_or(|at| at.elapsed() >= KEEP) {
            index.look(&self.folder);
        }
        index
    }
}

/// The vault as a note sees it: its links, what it embeds, and its Bases.
struct Inside<'a> {
    index: &'a Index,
    /// The note that is read, whose links start from it.
    from: &'a str,
    /// The note that is open, which is `this` in every Base it shows.
    this: &'a str,
    today: NaiveDate,
    depth: usize,
}

impl Inside<'_> {
    fn show(&self, base: &Base, view: Option<&str>) -> Vec<Node> {
        let files: Vec<File> = self.index.notes.iter().map(|(path, note)| note.file(path)).collect();
        let this = self.index.notes.get_key_value(self.this).map(|(path, note)| note.file(path));
        base.show(view, Around { files: &files, this, today: self.today }, self)
    }
}

impl Notes for Inside<'_> {
    fn find(&self, target: &str) -> Option<String> {
        self.index.find(target, self.from)
    }

    fn embed(&self, target: &str) -> Option<Vec<Node>> {
        let path = self.find(target).filter(|_| self.depth < DEEPEST)?;
        let part = target.split_once('#').map(|(_, part)| part.trim());
        if let Some(text) = self.index.bases.get(&path) {
            return Some(self.show(&Base::read(text).ok()?, part));
        }
        let body = frontmatter::split(&self.index.notes.get(&path)?.text).1;
        let text = match part {
            Some(heading) => section(body, heading.rsplit('#').next().unwrap_or(heading))?,
            None => body,
        };
        Some(markdown::read(text, &Inside { from: &path, depth: self.depth + 1, ..*self }))
    }

    fn base(&self, text: &str) -> Option<Vec<Node>> {
        Some(self.show(&Base::read(text).ok()?, None))
    }
}

/// What stands under a heading, up to the next one as high. The heading itself
/// is left out: what embeds it has one of its own.
fn section<'a>(text: &'a str, heading: &str) -> Option<&'a str> {
    let level = |line: &str| {
        let level = line.bytes().take_while(|byte| *byte == b'#').count();
        ((1..=6).contains(&level) && line[level..].starts_with(' ')).then_some(level)
    };
    let (mut at, mut fenced, mut found) = (0, false, None);
    for line in text.split_inclusive('\n') {
        fenced ^= line.trim_start().starts_with("```");
        if let Some(high) = level(line).filter(|_| !fenced) {
            match found {
                Some((start, top)) if high <= top => return Some(&text[start..at]),
                None if line[high..].trim().eq_ignore_ascii_case(heading.trim()) => {
                    found = Some((at + line.len(), high))
                }
                _ => {}
            }
        }
        at += line.len();
    }
    found.map(|(start, _)| &text[start..])
}

impl Note {
    fn file<'a>(&'a self, path: &'a str) -> File<'a> {
        File { path, name: &self.name, properties: &self.properties }
    }
}

impl Index {
    /// Reads the notes that changed since the last look.
    fn look(&mut self, folder: &Path) {
        let mut known = std::mem::take(&mut self.notes);
        self.bases.clear();
        for path in notes_in(folder) {
            let Some(name) = within(folder, &path) else { continue };
            if name.ends_with(".base") {
                // Few and small, so each is read at every look.
                self.bases.extend(fs::read_to_string(&path).ok().map(|text| (name, text)));
                continue;
            }
            let Ok(metadata) = fs::metadata(&path) else { continue };
            let (changed, size) = (metadata.modified().ok(), metadata.len());
            let same = known.remove(&name).filter(|note| note.changed == changed && note.size == size);
            let note = same.or_else(|| read(&path, changed, size));
            self.notes.extend(note.map(|note| (name, note)));
        }
        self.names.clear();
        self.aliases.clear();
        for (path, note) in &self.notes {
            self.names.entry(note.name.to_lowercase()).or_default().push(path.clone());
            for alias in &note.aliases {
                self.aliases.entry(alias.to_lowercase()).or_default().push(path.clone());
            }
        }
        // A link names a Base with its extension.
        for path in self.bases.keys() {
            let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
            self.names.entry(name).or_default().push(path.clone());
        }
        self.records = record::library(folder, &mut self.seen).0;
        self.at = Some(Instant::now());
    }

    /// The note `target` names in a link from the note at `from`: by its path
    /// or the end of it, its name, or another title. Of several, the one beside
    /// `from`, else the one nearest the top, as Obsidian does.
    fn find(&self, target: &str, from: &str) -> Option<String> {
        let target = target.split('#').next().unwrap_or_default().trim().trim_start_matches('/').to_lowercase();
        let target = target.strip_suffix(".md").unwrap_or(&target);
        let name = target.rsplit('/').next().filter(|name| !name.is_empty())?;
        let ends_so = |path: &&String| {
            let path = path.to_lowercase();
            let path = path.strip_suffix(".md").unwrap_or(&path);
            path.strip_suffix(target).is_some_and(|before| before.is_empty() || before.ends_with('/'))
        };
        let named: Vec<&String> = self.names.get(name).into_iter().flatten().filter(ends_so).collect();
        let named = if named.is_empty() { self.aliases.get(target).into_iter().flatten().collect() } else { named };
        named
            .into_iter()
            .min_by_key(|path| (folder_of(path) != folder_of(from), path.matches('/').count(), path.len()))
            .cloned()
    }

    fn record(&self, folder: &Path, path: &str) -> Option<&Record> {
        self.records.iter().find(|record| within(folder, &record.path).as_deref() == Some(path))
    }

    /// The folders right inside `path` (the vault itself is ""), with how many
    /// notes each holds, those in its own folders included.
    fn folders(&self, path: &str) -> Vec<Subfolder> {
        let mut folders: BTreeMap<&str, usize> = BTreeMap::new();
        for note in self.notes.keys() {
            let inside = if path.is_empty() {
                Some(note.as_str())
            } else {
                note.strip_prefix(path).and_then(|rest| rest.strip_prefix('/'))
            };
            if let Some((name, _)) = inside.and_then(|inside| inside.split_once('/')) {
                *folders.entry(name).or_default() += 1;
            }
        }
        let path_of = |name: &str| if path.is_empty() { name.to_owned() } else { format!("{path}/{name}") };
        folders
            .into_iter()
            .map(|(name, notes)| Subfolder { path: path_of(name), name: name.to_owned(), notes })
            .collect()
    }
}

/// Every Markdown file and Base under `folder`, hidden ones and links to elsewhere left out.
fn notes_in(folder: &Path) -> Vec<PathBuf> {
    let mut notes = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            // The type of a symlink is a symlink, so none is followed.
            match entry.file_type() {
                _ if name.to_string_lossy().starts_with('.') => {}
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind)
                    if kind.is_file()
                        && path.extension().is_some_and(|extension| extension == "md" || extension == "base") =>
                {
                    notes.push(path);
                }
                _ => {}
            }
        }
    }
    notes
}

fn read(path: &Path, changed: Option<SystemTime>, size: u64) -> Option<Note> {
    let text = fs::read_to_string(path).ok()?;
    let properties = frontmatter::split(&text).0.map(frontmatter::read).unwrap_or_default();
    let aliases =
        properties.iter().find(|(key, _)| key == "aliases").map(|(_, value)| value.many()).unwrap_or_default();
    Some(Note { changed, size, name: path.file_stem()?.to_string_lossy().into_owned(), aliases, properties, text })
}

fn within(folder: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(folder).ok()?.to_str().map(str::to_owned)
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn entry(path: &str, note: &Note) -> Entry {
    Entry { note: path.to_owned(), name: note.name.clone(), folder: folder_of(path).to_owned(), line: None }
}

fn base_entry(path: &str) -> Entry {
    let name = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".base").to_owned();
    Entry { note: path.to_owned(), name, folder: folder_of(path).to_owned(), line: None }
}

fn facts(value: &Read) -> Vec<String> {
    match value.one() {
        Some(one) => vec![one.trim().to_owned()],
        None => value.many(),
    }
}

/// The unticked entries under the heading `section` of the reading list.
fn open_items<'a>(text: &'a str, section: &str) -> Vec<&'a str> {
    let mut inside = false;
    let mut items = Vec::new();
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            inside = heading.trim().eq_ignore_ascii_case(section);
        } else if let Some(item) = line.strip_prefix("- [ ] ").filter(|_| inside) {
            items.push(item.trim());
        }
    }
    items
}

/// The line of `text` with the most of `words`, cut around the first of them.
fn line_with(text: &str, words: &[&str]) -> Option<String> {
    let count = |line: &str| {
        let line = line.to_lowercase();
        words.iter().filter(|word| line.contains(**word)).count()
    };
    // `max_by_key` takes the last of equals, and the first line says more.
    let line = text.lines().rev().max_by_key(|line| count(line))?.trim();
    let letters: Vec<char> = line.chars().collect();
    if letters.len() <= LINE {
        return Some(line.to_owned());
    }
    // Lower-casing can change how long a text is, so the place is only about right.
    let lower = line.to_lowercase();
    let at = words.iter().filter_map(|word| lower.find(word)).min().unwrap_or(0);
    let start = lower[..at].chars().count().saturating_sub(LINE / 3).min(letters.len() - LINE);
    let cut: String = letters[start..start + LINE].iter().collect();
    let (before, after) = (if start > 0 { "…" } else { "" }, if start + LINE < letters.len() { "…" } else { "" });
    Some(format!("{before}{}{after}", cut.trim()))
}

#[cfg(test)]
pub mod tests {
    use library::testing::{ANIME, BOOK};
    use serde_json::{Value, json};

    use super::*;

    const TODO_LIST: &str = "# Todo\n\n## To do\n\n- [ ] Turn on `x` · 2026-12-19\n- [x] Done\n\n## To read\n\n- [ ] [[Mounting]] · new\n- [x] [[Dune]] · new\n- [ ] [[Gone]] · new\n";

    /// A vault with notes, records and what must never be read.
    pub fn vault() -> (tempfile::TempDir, Vault) {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("vault");
        for (path, text) in [
            ("todo.md", TODO_LIST),
            (
                "03 Notes/Linux/Mounting.md",
                "---\naliases:\n  - Drives\n---\n# Mounting\nUse `lsblk` first, see [[Dune]].\n",
            ),
            ("03 Notes/Linux/Index.md", "Linux notes\n"),
            ("03 Notes/Music/Index.md", "Music notes\n"),
            ("03 Notes/Music/Scales.md", "[[Index]] and [[Linux/Index]]\n"),
            ("02 Library/Anime/3 gatsu no Lion.md", ANIME),
            ("02 Library/Books/Dune.md", BOOK),
            (".git/secret.md", "lsblk secret\n"),
            (".claude/schema.md", "lsblk secret\n"),
            ("03 Notes/plain.txt", "lsblk secret\n"),
            ("../outside.md", "lsblk secret\n"),
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        std::os::unix::fs::symlink(folder.path().join("outside.md"), root.join("linked.md")).unwrap();
        let vault = Vault::new(root, folder.path().join("covers"));
        (folder, vault)
    }

    fn seen(value: &impl Serialize) -> Value {
        serde_json::to_value(value).unwrap()
    }

    fn names(found: &Found) -> Vec<&str> {
        found.found.iter().map(|entry| entry.name.as_str()).collect()
    }

    #[test]
    fn unread_notes_come_from_the_reading_list() {
        let (_folder, vault) = vault();
        let home = seen(&vault.home());
        assert_eq!(
            home["unread"],
            json!([
                [{"tag": "a", "note": "03 Notes/Linux/Mounting.md", "children": ["Mounting"]}, " · new"],
                [{"tag": "missing", "children": ["Gone"]}, " · new"],
            ])
        );
        assert_eq!(home["todo"], json!([["Turn on ", {"tag": "code", "children": ["x"]}, " · 2026-12-19"]]));
        assert_eq!(home["folders"][1], json!({"path": "03 Notes", "name": "03 Notes", "notes": 4}));
    }

    #[test]
    fn a_vault_that_is_not_there_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let vault = Vault::new(folder.path().join("none"), folder.path().join("covers"));
        assert!(vault.home().problem.unwrap().contains("none"));
    }

    #[test]
    fn only_notes_in_the_vault_can_be_opened() {
        let (_folder, vault) = vault();
        assert!(vault.note("03 Notes/Linux/Mounting.md").is_some());
        for path in [
            "../outside.md",
            "03 Notes/../../outside.md",
            "linked.md",
            ".git/secret.md",
            ".claude/schema.md",
            "03 Notes/plain.txt",
            "/etc/passwd",
            "03 Notes",
            "",
        ] {
            assert!(vault.note(path).is_none(), "{path}");
        }
        assert_eq!(names(&vault.search("secret")), Vec::<&str>::new());
    }

    #[test]
    fn a_link_finds_its_note_by_name_path_or_alias() {
        let (_folder, vault) = vault();
        let index = vault.index();
        let find = |target: &str| index.find(target, "03 Notes/Music/Scales.md");
        assert_eq!(find("mounting").as_deref(), Some("03 Notes/Linux/Mounting.md"));
        assert_eq!(find("Mounting#Drives").as_deref(), Some("03 Notes/Linux/Mounting.md"));
        assert_eq!(find("Drives").as_deref(), Some("03 Notes/Linux/Mounting.md"));
        assert_eq!(find("Index").as_deref(), Some("03 Notes/Music/Index.md"), "the one beside it");
        assert_eq!(find("Linux/Index").as_deref(), Some("03 Notes/Linux/Index.md"));
        assert_eq!(find("03 Notes/Linux/Index.md").as_deref(), Some("03 Notes/Linux/Index.md"));
        assert_eq!(find("nux/Index"), None);
        assert_eq!((find("Nowhere"), find(""), find("#Here")), (None, None, None));
    }

    #[test]
    fn a_title_match_comes_before_a_match_in_the_text() {
        let (_folder, vault) = vault();
        assert_eq!(names(&vault.search("dune")), ["Dune", "Mounting", "todo"]);
        let found = vault.search("LSBLK first");
        assert_eq!(found.found[0].line.as_deref(), Some("Use `lsblk` first, see [[Dune]]."));
        assert_eq!(names(&vault.search("march lion")), ["3 gatsu no Lion"], "by another title");
        assert_eq!(names(&vault.search("  ")), Vec::<&str>::new());
    }

    #[test]
    fn a_long_line_is_cut_around_the_word() {
        let line = format!("{} needle {}", "س".repeat(300), "b".repeat(300));
        let cut = line_with(&line, &["needle"]).unwrap();
        assert!(cut.contains("needle") && cut.starts_with('…') && cut.ends_with('…'));
        assert!(cut.chars().count() <= LINE + 2);
        assert_eq!(line_with("one\ntwo a\ntwo b", &["two"]).as_deref(), Some("two a"));
    }

    #[test]
    fn a_folder_lists_its_folders_and_notes() {
        let (_folder, vault) = vault();
        let notes = seen(&vault.folder("03 Notes").unwrap());
        assert_eq!(notes["folders"][1], json!({"path": "03 Notes/Music", "name": "Music", "notes": 2}));
        assert_eq!(notes["notes"], json!([]));
        let music = vault.folder("03 Notes/Music").unwrap();
        assert_eq!(music.notes.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["Index", "Scales"]);
        assert!(vault.folder("02 Not").is_none() && vault.folder("..").is_none());
    }

    #[test]
    fn a_record_shows_its_facts_and_body() {
        let (_folder, vault) = vault();
        let page = seen(&vault.note("02 Library/Anime/3 gatsu no Lion.md").unwrap());
        assert_eq!((&page["name"], &page["folder"]), (&json!("3 gatsu no Lion"), &json!("02 Library/Anime")));
        assert_eq!(page["cover"], json!(true));
        assert_eq!(page["facts"][0], json!(["type", ["anime"]]));
        assert!(!page["facts"].to_string().contains("example.com"));
        assert_eq!(page["blocks"], json!([{"tag": "p", "children": ["My thoughts."]}]));
    }

    #[test]
    fn the_library_is_filtered_and_sorted_as_rlibrary_does() {
        let (_folder, vault) = vault();
        let titles = |kind, status, sort, query| {
            let library = vault.library(kind, status, sort, query);
            library.records.into_iter().map(|card| card.title).collect::<Vec<_>>()
        };
        assert_eq!(titles("", "", "title", ""), ["3-gatsu no Lion", "Dune"]);
        assert_eq!(titles("book", "", "", ""), ["Dune"]);
        assert_eq!(titles("", "completed", "", ""), Vec::<String>::new());
        assert_eq!(titles("nonsense", "", "", "lion"), ["3-gatsu no Lion"]);
    }

    #[test]
    fn a_cover_comes_from_the_folder_rlibrary_keeps() {
        let (_folder, vault) = vault();
        let lion = "02 Library/Anime/3 gatsu no Lion.md";
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::new(720, 1000).write_to(&mut png, image::ImageFormat::Png).unwrap();
        picture_cache::keep(&vault.covers, "https://example.com/lion.jpg", png.get_ref());
        let jpeg = vault.cover(lion).unwrap().unwrap();
        assert_eq!(image::load_from_memory(&jpeg).unwrap().width(), cover::WIDTH);
        assert!(vault.cover("02 Library/Books/Dune.md").is_none(), "it has none");
        assert!(vault.cover("https://example.com/other.jpg").is_none());
    }

    #[test]
    fn a_dashboard_shows_what_it_embeds() {
        let (_folder, vault) = vault();
        let put = |path: &str, text: &str| {
            let path = vault.folder.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let base = "filters: type == \"book\"\nviews:\n  - type: table\n    name: Ours\n    filters: year == this.year\n    order: [file.name]\n  - type: table\n    name: All\n    order: [file.name]\n";
        put("Dashboards/Books.base", base);
        put(
            "Dashboards/Home.md",
            "---\nyear: 1965\n---\n![[Books.base#Ours]]\n\n![[Part#Two]]\n\n[[Books.base#All|all]]\n",
        );
        put(
            "03 Notes/Part.md",
            "# Part\n## One\nfirst\n## Two\nsecond\n```sh\n# no heading\n```\n### Under\nthird ![[Home]]\n## Three\nfourth\n",
        );
        put("02 Library/Books/Dune.md", "---\ntype: book\nyear: 1965\n---\n");
        put("02 Library/Books/Emma.md", "---\ntype: book\nyear: 1815\n---\n");
        let page = seen(&vault.note("Dashboards/Home.md").unwrap())["blocks"].clone();
        let ours = page[0].to_string();
        assert!(ours.contains("Dune") && !ours.contains("Emma"), "{ours}");
        let part = page[1].to_string();
        assert!(part.contains("second") && part.contains("no heading") && part.contains("third"), "{part}");
        assert!(!part.contains("first") && !part.contains("fourth"), "{part}");
        assert_eq!(
            page[2]["children"],
            json!([{"tag": "a", "note": "Dashboards/Books.base", "kind": "All", "children": ["all"]}])
        );
        let all = seen(&vault.base("Dashboards/Books.base", "all").unwrap());
        assert_eq!(
            (&all["name"], &all["view"], &all["views"]),
            (&json!("Books"), &json!("All"), &json!(["Ours", "All"]))
        );
        assert!(all["blocks"].to_string().contains("Emma"));
        assert!(vault.base("Dashboards/Home.md", "").is_none() && vault.note("Dashboards/Books.base").is_none());
        assert_eq!(seen(&vault.ways())["dashboards"][0]["name"], "Home");
    }

    #[test]
    fn a_changed_note_is_read_again_and_a_deleted_one_goes() {
        let (_folder, vault) = vault();
        assert_eq!(vault.search("lsblk").found.len(), 1);
        fs::write(vault.folder.join("03 Notes/Linux/Index.md"), "lsblk too\n").unwrap();
        fs::remove_file(vault.folder.join("03 Notes/Linux/Mounting.md")).unwrap();
        vault.index.lock().unwrap().at = None;
        assert_eq!(names(&vault.search("lsblk")), ["Index"]);
        assert_eq!(vault.index().find("Drives", ""), None);
    }
}
