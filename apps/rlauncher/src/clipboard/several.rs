//! Several history entries put back as one selection. A clipboard holds one
//! copy, and the program that pastes takes the one format it wants from it, so
//! entries of one kind become one copy and a mix is pasted copy after copy.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Result, ensure};

use super::blocks_for;
use super::store::{ClipContent, ClipEntry};
use super::system::{self, Block};
use super::wayland::TEXT_TYPES;

/// Entries have ids from 1, so the watcher finds no entry for this one and
/// leaves the history as it is: what was pasted is in it already.
const NO_ENTRY: u64 = 0;

/// A selected entry and where its picture is stored, if it is one.
pub struct Picked {
    pub entry: Arc<ClipEntry>,
    pub image_file: PathBuf,
}

impl Picked {
    fn text(&self) -> Option<&str> {
        match &self.entry.content {
            ClipContent::Text { text } => Some(text),
            _ => None,
        }
    }

    /// The files it stands for that are still there: a picture's is the one
    /// the history keeps.
    fn files(&self) -> Result<Vec<PathBuf>> {
        let listed = match &self.entry.content {
            ClipContent::Text { .. } => return Ok(Vec::new()),
            ClipContent::Image { .. } => std::slice::from_ref(&self.image_file),
            ClipContent::Files { paths } => paths,
        };
        let existing: Vec<PathBuf> = listed.iter().filter(|path| path.exists()).cloned().collect();
        ensure!(!existing.is_empty(), "some of the selected files no longer exist");
        Ok(existing)
    }
}

/// The copies to paste one after another: a single one when everything is
/// text, or everything is a file or a picture.
pub fn copies_to_paste(picked: &[Picked]) -> Result<Vec<Vec<Block>>> {
    let texts = picked.iter().filter(|each| each.text().is_some()).count();
    if texts == 0 || texts == picked.len() {
        return Ok(vec![one_copy(picked)?]);
    }
    let mut copies = Vec::new();
    let runs: Vec<&[Picked]> = picked.chunk_by(|one, next| one.text().is_some() && next.text().is_some()).collect();
    for (position, run) in runs.iter().enumerate() {
        let mut blocks = match &run[0].entry.content {
            ClipContent::Text { .. } => vec![system::text_block(&as_text(run)?)],
            content => blocks_for(content, &run[0].image_file)?,
        };
        if position + 1 < runs.len() {
            end_the_line(&mut blocks);
        }
        copies.push(marked(blocks));
    }
    Ok(copies)
}

/// Or the next text would go on in the same line, as would the next path in
/// a terminal, which takes files and pictures as their paths.
fn end_the_line(blocks: &mut [Block]) {
    for (_, text) in blocks.iter_mut().filter(|(mime, _)| mime == TEXT_TYPES[0]) {
        text.push(b'\n');
    }
}

/// Everything in one copy: the files, or text with the paths of any files
/// among it.
pub fn one_copy(picked: &[Picked]) -> Result<Vec<Block>> {
    if picked.iter().any(|each| each.text().is_some()) {
        return Ok(marked(vec![system::text_block(&as_text(picked)?)]));
    }
    let mut files = Vec::new();
    for each in picked {
        files.extend(each.files()?);
    }
    Ok(marked(system::file_blocks(&files)))
}

fn as_text(picked: &[Picked]) -> Result<String> {
    let mut lines = Vec::new();
    for each in picked {
        match each.text() {
            Some(text) => lines.push(text.to_owned()),
            None => lines.extend(each.files()?.iter().map(|path| path.to_string_lossy().into_owned())),
        }
    }
    Ok(lines.join("\n"))
}

