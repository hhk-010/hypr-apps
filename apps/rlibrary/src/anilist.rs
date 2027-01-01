//! AniList, which is the source of the anime and manga records. `sync` is
//! `.claude/scripts/anilist_sync.py` in Rust: it reads hhk's public lists and
//! writes each title's note the way that script does, field for field and
//! byte for byte, so either can run after the other. `save` sends one change
//! to AniList with the account's token and writes the note from AniList's
//! answer, as the sync would have written it.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::edit::{Entry, score_text};
use library::frontmatter::{self, Field, Value};
use library::record::Kind;

pub const API: &str = "https://graphql.anilist.co";

/// The fields the sync owns and rewrites every run; every other key and the
/// body are kept.
pub fn owned(kind: Kind) -> &'static [&'static str] {
    if kind == Kind::Manga { &MANGA } else { &ANIME }
}

const ANIME: [&str; 18] = [
    "type",
    "title",
    "aliases",
    "status",
    "score",
    "progress",
    "episodes",
    "started",
    "finished",
    "repeat",
    "format",
    "season",
    "year",
    "genres",
    "studios",
    "anilist_id",
    "mal_id",
    "cover",
];

const MANGA: [&str; 18] = [
    "type",
    "title",
    "aliases",
    "status",
    "score",
    "progress",
    "chapters",
    "volumes",
    "started",
    "finished",
    "repeat",
    "format",
    "year",
    "genres",
    "author",
    "anilist_id",
    "mal_id",
    "cover",
];

/// The staff roles that make someone a manga's author; the rest translate,
/// letter or assist.
const AUTHORS: [&str; 5] = ["Story & Art", "Story", "Art", "Original Story", "Original Creator"];

/// What both the list and a saved entry are asked for.
fn entry_fields(kind: Kind) -> String {
    let own = match kind {
        Kind::Manga => "chapters volumes staff(perPage: 10, sort: RELEVANCE) { edges { role node { name { full } } } }",
        _ => "episodes season seasonYear studios { edges { isMain node { name } } }",
    };
    format!(
        "
        status
        score(format: POINT_10_DECIMAL)
        progress
        repeat
        startedAt {{ year month day }}
        completedAt {{ year month day }}
        media {{
          id idMal type format {own}
          title {{ romaji english native }}
          startDate {{ year }}
          genres
          coverImage {{ extraLarge large }}
        }}"
    )
}

/// AniList's name for a kind's list.
fn media_type(kind: Kind) -> &'static str {
    if kind == Kind::Manga { "MANGA" } else { "ANIME" }
}

fn list_query(kind: Kind) -> String {
    let (list, entry) = (media_type(kind), entry_fields(kind));
    format!(
        "query ($user: String, $chunk: Int) {{
  MediaListCollection(userName: $user, type: {list}, chunk: $chunk, perChunk: 500) {{
    hasNextChunk
    lists {{ entries {{ {entry} }} }}
  }}
}}"
    )
}

