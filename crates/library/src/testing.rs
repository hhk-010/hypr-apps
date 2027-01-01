//! An anime, a book and a small vault, for tests here and in the apps.

use std::fs;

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
        let folder = vault.path().join("02 Library").join(folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(name), text).unwrap();
    }
    vault
}
