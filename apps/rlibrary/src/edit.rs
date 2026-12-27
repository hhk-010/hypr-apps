//! What a change does to a record: a new status, a score, or progress on or
//! back. A change fills in the dates the schema asks for and never clears
//! one: starting sets `started` if it is missing, finishing sets `finished`,
//! and finishing a rewatch counts one more `repeat` instead. This is pure; the
//! window writes the result into the note, or sends an anime's or manga's to AniList.

use chrono::NaiveDate;

use crate::frontmatter::{Field, Value};
use crate::record::{Kind, Record, Status};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edit {
    Status(Status),
    /// 0 to 10; `None` takes the score away.
    Score(Option<f64>),
    /// Episodes, chapters or pages on, or back when negative.
    Progress(i64),
}

/// The fields a change can touch, as they stand after it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub status: Option<Status>,
    pub score: Option<f64>,
    pub progress: Option<u32>,
    pub started: Option<NaiveDate>,
    pub finished: Option<NaiveDate>,
    pub repeat: Option<u32>,
}

impl Entry {
    pub fn of(record: &Record) -> Self {
        Self {
            status: record.status,
            score: record.score,
            progress: record.progress,
            started: record.started,
            finished: record.finished,
            repeat: record.repeat,
        }
    }

    /// The fields to merge into a note: only those that changed, with an
    /// emptied one taken out.
    pub fn fields(&self, before: &Entry) -> Vec<Field> {
        let mut fields = Vec::new();
        let mut set = |key: &str, now: Option<Value>, was: Option<Value>| {
            if now != was {
                fields.push((key.to_owned(), now));
            }
        };
        set(
            "status",
            self.status.map(|status| Value::text(status.name())),
            before.status.map(|status| Value::text(status.name())),
        );
        set("score", self.score.map(score_value), before.score.map(score_value));
        set("progress", self.progress.map(Value::raw), before.progress.map(Value::raw));
        set("started", self.started.map(Value::raw), before.started.map(Value::raw));
        set("finished", self.finished.map(Value::raw), before.finished.map(Value::raw));
        set("repeat", self.repeat.map(Value::raw), before.repeat.map(Value::raw));
        fields
    }
}

/// A score as the sync writes one: a whole number without its `.0`.
pub fn score_value(score: f64) -> Value {
    Value::raw(score_text(score))
}

pub fn score_text(score: f64) -> String {
    if score.fract() == 0.0 { format!("{score:.0}") } else { format!("{score}") }
}

/// A typed score: 0 to 10 with at most one decimal, where 0 or nothing
/// means unscored, as AniList has it.
pub fn parse_score(text: &str) -> Result<Option<f64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let score: f64 = text.parse().map_err(|_| format!("Not a score: {text}"))?;
    if !(0.0..=10.0).contains(&score) {
        return Err(format!("A score is 0 to 10, not {text}"));
    }
    let score = (score * 10.0).round() / 10.0;
    Ok((score > 0.0).then_some(score))
}

/// `record` after `edit`, on `today`; an error says why it cannot be done.
/// The same entry back means there was nothing to change.
pub fn apply(record: &Record, edit: Edit, today: NaiveDate) -> Result<Entry, String> {
    let mut entry = Entry::of(record);
    match edit {
        Edit::Status(status) => set_status(&mut entry, record, status, today),
        Edit::Score(score) => entry.score = score,
        Edit::Progress(steps) => {
            if record.kind.total_field().is_none() {
                return Err(format!("A {} has no episodes, chapters or pages to count", record.kind.name()));
            }
            // AniList's total can be behind the chapters read (360 of 358), and is never a step back.
            let most = record.total.map_or(u32::MAX, |total| total.max(entry.progress.unwrap_or(0)));
            let most = i64::from(most);
            let now = (i64::from(entry.progress.unwrap_or(0)) + steps).clamp(0, most) as u32;
            entry.progress = (now > 0).then_some(now);
            let waiting = matches!(entry.status, None | Some(Status::Planning | Status::Paused | Status::Dropped));
            if steps > 0 && waiting {
                set_status(&mut entry, record, Status::Current, today);
            }
            let watching = matches!(entry.status, Some(Status::Current | Status::Repeating));
            if steps > 0 && watching && record.total.is_some_and(|total| now >= total) {
                set_status(&mut entry, record, Status::Completed, today);
            }
        }
    }
    Ok(entry)
}

