//! How often each item has been opened, so favourites rise in the results.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Default)]
pub struct Usage {
    counts: HashMap<String, u32>,
    /// `None` keeps the counts in memory only.
    file: Option<PathBuf>,
}

impl Usage {
    /// Loads the counts; a missing or damaged file starts from nothing.
    pub fn load(file: PathBuf) -> Self {
        let counts =
            fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        Self { counts, file: Some(file) }
    }

    /// Nothing opened yet, so no key need be looked up.
    pub fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }

    pub fn count(&self, key: &str) -> u32 {
        self.counts.get(key).copied().unwrap_or(0)
    }

    pub fn record(&mut self, key: &str) {
        let count = self.counts.entry(key.to_owned()).or_insert(0);
        *count = count.saturating_add(1);
        self.save();
    }

    /// Losing a count is harmless, so a failed write is not an error. It is
    /// written beside the file and renamed over it, since a write cut short
    /// would lose every count, not one.
    fn save(&self) {
        let Some(file) = &self.file else { return };
        if let Some(folder) = file.parent() {
            let _ = fs::create_dir_all(folder);
        }
        let Ok(text) = serde_json::to_string(&self.counts) else { return };
        let unfinished = file.with_extension("json.tmp");
        if fs::write(&unfinished, text).is_ok() {
            let _ = fs::rename(&unfinished, file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_start_at_zero_and_grow() {
        let mut usage = Usage::default();
        assert_eq!(usage.count("a"), 0);
        usage.record("a");
        usage.record("a");
        assert_eq!(usage.count("a"), 2);
        assert_eq!(usage.count("b"), 0);
    }

    #[test]
    fn counts_survive_a_reload() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("data").join("usage.json");
        let mut usage = Usage::load(file.clone());
        usage.record("app:code");
        assert_eq!(Usage::load(file).count("app:code"), 1);
    }

    #[test]
    fn damaged_file_starts_empty() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("usage.json");
        fs::write(&file, "{not json").unwrap();
        let mut usage = Usage::load(file.clone());
        assert_eq!(usage.count("a"), 0);
        usage.record("a");
        assert_eq!(Usage::load(file).count("a"), 1);
    }
}
