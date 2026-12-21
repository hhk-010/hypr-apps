//! A session's name, as `claude-session` gives it: Claude Code writes
//! `{"type":"custom-title","customTitle":"<name>",…}` into the transcript
//! when a session is named or renamed, and the last such line is its name now.
//!
//! A transcript grows with every tool call and can reach megabytes, so each
//! one is read once, and after that only what was added since.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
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
        let mut added = Vec::new();
        if file.seek(SeekFrom::Start(read.upto)).is_ok() && file.read_to_end(&mut added).is_ok() {
            // A line still being written is read again next time, whole.
            let whole = added.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
            for line in added[..whole].split(|byte| *byte == b'\n') {
                if line.windows(13).any(|part| part == b"\"customTitle\"")
                    && let Ok(Line { custom_title: Some(title) }) = serde_json::from_slice::<Line>(line)
                    && !title.trim().is_empty()
                {
                    read.title = Some(title);
                }
            }
            read.upto += whole as u64;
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