fn set_status(entry: &mut Entry, record: &Record, status: Status, today: NaiveDate) {
    let was = entry.status;
    if was == Some(status) {
        return;
    }
    entry.status = Some(status);
    match status {
        Status::Current => {
            entry.started.get_or_insert(today);
        }
        Status::Completed => {
            if was == Some(Status::Repeating) {
                entry.repeat = Some(entry.repeat.unwrap_or(0) + 1);
            } else {
                entry.finished.get_or_insert(today);
            }
            match record.kind {
                // All watched or read; a book's page is kept only while reading.
                Kind::Anime | Kind::Manga | Kind::Series => entry.progress = record.total.max(entry.progress),
                Kind::Book => entry.progress = None,
                Kind::Game | Kind::Movie => {}
            }
        }
        Status::Planning | Status::Paused | Status::Dropped | Status::Repeating => {}
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::record::tests::{ANIME, BOOK};

    fn day(text: &str) -> NaiveDate {
        NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
    }

    fn record(text: &str) -> Record {
        Record::parse(Path::new("/v/x.md"), text).unwrap()
    }

    const TODAY: &str = "2026-12-21";

    #[test]
    fn starting_sets_the_start_date_only_when_there_is_none() {
        let planned = record("---\ntype: movie\nstatus: planning\n---\n");
        let entry = apply(&planned, Edit::Status(Status::Current), day(TODAY)).unwrap();
        assert_eq!((entry.status, entry.started), (Some(Status::Current), Some(day(TODAY))));
        let mut paused = record(ANIME);
        paused.status = Some(Status::Paused);
        let entry = apply(&paused, Edit::Status(Status::Current), day(TODAY)).unwrap();
        assert_eq!(entry.started, Some(day("2016-10-11")));
    }

    #[test]
    fn finishing_an_anime_sets_the_end_date_and_every_episode() {
        let entry = apply(&record(ANIME), Edit::Status(Status::Completed), day(TODAY)).unwrap();
        assert_eq!((entry.finished, entry.progress), (Some(day(TODAY)), Some(22)));
    }

    #[test]
    fn finishing_a_book_drops_the_page_reached() {
        let entry = apply(&record(BOOK), Edit::Status(Status::Completed), day(TODAY)).unwrap();
        assert_eq!((entry.finished, entry.progress), (Some(day(TODAY)), None));
    }

    #[test]
    fn finishing_a_rewatch_counts_a_repeat_and_keeps_the_first_dates() {
        let mut rewatch = record(ANIME);
        rewatch.status = Some(Status::Repeating);
        rewatch.finished = Some(day("2017-08-04"));
        let entry = apply(&rewatch, Edit::Status(Status::Completed), day(TODAY)).unwrap();
        assert_eq!((entry.repeat, entry.finished), (Some(1), Some(day("2017-08-04"))));
    }

    #[test]
    fn one_more_episode_counts_on_and_the_last_one_completes_it() {
        let lion = record(ANIME);
        assert_eq!(apply(&lion, Edit::Progress(1), day(TODAY)).unwrap().progress, Some(6));
        let entry = apply(&lion, Edit::Progress(17), day(TODAY)).unwrap();
        assert_eq!(
            (entry.progress, entry.status, entry.finished),
            (Some(22), Some(Status::Completed), Some(day(TODAY)))
        );
        assert_eq!(apply(&lion, Edit::Progress(100), day(TODAY)).unwrap().progress, Some(22), "never past the end");
    }

    #[test]
    fn progress_on_a_planned_record_starts_it_and_back_to_nothing_leaves_it_out() {
        let mut planned = record(ANIME);
        planned.status = Some(Status::Planning);
        planned.progress = None;
        planned.started = None;
        let entry = apply(&planned, Edit::Progress(1), day(TODAY)).unwrap();
        assert_eq!((entry.progress, entry.status, entry.started), (Some(1), Some(Status::Current), Some(day(TODAY))));
        assert_eq!(apply(&record(ANIME), Edit::Progress(-9), day(TODAY)).unwrap().progress, None);
    }

    #[test]
    fn a_series_counts_its_episodes_to_the_end() {
        let series = record("---\ntype: series\nstatus: current\nprogress: 61\nepisodes: 62\n---\n");
        let entry = apply(&series, Edit::Progress(1), day(TODAY)).unwrap();
        assert_eq!((entry.progress, entry.status), (Some(62), Some(Status::Completed)));
    }

    #[test]
    fn chapters_read_past_the_total_are_never_taken_back() {
        let ahead = record("---\ntype: manga\nstatus: paused\nprogress: 360\nchapters: 358\n---\n");
        assert_eq!(apply(&ahead, Edit::Progress(1), day(TODAY)).unwrap().progress, Some(360));
        assert_eq!(apply(&ahead, Edit::Progress(-1), day(TODAY)).unwrap().progress, Some(359));
        assert_eq!(apply(&ahead, Edit::Status(Status::Completed), day(TODAY)).unwrap().progress, Some(360));
    }

    #[test]
    fn games_and_movies_have_no_progress() {
        let game = record("---\ntype: game\n---\n");
        assert!(apply(&game, Edit::Progress(1), day(TODAY)).unwrap_err().contains("game"));
    }

    #[test]
    fn scores_are_zero_to_ten_with_one_decimal_and_zero_is_unscored() {
        assert_eq!(parse_score("8.5"), Ok(Some(8.5)));
        assert_eq!(parse_score(" 7.25 "), Ok(Some(7.3)));
        assert_eq!(parse_score("0"), Ok(None));
        assert_eq!(parse_score(""), Ok(None));
        assert!(parse_score("11").is_err());
        assert!(parse_score("great").is_err());
        assert_eq!(score_text(9.0), "9");
        assert_eq!(score_text(9.5), "9.5");
    }

    #[test]
    fn only_the_changed_fields_go_into_the_note() {
        let lion = record(ANIME);
        let before = Entry::of(&lion);
        let after = apply(&lion, Edit::Status(Status::Completed), day(TODAY)).unwrap();
        assert_eq!(
            after.fields(&before),
            [
                ("status".to_owned(), Some(Value::text("completed"))),
                ("progress".to_owned(), Some(Value::raw(22))),
                ("finished".to_owned(), Some(Value::raw(TODAY))),
            ]
        );
        let unscored = apply(&lion, Edit::Score(None), day(TODAY)).unwrap();
        assert_eq!(unscored.fields(&before), [("score".to_owned(), None)]);
    }
}