fn marked(mut blocks: Vec<Block>) -> Vec<Block> {
    blocks.push(system::history_entry_block(NO_ENTRY));
    blocks
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::clipboard::wayland::{PNG, URI_LIST};

    fn picked(content: ClipContent, image_file: PathBuf) -> Picked {
        Picked { entry: Arc::new(ClipEntry { id: 7, copied_at: 0, content }), image_file }
    }

    fn text(text: &str) -> Picked {
        picked(ClipContent::Text { text: text.to_owned() }, PathBuf::new())
    }

    fn picture(folder: &TempDir) -> Picked {
        let file = folder.path().join("7.png");
        std::fs::write(&file, b"png").unwrap();
        picked(ClipContent::Image { width: 1, height: 1, hash: 0 }, file)
    }

    fn file(folder: &TempDir, name: &str) -> Picked {
        let path = folder.path().join(name);
        std::fs::write(&path, b"").unwrap();
        picked(ClipContent::Files { paths: vec![path] }, PathBuf::new())
    }

    fn offered(blocks: &[Block], mime: &str) -> Option<String> {
        let (_, bytes) = blocks.iter().find(|(each, _)| each == mime)?;
        Some(String::from_utf8(bytes.clone()).unwrap())
    }

    fn plain(blocks: &[Block]) -> String {
        offered(blocks, TEXT_TYPES[0]).unwrap()
    }

    #[test]
    fn texts_are_pasted_at_once_a_line_each_in_the_order_picked() {
        let copies = copies_to_paste(&[text("b"), text("a")]).unwrap();
        assert_eq!(copies.len(), 1);
        assert_eq!(plain(&copies[0]), "b\na");
    }

    #[test]
    fn files_and_pictures_are_pasted_at_once_as_files() {
        let folder = tempfile::tempdir().unwrap();
        let copies = copies_to_paste(&[picture(&folder), file(&folder, "a.pdf")]).unwrap();
        assert_eq!(copies.len(), 1);
        let root = folder.path().display();
        assert_eq!(offered(&copies[0], URI_LIST).unwrap(), format!("file://{root}/7.png\r\nfile://{root}/a.pdf\r\n"));
        assert_eq!(offered(&copies[0], PNG), None, "a program would take the one picture and miss the file");
    }

    #[test]
    fn a_mix_is_pasted_in_turn_with_neighbouring_texts_together() {
        let folder = tempfile::tempdir().unwrap();
        let mix = [text("a"), text("b"), picture(&folder), file(&folder, "a.pdf"), text("c")];
        let copies = copies_to_paste(&mix).unwrap();
        assert_eq!(copies.len(), 4);
        assert_eq!(plain(&copies[0]), "a\nb\n");
        assert_eq!(offered(&copies[1], PNG).as_deref(), Some("png"));
        assert!(plain(&copies[1]).ends_with("/7.png\n"));
        assert!(offered(&copies[2], URI_LIST).unwrap().ends_with("/a.pdf\r\n"));
        assert_eq!(plain(&copies[3]), "c");
    }

    #[test]
    fn a_mix_in_one_copy_is_text_with_paths() {
        let folder = tempfile::tempdir().unwrap();
        let blocks = one_copy(&[text("see"), picture(&folder)]).unwrap();
        assert_eq!(plain(&blocks), format!("see\n{}/7.png", folder.path().display()));
        assert_eq!(offered(&blocks, URI_LIST), None);
    }

    #[test]
    fn no_copy_counts_as_a_new_entry() {
        let folder = tempfile::tempdir().unwrap();
        let (mark, _) = system::history_entry_block(NO_ENTRY);
        for copy in copies_to_paste(&[text("a"), picture(&folder)]).unwrap() {
            assert!(offered(&copy, &mark).is_some());
        }
        assert!(offered(&one_copy(&[text("a")]).unwrap(), &mark).is_some());
    }

    #[test]
    fn a_file_that_is_gone_stops_the_paste_before_it_starts() {
        let gone = || picked(ClipContent::Files { paths: vec!["/no such folder/a".into()] }, PathBuf::new());
        assert!(copies_to_paste(&[text("a"), gone()]).is_err());
        assert!(copies_to_paste(&[gone(), gone()]).is_err());
        assert!(one_copy(&[text("a"), gone()]).is_err());
    }
}
