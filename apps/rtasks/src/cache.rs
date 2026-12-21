//! A copy of the last full load, so the window opens with the tasks at once
//! and still shows them offline. It is only ever a head start: every start
//! loads afresh, and a missing or unreadable copy is simply no head start.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::board::{Board, FilterTasks};
use crate::todoist::{Resources, Task};

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Snapshot {
    pub resources: Resources,
    pub tasks: Vec<Task>,
    /// Each filter's tasks, by the filter's id.
    pub filters: HashMap<String, Vec<Task>>,
}

impl Snapshot {
    pub fn into_board(self, hidden: &[String]) -> Board {
        let mut board = Board::default();
        board.take_resources(self.resources, hidden);
        board.take_tasks(self.tasks);
        for (id, tasks) in self.filters {
            board.take_filter(&id, FilterTasks::Found(tasks));
        }
        board
    }
}

pub fn load(path: &Path) -> Option<Snapshot> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Written beside its place and renamed onto it, so a crash mid-write never
/// leaves half a file.
pub fn save(path: &Path, snapshot: &Snapshot) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let partial = path.with_extension("json.new");
    fs::write(&partial, serde_json::to_vec(snapshot)?)?;
    fs::rename(&partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::board::tests::{resources, task};
    use crate::board::{Kind, ListKey};

    #[test]
    fn a_saved_copy_comes_back_as_the_same_board() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rTasks").join("cache.json");
        let snapshot = Snapshot {
            resources: resources(),
            tasks: vec![task("1", "dev")],
            filters: HashMap::from([("f".to_owned(), vec![task("2", "hc")])]),
        };
        save(&path, &snapshot).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded, snapshot);
        let board = loaded.into_board(&[]);
        let today = board.list(&ListKey { kind: Kind::Filter, id: "f".into() }).unwrap();
        assert_eq!(board.tasks_of(today).unwrap().unwrap()[0].id, "2");
        let dev = board.list(&ListKey { kind: Kind::Project, id: "dev".into() }).unwrap();
        assert_eq!(board.tasks_of(dev).unwrap().unwrap()[0].id, "1");
    }

    #[test]
    fn a_missing_or_broken_copy_is_no_copy() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("cache.json");
        assert_eq!(load(&path), None);
        fs::write(&path, "{ not json").unwrap();
        assert_eq!(load(&path), None);
    }
}
