//! Lists the files and folders under the search folders named in the config.
//! Nothing outside those folders is ever read.

use std::collections::HashSet;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
use std::path::Path;

use walkdir::{DirEntry, WalkDir};

use crate::config::FilesConfig;
use crate::item::Item;

#[cfg(windows)]
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
#[cfg(windows)]
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;

/// Walks every search folder and returns what it finds, at most
/// `max_entries` items. A folder that is missing or unreadable is skipped.
pub fn index(config: &FilesConfig) -> Vec<Item> {
    let mut found = Found::default();
    for root in config.roots() {
        collect(&root, config, &mut found);
    }
    found.items
}

/// The items so far, plus their paths so overlapping roots list each once.
#[derive(Default)]
struct Found {
    items: Vec<Item>,
    seen: HashSet<String>,
}

impl Found {
    fn add(&mut self, entry: &DirEntry) {
        let item = Item::path(entry.path(), is_folder(entry));
        // Windows' disks ignore case and Linux's do not, so there `Notes.md`
        // and `notes.md` are two files.
        let key = if cfg!(windows) { item.target.to_lowercase() } else { item.target.clone() };
        if self.seen.insert(key) {
            self.items.push(item);
        }
    }
}

fn collect(root: &Path, config: &FilesConfig, found: &mut Found) {
    if !root.is_dir() {
        return;
    }
    let entries = WalkDir::new(root)
        .max_depth(config.max_depth)
        .into_iter()
        .filter_entry(|entry| entry.depth() == 0 || is_wanted(entry, config));
    for entry in entries.filter_map(Result::ok) {
        if found.items.len() >= config.max_entries {
            return;
        }
        found.add(&entry);
    }
}

/// The walk does not follow links, so a linked folder is checked by path.
fn is_folder(entry: &DirEntry) -> bool {
    entry.file_type().is_dir() || (entry.path_is_symlink() && entry.path().is_dir())
}

fn is_wanted(entry: &DirEntry, config: &FilesConfig) -> bool {
    let name = entry.file_name().to_string_lossy();
    if config.exclude.iter().any(|pattern| matches_pattern(&name, pattern)) {
        return false;
    }
    config.include_hidden || !is_hidden(entry, &name)
}

/// A dot hides a name on both systems; Windows also has the hidden and
/// system attributes.
fn is_hidden(entry: &DirEntry, name: &str) -> bool {
    name.starts_with('.') || has_hidden_attribute(entry)
}

#[cfg(windows)]
fn has_hidden_attribute(entry: &DirEntry) -> bool {
    let hidden_or_system = FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
    let attributes = entry.metadata().map(|metadata| metadata.file_attributes()).unwrap_or(0);
    attributes & hidden_or_system != 0
}

#[cfg(target_os = "linux")]
fn has_hidden_attribute(_entry: &DirEntry) -> bool {
    false
}