fn save_query(kind: Kind) -> String {
    let entry = entry_fields(kind);
    format!(
        "mutation ($mediaId: Int, $status: MediaListStatus, $scoreRaw: Int, $progress: Int, $repeat: Int,
          $startedAt: FuzzyDateInput, $completedAt: FuzzyDateInput) {{
  SaveMediaListEntry(mediaId: $mediaId, status: $status, scoreRaw: $scoreRaw, progress: $progress,
                     repeat: $repeat, startedAt: $startedAt, completedAt: $completedAt) {{ {entry} }}
}}"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// AniList turned the token down: it is wrong or has run out.
    Refused,
    Said(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::Refused => write!(f, "AniList turned the token down; put a new one in Bitwarden Secrets Manager"),
            Problem::Said(message) => write!(f, "{message}"),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListEntry {
    status: String,
    score: Option<f64>,
    progress: Option<u32>,
    repeat: Option<u32>,
    started_at: Option<FuzzyDate>,
    completed_at: Option<FuzzyDate>,
    media: Media,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Media {
    id: u64,
    id_mal: Option<u64>,
    #[serde(rename = "type")]
    media_type: String,
    format: Option<String>,
    episodes: Option<u32>,
    chapters: Option<u32>,
    volumes: Option<u32>,
    season: Option<String>,
    season_year: Option<i32>,
    title: Titles,
    start_date: Option<FuzzyDate>,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    studios: Studios,
    #[serde(default)]
    staff: Staff,
    cover_image: Covers,
}

#[derive(Debug, Clone, Deserialize)]
struct Titles {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct FuzzyDate {
    year: Option<i32>,
    month: Option<u32>,
    day: Option<u32>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Staff {
    #[serde(default)]
    edges: Vec<StaffEdge>,
}

#[derive(Debug, Clone, Deserialize)]
struct StaffEdge {
    role: Option<String>,
    node: Person,
}

#[derive(Debug, Clone, Deserialize)]
struct Person {
    name: FullName,
}

#[derive(Debug, Clone, Deserialize)]
struct FullName {
    full: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Studios {
    #[serde(default)]
    edges: Vec<StudioEdge>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudioEdge {
    is_main: bool,
    node: Named,
}

#[derive(Debug, Clone, Deserialize)]
struct Named {
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Covers {
    extra_large: Option<String>,
    large: Option<String>,
}

impl FuzzyDate {
    fn date(self) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(self.year?, self.month?, self.day?)
    }
}

/// The vault's name for each of AniList's statuses; an entry with any other is not imported.
fn status_name(status: &str) -> Option<&'static str> {
    Some(match status {
        "CURRENT" => "current",
        "PLANNING" => "planning",
        "COMPLETED" => "completed",
        "PAUSED" => "paused",
        "DROPPED" => "dropped",
        "REPEATING" => "repeating",
        _ => return None,
    })
}

impl ListEntry {
    pub fn anilist_id(&self) -> u64 {
        self.media.id
    }

    pub fn title(&self) -> String {
        let titles = &self.media.title;
        titles.romaji.clone().or_else(|| titles.english.clone()).or_else(|| titles.native.clone()).unwrap_or_default()
    }

    fn year(&self) -> Option<i32> {
        self.media.start_date.and_then(|date| date.year)
    }

    pub fn kind(&self) -> Kind {
        if self.media.media_type == media_type(Kind::Manga) { Kind::Manga } else { Kind::Anime }
    }

    /// The names that wrote or drew a manga, each once, spaces tidied.
    fn authors(&self) -> Vec<String> {
        let mut authors: Vec<String> = Vec::new();
        for edge in &self.media.staff.edges {
            let name = edge.node.name.full.as_deref().unwrap_or_default();
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            let wrote = edge.role.as_deref().is_some_and(|role| AUTHORS.contains(&role));
            if wrote && !name.is_empty() && !authors.contains(&name) {
                authors.push(name);
            }
        }
        authors
    }

    /// The note's fields, in the sync's order.
    pub fn fields(&self) -> Vec<Field> {
        let media = &self.media;
        let title = self.title();
        let mut aliases: Vec<String> = Vec::new();
        for alias in [&media.title.english, &media.title.native].into_iter().flatten() {
            if *alias != title && !aliases.contains(alias) {
                aliases.push(alias.clone());
            }
        }
        let season = match (&media.season, media.season_year) {
            (Some(season), Some(year)) => Some(format!("{year} {}", title_case(season))),
            _ => None,
        };
        let status = status_name(&self.status).unwrap_or_default();
        let number = |number: Option<u32>| number.filter(|number| *number > 0).map(Value::raw);
        let date = |date: Option<FuzzyDate>| date.and_then(FuzzyDate::date).map(Value::raw);
        let studios: Vec<&str> =
            media.studios.edges.iter().filter(|edge| edge.is_main).map(|edge| edge.node.name.as_str()).collect();
        let cover = media.cover_image.extra_large.clone().or_else(|| media.cover_image.large.clone());
        // Every field of either kind; `owned` picks this one's and puts them in order.
        let mut fields = HashMap::from([
            ("type", Some(Value::text(self.kind().name()))),
            ("title", Some(Value::text(&title))),
            ("aliases", Some(Value::texts(&aliases))),
            ("status", Some(Value::text(status))),
            ("score", self.score.filter(|score| *score > 0.0).map(|score| Value::raw(score_text(score)))),
            ("progress", number(self.progress)),
            ("episodes", media.episodes.map(Value::raw)),
            ("chapters", media.chapters.map(Value::raw)),
            ("volumes", media.volumes.map(Value::raw)),
            ("started", date(self.started_at)),
            ("finished", date(self.completed_at)),
            ("repeat", number(self.repeat)),
            ("format", media.format.clone().map(Value::text)),
            ("season", season.map(Value::text)),
            ("year", self.year().map(Value::raw)),
            ("genres", Some(Value::texts(&media.genres))),
            ("studios", Some(Value::texts(&studios))),
            ("author", Some(Value::texts(&self.authors()))),
            ("anilist_id", Some(Value::raw(media.id))),
            ("mal_id", media.id_mal.map(Value::raw)),
            ("cover", cover.map(Value::text)),
        ]);
        owned(self.kind()).iter().map(|&key| (key.to_owned(), fields.remove(key).flatten())).collect()
    }
}

/// `FALL` as Python's `str.title` writes it: `Fall`.
fn title_case(word: &str) -> String {
    let mut characters = word.chars();
    characters
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(characters.flat_map(char::to_lowercase)).collect())
}

pub struct Client {
    agent: ureq::Agent,
    api: String,
    /// How long a 429 waits when AniList names no time.
    pub wait: Duration,
}

impl Client {
    pub fn new(api: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            .build();
        Self { agent: config.into(), api: api.to_owned(), wait: Duration::from_secs(60) }
    }

    /// One GraphQL call; a 429 waits as long as AniList asks, twice at most.
    fn call(&self, query: &str, variables: Json, token: Option<&str>) -> Result<Json, Problem> {
        let body = json!({ "query": query, "variables": variables });
        for attempt in 0..3 {
            let mut request = self
                .agent
                .post(&self.api)
                .header("Content-Type", "application/json")
                .header("Accept", "application/json")
                .header("User-Agent", "rLibrary");
            if let Some(token) = token {
                request = request.header("Authorization", &format!("Bearer {token}"));
            }
            let mut response =
                request.send_json(&body).map_err(|error| Problem::Said(format!("Can't reach AniList: {error}")))?;
            let status = response.status().as_u16();
            if status == 429 && attempt < 2 {
                let named = response.headers().get("Retry-After").and_then(|value| value.to_str().ok()?.parse().ok());
                thread::sleep(named.map_or(self.wait, |seconds: u64| Duration::from_secs(seconds + 1)));
                continue;
            }
            if status == 401 {
                return Err(Problem::Refused);
            }
            let answer: Json = response
                .body_mut()
                .read_json()
                .map_err(|_| Problem::Said(format!("AniList answered {status} without JSON")))?;
            if let Some(errors) = answer.get("errors").and_then(Json::as_array).filter(|errors| !errors.is_empty()) {
                let said: Vec<&str> = errors.iter().filter_map(|error| error["message"].as_str()).collect();
                if said.iter().any(|message| message.contains("Invalid token") || message.contains("Unauthorized")) {
                    return Err(Problem::Refused);
                }
                return Err(Problem::Said(format!("AniList: {}", said.join("; "))));
            }
            // A failure without its reasons, an outage's 500, must not pass for an answer.
            if !(200..300).contains(&status) {
                return Err(Problem::Said(format!("AniList answered {status}")));
            }
            return Ok(answer["data"].clone());
        }
        Err(Problem::Said("AniList is asking to slow down; try again in a minute".to_owned()))
    }

    /// Every entry on `user`'s anime or manga lists, once. One hidden from the
    /// status lists is only in its custom lists, so those count too.
    pub fn list(&self, kind: Kind, user: &str) -> Result<Vec<ListEntry>, Problem> {
        let (mut entries, mut seen) = (Vec::new(), HashSet::new());
        for chunk in 1.. {
            let data = self.call(&list_query(kind), json!({ "user": user, "chunk": chunk }), None)?;
            let page = &data["MediaListCollection"];
            // No list at all is AniList failing, not an empty list: a sync
            // would otherwise say every title had gone.
            if !page.is_object() {
                return Err(Problem::Said("AniList sent no list; try again later".to_owned()));
            }
            for list in page["lists"].as_array().into_iter().flatten() {
                let found: Vec<ListEntry> = serde_json::from_value(list["entries"].clone())
                    .map_err(|error| Problem::Said(format!("AniList's list was not as expected: {error}")))?;
                entries.extend(found.into_iter().filter(|entry| seen.insert(entry.anilist_id())));
            }
            if page["hasNextChunk"].as_bool() != Some(true) {
                break;
            }
        }
        Ok(entries)
    }

    /// Sends what changed from `before` to `entry` for the title `anilist_id`,
    /// and gives back what AniList holds now. Only the changed fields go:
    /// `before` is the note as last synced, and a field sent from it would
    /// undo whatever was changed on AniList since, a score given on the phone.
    pub fn save(
        &self,
        token: &str,
        kind: Kind,
        anilist_id: u64,
        before: &Entry,
        entry: &Entry,
    ) -> Result<ListEntry, Problem> {
        let fuzzy = |date: NaiveDate| {
            use chrono::Datelike;
            json!({ "year": date.year(), "month": date.month(), "day": date.day() })
        };
        let mut variables = json!({ "mediaId": anilist_id });
        if entry.status != before.status
            && let Some(status) = entry.status
        {
            variables["status"] = json!(status.anilist());
        }
        if entry.score != before.score {
            variables["scoreRaw"] = json!(entry.score.map_or(0, |score| (score * 10.0).round() as i64));
        }
        if entry.progress != before.progress {
            variables["progress"] = json!(entry.progress.unwrap_or(0));
        }
        if entry.repeat != before.repeat {
            variables["repeat"] = json!(entry.repeat.unwrap_or(0));
        }
        // A date left out stays as it is on AniList; a change never clears one.
        if entry.started != before.started
            && let Some(started) = entry.started
        {
            variables["startedAt"] = fuzzy(started);
        }
        if entry.finished != before.finished
            && let Some(finished) = entry.finished
        {
            variables["completedAt"] = fuzzy(finished);
        }
        let data = self.call(&save_query(kind), variables, Some(token))?;
        serde_json::from_value(data["SaveMediaListEntry"].clone())
            .map_err(|error| Problem::Said(format!("AniList's answer was not as expected: {error}")))
    }
}

/// Rewrites the note at `path` from `entry`, keeping the keys the sync does
/// not own and the body; true when the file changed.
pub fn write_entry(path: &Path, entry: &ListEntry) -> Result<bool, String> {
    let text = fs::read_to_string(path).map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let (old, body) = frontmatter::split(&text);
    let owned = owned(entry.kind());
    let new =
        frontmatter::note(&frontmatter::compose(&entry.fields(), old.unwrap_or(""), |key| owned.contains(&key)), body);
    if new == text {
        return Ok(false);
    }
    write(path, &new)?;
    Ok(true)
}

/// Writes beside the note and renames onto it, so a crash never leaves half a
/// note. The file beside has a name of its own per process and write, so two
/// copies of rLibrary writing one note never write into the same file.
pub fn write(path: &Path, text: &str) -> Result<(), String> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let number = WRITES.fetch_add(1, Ordering::Relaxed);
    let beside = path.with_extension(format!("md.{}.{number}.rlibrary", std::process::id()));
    fs::write(&beside, text).and_then(|()| fs::rename(&beside, path)).map_err(|error| {
        let _ = fs::remove_file(&beside);
        format!("Could not write {}: {error}", path.display())
    })
}

/// What a sync did, as the script reports it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub unchanged: usize,
    /// Notes whose title AniList changed; the file keeps its name.
    pub renamed: Vec<String>,
    /// Notes of titles no longer on the list, left as they are.
    pub gone: Vec<String>,
}

impl Report {
    pub fn summary(&self) -> String {
        let mut summary = counted(self.created.len(), self.updated.len(), self.unchanged);
        if !self.renamed.is_empty() {
            summary.push_str(&format!("; {} retitled, files not renamed", self.renamed.len()));
        }
        if !self.gone.is_empty() {
            summary.push_str(&format!("; {} no longer listed, left as they are", self.gone.len()));
        }
        summary
    }
}

/// What a sync changed, in few words, since three of them share the status line.
pub fn counted(created: usize, updated: usize, unchanged: usize) -> String {
    match (created, updated) {
        (0, 0) => format!("{unchanged} unchanged"),
        (created, 0) => format!("{created} new"),
        (0, updated) => format!("{updated} updated"),
        (created, updated) => format!("{created} new, {updated} updated"),
    }
}

/// The notes in `folder` that carry an AniList id, by that id.
fn existing(folder: &Path) -> HashMap<u64, PathBuf> {
    let mut found = HashMap::new();
    let mut paths: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
        .collect();
    paths.sort();
    for path in paths {
        let Ok(text) = fs::read_to_string(&path) else { continue };
        let (Some(frontmatter), _) = frontmatter::split(&text) else { continue };
        let id = frontmatter::blocks(frontmatter)
            .into_iter()
            .find(|(key, _)| key == "anilist_id")
            .and_then(|(_, block)| frontmatter::scalar(&block)?.parse().ok());
        if let Some(id) = id {
            found.insert(id, path);
        }
    }
    found
}

/// Mirrors `entries` into `folder`, one note per title, as the script does:
/// notes are matched on `anilist_id`, and nothing is renamed or deleted.
pub fn sync(folder: &Path, entries: &[ListEntry]) -> Result<Report, String> {
    fs::create_dir_all(folder).map_err(|error| format!("Could not make {}: {error}", folder.display()))?;
    let items: Vec<&ListEntry> = entries.iter().filter(|entry| status_name(&entry.status).is_some()).collect();
    let have = existing(folder);
    let stem = |path: &Path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let mut taken: HashSet<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
        .map(|path| stem(&path).to_lowercase())
        .collect();
    // Names two new titles would share get their year.
    let mut counts: HashMap<String, usize> = HashMap::new();
    for item in &items {
        if !have.contains_key(&item.anilist_id()) {
            *counts.entry(frontmatter::safe_name(&item.title()).to_lowercase()).or_default() += 1;
        }
    }
    let mut report = Report::default();
    for item in &items {
        if let Some(path) = have.get(&item.anilist_id()) {
            let text =
                fs::read_to_string(path).map_err(|error| format!("Could not read {}: {error}", path.display()))?;
            let (old, _) = frontmatter::split(&text);
            let old_title = old
                .and_then(|old| frontmatter::blocks(old).into_iter().find(|(key, _)| key == "title"))
                .and_then(|(_, block)| frontmatter::scalar(&block));
            if old_title.is_some_and(|old_title| old_title != item.title()) {
                report.renamed.push(format!("{}: title is now {:?}", stem(path), item.title()));
            }
            match write_entry(path, item)? {
                true => report.updated.push(stem(path)),
                false => report.unchanged += 1,
            }
            continue;
        }
        let mut name = frontmatter::safe_name(&item.title());
        if name.is_empty() {
            name = item.anilist_id().to_string();
        }
        let clashes =
            counts.get(&name.to_lowercase()).copied().unwrap_or(0) > 1 || taken.contains(&name.to_lowercase());
        if clashes && let Some(year) = item.year() {
            name = format!("{name} {year}");
        }
        if taken.contains(&name.to_lowercase()) {
            name = format!("{name} {}", item.anilist_id());
        }
        taken.insert(name.to_lowercase());
        write(&folder.join(format!("{name}.md")), &frontmatter::note(&frontmatter::render(&item.fields()), ""))?;
        report.created.push(name);
    }
    let listed: HashSet<u64> = items.iter().map(|item| item.anilist_id()).collect();
    let mut gone: Vec<String> =
        have.iter().filter(|(id, _)| !listed.contains(id)).map(|(_, path)| stem(path)).collect();
    gone.sort();
    report.gone = gone;
    Ok(report)
}

#[cfg(test)]
pub mod tests {
    use fake_server::{FakeServer, Reply};

    use super::*;

    pub fn entry_json(id: u64, romaji: &str, status: &str, progress: u32) -> Json {
        json!({
            "status": status, "score": 9.5, "progress": progress, "repeat": 0,
            "startedAt": { "year": 2016, "month": 10, "day": 11 },
            "completedAt": { "year": null, "month": null, "day": null },
            "media": {
                "id": id, "idMal": 31646, "type": "ANIME", "format": "TV", "episodes": 22, "season": "FALL", "seasonYear": 2016,
                "title": { "romaji": romaji, "english": "March comes in like a lion", "native": "３月のライオン" },
                "startDate": { "year": 2016 },
                "genres": ["Drama", "Slice of Life"],
                "studios": { "edges": [
                    { "isMain": true, "node": { "name": "Shaft" } },
                    { "isMain": false, "node": { "name": "Aniplex" } }
                ] },
                "coverImage": { "extraLarge": "https://example.com/lion.jpg", "large": null }
            }
        })
    }

    pub fn entry(id: u64, romaji: &str, status: &str, progress: u32) -> ListEntry {
        serde_json::from_value(entry_json(id, romaji, status, progress)).unwrap()
    }

    const WRITTEN: &str = "---\ntype: anime\ntitle: \"3-gatsu no Lion\"\naliases:\n  - March comes in like a lion\n  - \"３月のライオン\"\nstatus: current\nscore: 9.5\nprogress: 5\nepisodes: 22\nstarted: 2016-10-11\nformat: TV\nseason: \"2016 Fall\"\nyear: 2016\ngenres:\n  - Drama\n  - Slice of Life\nstudios:\n  - Shaft\nanilist_id: 21366\nmal_id: 31646\ncover: \"https://example.com/lion.jpg\"\n---\n";

    #[test]
    fn an_entry_becomes_the_fields_the_python_sync_writes() {
        let note = frontmatter::note(&frontmatter::render(&entry(21366, "3-gatsu no Lion", "CURRENT", 5).fields()), "");
        assert_eq!(note, WRITTEN);
    }

    /// AniList's answer for a manga, its staff in full.
    fn manga() -> ListEntry {
        serde_json::from_value(json!({
            "status": "PAUSED", "score": 10, "progress": 205, "repeat": 0, "startedAt": null, "completedAt": null,
            "media": {
                "id": 125828, "idMal": 131334, "type": "MANGA", "format": "MANGA", "chapters": 284, "volumes": 31,
                "title": { "romaji": "SAKAMOTO DAYS", "english": "Sakamoto Days", "native": "SAKAMOTO DAYS" },
                "startDate": { "year": 2020 }, "genres": ["Action"],
                "staff": { "edges": [
                    { "role": "Story & Art", "node": { "name": { "full": "Yuuto  Suzuki" } } },
                    { "role": "Art", "node": { "name": { "full": "Yuuto Suzuki" } } },
                    { "role": "Translator (English)", "node": { "name": { "full": "Camellia Nieh" } } }
                ] },
                "coverImage": { "extraLarge": "https://example.com/s.jpg", "large": null }
            }
        }))
        .unwrap()
    }

    #[test]
    fn a_manga_has_chapters_volumes_and_its_authors_without_the_translators() {
        let note = frontmatter::note(&frontmatter::render(&manga().fields()), "");
        assert_eq!(
            note,
            "---\ntype: manga\ntitle: SAKAMOTO DAYS\naliases:\n  - Sakamoto Days\nstatus: paused\nscore: 10\nprogress: 205\nchapters: 284\nvolumes: 31\nformat: MANGA\nyear: 2020\ngenres:\n  - Action\nauthor:\n  - Yuuto Suzuki\nanilist_id: 125828\nmal_id: 131334\ncover: \"https://example.com/s.jpg\"\n---\n"
        );
    }

    #[test]
    fn each_kind_asks_for_its_own_list_and_fields() {
        let (anime, manga) = (list_query(Kind::Anime), list_query(Kind::Manga));
        assert!(anime.contains("type: ANIME") && anime.contains("episodes") && !anime.contains("chapters"));
        assert!(manga.contains("type: MANGA") && manga.contains("chapters") && !manga.contains("studios"));
        assert!(save_query(Kind::Manga).contains("chapters"));
    }

    #[test]
    fn a_sync_creates_new_notes_and_rewrites_only_the_owned_fields_of_old_ones() {
        let folder = tempfile::tempdir().unwrap();
        let mine =
            WRITTEN.replace("cover:", "mine: kept\ncover:").replace("progress: 5", "progress: 4") + "My words.\n";
        fs::write(folder.path().join("3 gatsu no Lion.md"), &mine).unwrap();
        let entries = [
            entry(21366, "3-gatsu no Lion", "CURRENT", 5),
            entry(1, "Mushishi", "COMPLETED", 26),
            entry(2, "Kino no Tabi", "PLANNING", 0),
        ];
        let report = sync(folder.path(), &entries).unwrap();
        assert_eq!(
            (report.created.clone(), report.updated.clone(), report.unchanged),
            (vec!["Mushishi".to_owned(), "Kino no Tabi".to_owned()], vec!["3 gatsu no Lion".to_owned()], 0)
        );
        assert_eq!(report.summary(), "2 new, 1 updated");
        let lion = fs::read_to_string(folder.path().join("3 gatsu no Lion.md")).unwrap();
        assert_eq!(lion, WRITTEN.strip_suffix("---\n").unwrap().to_owned() + "mine: kept\n---\nMy words.\n");
        let planned = fs::read_to_string(folder.path().join("Kino no Tabi.md")).unwrap();
        assert!(planned.contains("\nstatus: planning\n"), "the planning list is imported");
        let again = sync(folder.path(), &entries).unwrap();
        assert_eq!((again.updated.len(), again.unchanged, again.summary().as_str()), (0, 3, "3 unchanged"));
    }

    #[test]
    fn a_new_anime_whose_name_is_taken_gets_its_year() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("Mushishi.md"), "---\ntype: anime\n---\n").unwrap();
        let report = sync(folder.path(), &[entry(1, "Mushishi", "COMPLETED", 26)]).unwrap();
        assert_eq!(report.created, ["Mushishi 2016"]);
    }

    #[test]
    fn a_retitled_or_unlisted_anime_is_reported_and_its_file_left_where_it_is() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("3 gatsu no Lion.md"), WRITTEN).unwrap();
        fs::write(folder.path().join("Gone.md"), "---\ntype: anime\nanilist_id: 99\n---\n").unwrap();
        let report = sync(folder.path(), &[entry(21366, "Sangatsu no Lion", "CURRENT", 5)]).unwrap();
        assert_eq!(report.renamed.len(), 1);
        assert_eq!(report.gone, ["Gone"]);
        assert!(report.summary().contains("1 retitled"));
        assert!(fs::read_to_string(folder.path().join("Gone.md")).unwrap().contains("anilist_id: 99"));
    }

    #[test]
    fn the_list_is_read_in_chunks_with_each_title_once() {
        let first = json!({ "data": { "MediaListCollection": { "hasNextChunk": true, "lists": [
            { "entries": [entry_json(1, "A", "CURRENT", 1)] },
            { "entries": [entry_json(1, "A", "CURRENT", 1), entry_json(3, "Custom only", "CURRENT", 1)] }
        ] } } });
        let second = json!({ "data": { "MediaListCollection": { "hasNextChunk": false, "lists": [
            { "entries": [entry_json(2, "B", "COMPLETED", 22)] }
        ] } } });
        let server = FakeServer::start(vec![Reply::json(200, first), Reply::json(200, second)]);
        let entries = Client::new(&server.address()).list(Kind::Anime, "hhk01").unwrap();
        assert_eq!(entries.iter().map(ListEntry::anilist_id).collect::<Vec<_>>(), [1, 3, 2]);
        let asked: Json = serde_json::from_str(&server.requests()[1].body).unwrap();
        assert_eq!(
            (asked["variables"]["user"].as_str(), asked["variables"]["chunk"].as_i64()),
            (Some("hhk01"), Some(2))
        );
    }

    #[test]
    fn a_save_sends_only_what_changed_with_the_token_and_reads_back_what_anilist_holds() {
        let saved = json!({ "data": { "SaveMediaListEntry": entry_json(21366, "3-gatsu no Lion", "COMPLETED", 22) } });
        let server = FakeServer::start(vec![Reply::json(200, saved)]);
        let before = Entry {
            status: Some(library::record::Status::Current),
            score: None,
            progress: Some(21),
            started: NaiveDate::from_ymd_opt(2016, 10, 11),
            finished: None,
            repeat: None,
        };
        let entry = Entry {
            status: Some(library::record::Status::Completed),
            progress: Some(22),
            finished: NaiveDate::from_ymd_opt(2026, 12, 22),
            ..before.clone()
        };
        let back = Client::new(&server.address()).save("secret", Kind::Anime, 21366, &before, &entry).unwrap();
        assert_eq!(back.anilist_id(), 21366);
        let request = &server.requests()[0];
        assert_eq!(request.header("Authorization"), Some("Bearer secret"));
        let sent: Json = serde_json::from_str(&request.body).unwrap();
        let variables = &sent["variables"];
        assert_eq!((variables["status"].as_str(), variables["progress"].as_i64()), (Some("COMPLETED"), Some(22)));
        assert_eq!(variables["completedAt"]["month"].as_i64(), Some(12));
        for unchanged in ["scoreRaw", "repeat", "startedAt"] {
            assert!(variables.get(unchanged).is_none(), "{unchanged} is left as AniList has it");
        }
    }

    #[test]
    fn a_score_taken_away_is_sent_as_none() {
        let saved = json!({ "data": { "SaveMediaListEntry": entry_json(21366, "3-gatsu no Lion", "CURRENT", 5) } });
        let server = FakeServer::start(vec![Reply::json(200, saved)]);
        let before =
            Entry { status: None, score: Some(8.0), progress: None, started: None, finished: None, repeat: None };
        let entry = Entry { score: None, ..before.clone() };
        Client::new(&server.address()).save("secret", Kind::Anime, 21366, &before, &entry).unwrap();
        let sent: Json = serde_json::from_str(&server.requests()[0].body).unwrap();
        assert_eq!(sent["variables"]["scoreRaw"].as_i64(), Some(0));
        assert!(sent["variables"].get("progress").is_none());
    }

    #[test]
    fn an_answer_with_no_list_or_a_failing_status_is_a_problem_not_an_empty_list() {
        let none = json!({ "data": { "MediaListCollection": null } });
        let outage = json!({ "data": null });
        let server = FakeServer::start(vec![Reply::json(200, none), Reply::json(500, outage)]);
        let client = Client::new(&server.address());
        assert!(matches!(client.list(Kind::Anime, "hhk01"), Err(Problem::Said(_))));
        assert_eq!(client.list(Kind::Anime, "hhk01").unwrap_err(), Problem::Said("AniList answered 500".to_owned()));
    }

    #[test]
    fn a_turned_down_token_is_told_apart_from_other_answers() {
        let invalid = json!({ "errors": [{ "message": "Invalid token", "status": 400 }], "data": null });
        let other = json!({ "errors": [{ "message": "validation", "status": 400 }], "data": null });
        let server = FakeServer::start(vec![Reply::json(400, invalid), Reply::json(400, other)]);
        let client = Client::new(&server.address());
        let entry = Entry { status: None, score: None, progress: None, started: None, finished: None, repeat: None };
        assert_eq!(client.save("old", Kind::Anime, 1, &entry, &entry).unwrap_err(), Problem::Refused);
        assert_eq!(
            client.save("old", Kind::Anime, 1, &entry, &entry).unwrap_err(),
            Problem::Said("AniList: validation".to_owned())
        );
    }

    #[test]
    fn a_saved_entry_rewrites_the_note_and_keeps_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("3 gatsu no Lion.md");
        fs::write(&path, WRITTEN.replace("cover:", "mine: kept\ncover:") + "Body\n").unwrap();
        assert!(write_entry(&path, &entry(21366, "3-gatsu no Lion", "CURRENT", 6)).unwrap());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("progress: 6\n") && text.contains("mine: kept\n---\nBody\n"));
        assert!(!write_entry(&path, &entry(21366, "3-gatsu no Lion", "CURRENT", 6)).unwrap());
    }

    /// Every anime and manga note in a real vault, written back from its own values as
    /// the sync writes them, comes out byte for byte as the Python sync left it.
    #[test]
    #[ignore = "needs the vault: RLIBRARY_VAULT=~/projects/vault"]
    fn the_vaults_anilist_notes_are_written_back_byte_for_byte() {
        let vault = PathBuf::from(std::env::var_os("RLIBRARY_VAULT").expect("RLIBRARY_VAULT"));
        let raw = [
            "score",
            "progress",
            "episodes",
            "chapters",
            "volumes",
            "started",
            "finished",
            "repeat",
            "year",
            "anilist_id",
            "mal_id",
        ];
        let mut checked = 0;
        let notes = |kind: Kind| {
            let folder = fs::read_dir(vault.join("02 Library").join(kind.folder()));
            folder.into_iter().flatten().map(move |entry| (kind, entry.unwrap().path()))
        };
        for (kind, path) in notes(Kind::Anime).chain(notes(Kind::Manga)) {
            let owned = owned(kind);
            let text = fs::read_to_string(&path).unwrap();
            let (Some(old), body) = frontmatter::split(&text) else { continue };
            let read = frontmatter::read(old);
            let fields: Vec<Field> = owned
                .iter()
                .map(|key| {
                    let value = read.iter().find(|(name, _)| name == key).map(|(_, value)| match value {
                        frontmatter::Read::Many(items) => Value::texts(items),
                        frontmatter::Read::One(one) if raw.contains(key) => Value::raw(one),
                        frontmatter::Read::One(one) => Value::text(one),
                    });
                    (key.to_string(), value)
                })
                .collect();
            let again = frontmatter::note(&frontmatter::compose(&fields, old, |key| owned.contains(&key)), body);
            assert_eq!(again, text, "{}", path.display());
            assert_eq!(frontmatter::note(&frontmatter::merge(old, &[]), body), text, "{}", path.display());
            checked += 1;
        }
        assert!(checked > 0);
        eprintln!("{checked} notes written back unchanged");
    }
}
