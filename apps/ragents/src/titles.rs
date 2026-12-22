//! A session's name, as `claude-session` gives it: Claude Code writes
//! `{"type":"custom-title","customTitle":"<name>",…}` into the transcript
//! when a session is named or renamed, and the last such line is its name now.
//!
//! A transcript grows with every tool call and can reach megabytes, so each
//! one is read once, and after that only what was added since.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Default)]
pub struct Titles(HashMap<PathBuf, Progress>);

/// How far a transcript has been read, and the name found so far.
#[derive(Debug, Default)]
struct Progress {
    upto: u64,
    title: Option<String>,
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "customTitle")]
    custom_title: Option<String>,
}

impl Titles {
    /// The name in the transcript at `path`, if it has one. A transcript that
    /// cannot be read has none.
    pub fn of(&mut self, path: &Path) -> Option<String> {
        let read = self.0.entry(path.to_owned()).or_default();
        let Ok(mut file) = File::open(path) else { return read.title.clone() };
        let length = file.metadata().map_or(0, |metadata| metadata.len());
        if length < read.upto {
            *read = Progress::default(); // rewritten from the start
        }
        if file.seek(SeekFrom::Start(read.upto)).is_err() {
            return read.title.clone();
        }
        // Line by line, so a long transcript read for the first time is never
        // held in memory whole.
        let mut lines = BufReader::new(file);
        let mut line = Vec::new();
        while let Ok(taken) = lines.read_until(b'\n', &mut line) {
            // A line still being written is read again next time, whole.
            if taken == 0 || line.last() != Some(&b'\n') {
                break;
            }
            if line.windows(13).any(|part| part == b"\"customTitle\"")
                && let Ok(Line { custom_title: Some(title) }) = serde_json::from_slice::<Line>(&line)
                && !title.trim().is_empty()
            {
                read.title = Some(title);
            }
            read.upto += taken as u64;
            line.clear();
        }
        read.title.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn the_last_title_is_the_name_and_later_lines_are_read_as_they_come() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("s1.jsonl");
        let mut file = File::create(&path).unwrap();
        writeln!(file, r#"{{"type":"user","message":{{"content":"say \"customTitle\":\"no\""}}}}"#).unwrap();
        let mut titles = Titles::default();
        assert_eq!(titles.of(&path), None);
        writeln!(file, r#"{{"type":"custom-title","customTitle":"personal-apps-1","sessionId":"s1"}}"#).unwrap();
        assert_eq!(titles.of(&path).as_deref(), Some("personal-apps-1"));
        // Half a line is left for next time.
        write!(file, r#"{{"type":"custom-title","customTitle":"ren"#).unwrap();
        assert_eq!(titles.of(&path).as_deref(), Some("personal-apps-1"));
        writeln!(file, r#"amed"}}"#).unwrap();
        assert_eq!(titles.of(&path).as_deref(), Some("renamed"));
        assert_eq!(titles.of(&folder.path().join("missing.jsonl")), None);
    }
}