/// An exclude entry is a whole name, `*.ext` or `prefix*`; case is ignored.
fn matches_pattern(name: &str, pattern: &str) -> bool {
    let name = name.to_lowercase();
    let pattern = pattern.trim().to_lowercase();
    if let Some(suffix) = pattern.strip_prefix('*') {
        return !suffix.is_empty() && name.ends_with(suffix);
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return !prefix.is_empty() && name.starts_with(prefix);
    }
    !pattern.is_empty() && name == pattern
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::item::ItemKind;

    /// root/{a.txt, .secret, sub/{b.pdf, deep/{c.docx}}, node_modules/{x.js}}
    fn sample_tree() -> TempDir {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        fs::create_dir_all(path.join("sub").join("deep")).unwrap();
        fs::create_dir_all(path.join("node_modules")).unwrap();
        fs::write(path.join("a.txt"), "").unwrap();
        fs::write(path.join(".secret"), "").unwrap();
        fs::write(path.join("sub").join("b.pdf"), "").unwrap();
        fs::write(path.join("sub").join("deep").join("c.docx"), "").unwrap();
        fs::write(path.join("node_modules").join("x.js"), "").unwrap();
        root
    }

    fn config_for(roots: &[&Path]) -> FilesConfig {
        FilesConfig {
            folders: roots.iter().map(|root| root.to_string_lossy().into_owned()).collect(),
            ..FilesConfig::default()
        }
    }

    fn names(items: &[Item]) -> Vec<String> {
        let mut names: Vec<String> = items.iter().map(|item| item.title.clone()).collect();
        names.sort();
        names
    }

    #[test]
    fn lists_files_and_folders_but_not_excluded_or_hidden_ones() {
        let root = sample_tree();
        let items = index(&config_for(&[root.path()]));
        let root_name = root.path().file_name().unwrap().to_string_lossy().into_owned();
        let mut expected = vec!["a.txt", "b.pdf", "c.docx", "deep", "sub", root_name.as_str()];
        expected.sort();
        assert_eq!(names(&items), expected);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn files_whose_names_differ_only_in_case_are_both_listed() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("Notes.md"), "").unwrap();
        fs::write(root.path().join("notes.md"), "").unwrap();
        let found = names(&index(&config_for(&[root.path(), root.path()])));
        assert_eq!(found.iter().filter(|name| name.eq_ignore_ascii_case("notes.md")).count(), 2);
    }

    #[test]
    fn folders_and_files_get_the_right_kind() {
        let root = sample_tree();
        let items = index(&config_for(&[root.path()]));
        let kind_of = |name: &str| items.iter().find(|item| item.title == name).unwrap().kind;
        assert_eq!(kind_of("sub"), ItemKind::Folder);
        assert_eq!(kind_of("b.pdf"), ItemKind::File);
    }

    #[test]
    fn depth_limits_how_far_down_it_looks() {
        let root = sample_tree();
        let config = FilesConfig { max_depth: 1, ..config_for(&[root.path()]) };
        let found = names(&index(&config));
        assert!(found.contains(&"a.txt".to_owned()) && found.contains(&"sub".to_owned()));
        assert!(!found.contains(&"b.pdf".to_owned()));
    }

    #[test]
    fn hidden_names_appear_when_asked_for() {
        let root = sample_tree();
        let config = FilesConfig { include_hidden: true, ..config_for(&[root.path()]) };
        assert!(names(&index(&config)).contains(&".secret".to_owned()));
    }

    #[cfg(windows)]
    #[test]
    fn hidden_attribute_hides_a_file() {
        let root = sample_tree();
        let hidden = root.path().join("a.txt");
        assert!(std::process::Command::new("attrib").arg("+h").arg(&hidden).status().unwrap().success());
        let found = names(&index(&config_for(&[root.path()])));
        assert!(!found.contains(&"a.txt".to_owned()));
    }

    #[test]
    fn exclude_patterns_cover_names_extensions_and_prefixes() {
        let root = sample_tree();
        let config = FilesConfig {
            exclude: vec!["*.PDF".to_owned(), "dee*".to_owned(), "A.TXT".to_owned()],
            ..config_for(&[root.path()])
        };
        let found = names(&index(&config));
        for gone in ["b.pdf", "deep", "c.docx", "a.txt"] {
            assert!(!found.contains(&gone.to_owned()), "{gone} should be excluded");
        }
        assert!(found.contains(&"x.js".to_owned()));
    }

    #[test]
    fn blank_and_bare_star_patterns_exclude_nothing() {
        for pattern in ["", "  ", "*"] {
            assert!(!matches_pattern("a.txt", pattern), "pattern {pattern:?}");
        }
    }

    #[test]
    fn missing_folders_are_skipped() {
        let root = sample_tree();
        let missing = root.path().join("no-such-folder");
        let items = index(&config_for(&[&missing, root.path()]));
        assert!(names(&items).contains(&"a.txt".to_owned()));
    }

    #[test]
    fn overlapping_folders_list_each_path_once() {
        let root = sample_tree();
        let sub = root.path().join("sub");
        let items = index(&config_for(&[root.path(), &sub, root.path()]));
        let count = items.iter().filter(|item| item.title == "b.pdf").count();
        assert_eq!(count, 1);
    }

    #[test]
    fn max_entries_stops_the_walk() {
        let root = sample_tree();
        let config = FilesConfig { max_entries: 3, ..config_for(&[root.path()]) };
        assert_eq!(index(&config).len(), 3);
    }

    #[test]
    fn no_folders_means_no_files() {
        assert!(index(&config_for(&[])).is_empty());
    }
}
