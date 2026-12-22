//! tmux's keys, read as `hypr-keybind-index` reads them: the binds whose note
//! (`bind -N "..."`) is written in the config, in its order. tmux's own binds
//! have notes too and stay out. When a tmux server runs, its own list of keys
//! decides what is really bound; with none, the config alone does.

use crate::merge::{capitalised, merge};
use crate::sheet::{Bind, Chord, Part, Place, Section};

/// A bind with a note: its key table, its key as tmux writes it, the note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub table: String,
    pub key: String,
    pub note: String,
}

/// The binds with a note in a tmux config, in order.
pub fn notes_in(config: &str) -> Vec<Note> {
    config.lines().filter_map(note_of).collect()
}

fn note_of(line: &str) -> Option<Note> {
    let mut rest = line;
    let first = word(&mut rest)?;
    if first != "bind" && first != "bind-key" {
        return None;
    }
    let mut table = "prefix".to_owned();
    let mut note = None;
    // The flags as tmux's getopt reads them: `-rN "note"` is `-r -N "note"`,
    // and a flag that takes a value takes the rest of its word or the next.
    let key = loop {
        let word = word(&mut rest)?;
        let flag =
            word.strip_prefix('-').filter(|flags| !flags.is_empty() && flags.chars().all(|c| c.is_ascii_alphabetic()));
        let Some(flags) = flag else { break word };
        for (at, flag) in flags.char_indices() {
            match flag {
                'n' => table = "root".to_owned(),
                'N' | 'T' => {
                    let inline = &flags[at + 1..];
                    let value = if inline.is_empty() { self::word(&mut rest)? } else { inline.to_owned() };
                    if flag == 'N' {
                        note = Some(value)
                    } else {
                        table = value
                    }
                    break;
                }
                _ => {}
            }
        }
    };
    Some(Note { table, key, note: note? })
}

/// Takes the next word off `rest` as tmux's parser reads it: double quotes
/// with `\` escapes, single quotes taken as they are, and a `\` outside
/// quotes escaping the next character (`\;`).
fn word(rest: &mut &str) -> Option<String> {
    let text = rest.trim_start();
    let mut word = String::new();
    let mut quote = None;
    let mut characters = text.char_indices();
    let mut end = text.len();
    while let Some((at, character)) = characters.next() {
        match (quote, character) {
            (None, c) if c.is_whitespace() => {
                end = at;
                break;
            }
            (None, '"' | '\'') => quote = Some(character),
            (Some(open), c) if c == open => quote = None,
            (None | Some('"'), '\\') => word.extend(characters.next().map(|(_, escaped)| escaped)),
            (_, c) => word.push(c),
        }
    }
    *rest = &text[end..];
    (!text.is_empty()).then_some(word)
}

/// The prefix the config sets (`set -g prefix C-Space`), the last one if
/// it sets it twice.
pub fn prefix_in(config: &str) -> Option<String> {
    config
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            if !matches!(words.next()?, "set" | "set-option") {
                return None;
            }
            let mut words = words.skip_while(|word| word.starts_with('-'));
            (words.next()? == "prefix").then(|| words.next().map(unquoted)).flatten()
        })
        .next_back()
}

/// `"C-a"` or `'C-a'` as `C-a`.
fn unquoted(value: &str) -> String {
    let quoted = value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"')) || (value.starts_with('\'') && value.ends_with('\'')));
    if quoted { value[1..value.len() - 1].to_owned() } else { value.to_owned() }
}

/// The running server's keys, from `list-keys -F` with the table, the key
/// and the note on a line, tab between.
pub fn server_notes(listed: &str) -> Vec<Note> {
    listed
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            Some(Note {
                table: fields.next()?.to_owned(),
                key: fields.next()?.to_owned(),
                note: fields.next()?.to_owned(),
            })
        })
        .collect()
}

/// One key table's noted keys from `list-keys -N -P '' -T <table>`, which
/// every tmux since 3.1 has: the key, padded to the longest, a space, the
/// note. A tmux without `list-keys -F` (3.4 has none) says this way what it
/// has bound.
pub fn table_notes(table: &str, listed: &str) -> Vec<Note> {
    listed
        .lines()
        .filter_map(|line| {
            let (key, note) = line.split_once(' ')?;
            let note = note.trim_start();
            (!key.is_empty() && !note.is_empty()).then(|| Note {
                table: table.to_owned(),
                key: key.to_owned(),
                note: note.to_owned(),
            })
        })
        .collect()
}

/// tmux's names for keys, as a key cap writes them.
fn key_name(key: &str) -> Option<&'static str> {
    Some(match key {
        "Escape" => "Esc",
        "BTab" => "Tab",
        "Up" => "↑",
        "Down" => "↓",
        "Left" => "←",
        "Right" => "→",
        "DC" => "Del",
        "IC" => "Ins",
        "PPage" => "PgUp",
        "NPage" => "PgDn",
        "BSpace" => "Backspace",
        "Enter" => "Enter",
        _ => return None,
    })
}

/// A tmux key (`C-h`, `M-1`, `S`, `|`) as a chord: `C-`, `M-` and `S-` are
/// Ctrl, Alt and Shift, and a capital letter is Shift and that letter.
pub fn chord(key: &str) -> Chord {
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    let mut rest = key;
    while rest.len() > 2 && rest.as_bytes()[1] == b'-' {
        match rest.as_bytes()[0] {
            b'C' => ctrl = true,
            b'M' => alt = true,
            b'S' => shift = true,
            _ => break,
        }
        rest = &rest[2..];
    }
    let capital = rest.len() == 1 && rest.as_bytes()[0].is_ascii_uppercase();
    shift |= capital || rest == "BTab";
    let mut mods = Vec::new();
    for (on, name) in [(ctrl, "Ctrl"), (alt, "Alt"), (shift, "Shift")] {
        if on {
            mods.push(name.to_owned());
        }
    }
    let name = match key_name(rest) {
        Some(name) => name.to_owned(),
        None if rest.chars().count() == 1 => rest.to_uppercase(),
        None => rest.to_owned(),
    };
    Chord { mods, keys: vec![name] }
}

/// The sections of tmux's keys: those after the prefix (the prefix itself
/// first), those without it, and copy mode's, each in the config's order.
/// With `server`, only the config's binds the server has bound too, as it
/// has them. `prefix` is tmux's prefix, or `None` where it has none.
pub fn tmux_part(config: &[Note], server: Option<&[Note]>, prefix: Option<&str>) -> Part {
    let notes: Vec<&Note> = match server {
        Some(server) if !server.is_empty() => config.iter().filter(|note| server.contains(note)).collect(),
        _ => config.iter().collect(),
    };
    let mut tables: Vec<(String, Vec<Bind>)> = vec![("prefix".to_owned(), Vec::new()), ("root".to_owned(), Vec::new())];
    if let Some(prefix) = prefix.filter(|prefix| !prefix.is_empty() && *prefix != "None") {
        tables[0].1.push(Bind::new("The prefix: tap it, then the key", vec![chord(prefix)]));
    }
    for note in notes {
        let at = match tables.iter().position(|(table, _)| *table == note.table) {
            Some(at) => at,
            None => {
                tables.push((note.table.clone(), Vec::new()));
                tables.len() - 1
            }
        };
        let (keys, desc) = match note.table.as_str() {
            "prefix" => (vec![Chord::alone("Prefix"), chord(&note.key)], note.note.clone()),
            table if table.starts_with("copy-mode") => {
                let desc = note.note.strip_prefix("Copy mode: ").map_or_else(|| note.note.clone(), capitalised);
                (vec![chord(&note.key)], desc)
            }
            _ => (vec![chord(&note.key)], note.note.clone()),
        };
        tables[at].1.push(Bind { desc, keys: vec![keys] });
    }
    let sections = tables
        .into_iter()
        .filter(|(_, binds)| !binds.is_empty())
        .map(|(table, binds)| {
            let title = match table.as_str() {
                "prefix" => "After the prefix".to_owned(),
                "root" => "Without the prefix".to_owned(),
                table if table.starts_with("copy-mode") => "Copy mode".to_owned(),
                table => format!("Key table {table}"),
            };
            Section { binds: merge(binds, &title), title }
        })
        .collect();
    Part { place: Place::Tmux, sections, trouble: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = include_str!("../fixtures/tmux.conf");

    fn note(table: &str, key: &str, note: &str) -> Note {
        Note { table: table.into(), key: key.into(), note: note.into() }
    }

    fn caps(bind: &Bind) -> Vec<String> {
        bind.keys
            .iter()
            .map(|sequence| {
                sequence
                    .iter()
                    .map(|chord| chord.mods.iter().chain(&chord.keys).cloned().collect::<Vec<_>>().join(" "))
                    .collect::<Vec<_>>()
                    .join(" › ")
            })
            .collect()
    }

    #[test]
    fn the_configs_notes_are_read_with_their_table_and_key() {
        let notes = notes_in(CONFIG);
        assert_eq!(notes[0], note("prefix", "C-Space", "Send Ctrl+Space to the app"));
        assert_eq!(notes[1], note("prefix", "|", "Split side by side"));
        assert!(notes.contains(&note("root", "C-h", "Focus the nvim split, pane or window left")));
        assert!(notes.contains(&note("prefix", "H", "Resize the pane left")), "-r before -N");
        assert!(notes.contains(&note("root", "M-1", "Go to window 1")));
        assert!(notes.contains(&note("copy-mode-vi", "Escape", "Copy mode: clear the selection, then leave")));
        assert!(notes.contains(&note("prefix", "g", "Lazygit popup")), "a bind that goes on over lines");
        assert_eq!(notes.last(), Some(&note("prefix", "r", "Reload the tmux config")));
    }

    #[test]
    fn binds_without_a_note_and_other_lines_are_not_read() {
        let notes = notes_in(CONFIG);
        assert!(!notes.iter().any(|note| note.table == "copy-mode-vi" && note.key == "C-h"));
        assert_eq!(notes_in("set -g prefix C-Space\n# bind -N \"x\" y z\nunbind C-b\n"), []);
    }

    #[test]
    fn quoted_and_escaped_keys_lose_their_quotes() {
        assert_eq!(notes_in("bind -N \"Semicolon\" \\; x")[0].key, ";");
        assert_eq!(notes_in("bind-key -N \"Quote\" '\"' x")[0].key, "\"");
        assert_eq!(notes_in("bind -T my-table -N \"Mine\" a x")[0].table, "my-table");
    }

    #[test]
    fn combined_flags_single_quotes_and_escaped_quotes_are_read_as_tmux_reads_them() {
        assert_eq!(notes_in("bind -rN \"Resize left\" H resize-pane -L 5"), [note("prefix", "H", "Resize left")]);
        assert_eq!(notes_in("bind -N 'Say \"hi\"' h x"), [note("prefix", "h", "Say \"hi\"")]);
        assert_eq!(notes_in(r#"bind -N "Say \"hi\"" h x"#), [note("prefix", "h", "Say \"hi\"")]);
        assert_eq!(notes_in("bind -nN \"Root\" M-x x")[0].table, "root");
        assert_eq!(notes_in("bind -Tmine -N \"Mine\" a x")[0].table, "mine");
        assert_eq!(notes_in("bind -r H resize-pane -L 5"), []);
    }

    #[test]
    fn a_quoted_prefix_loses_its_quotes() {
        assert_eq!(prefix_in("set -g prefix \"C-a\"\n").as_deref(), Some("C-a"));
        assert_eq!(prefix_in("set -g prefix 'C-a'\n").as_deref(), Some("C-a"));
    }

    #[test]
    fn the_prefix_is_the_last_one_set() {
        assert_eq!(prefix_in(CONFIG).as_deref(), Some("C-Space"));
        assert_eq!(prefix_in("set -g prefix C-b\nset-option -g prefix C-a\n").as_deref(), Some("C-a"));
        assert_eq!(prefix_in("set -g mouse on\n"), None);
    }

    #[test]
    fn keys_become_chords_with_capitals_as_shift() {
        assert_eq!(chord("C-Space"), Chord::new(&["Ctrl"], "Space"));
        assert_eq!(chord("M-1"), Chord::new(&["Alt"], "1"));
        assert_eq!(chord("S"), Chord::new(&["Shift"], "S"));
        assert_eq!(chord("c"), Chord::new(&[], "C"));
        assert_eq!(chord("-"), Chord::new(&[], "-"));
        assert_eq!(chord("C-M-Left"), Chord::new(&["Ctrl", "Alt"], "←"));
        assert_eq!(chord("BTab"), Chord::new(&["Shift"], "Tab"));
        assert_eq!(chord("Escape"), Chord::new(&[], "Esc"));
    }

    #[test]
    fn the_sections_are_after_the_prefix_without_it_and_copy_mode() {
        let part = tmux_part(&notes_in(CONFIG), None, prefix_in(CONFIG).as_deref());
        let titles: Vec<&str> = part.sections.iter().map(|section| section.title.as_str()).collect();
        assert_eq!(titles, ["After the prefix", "Without the prefix", "Copy mode"]);
        let prefix = &part.sections[0].binds[0];
        assert_eq!(
            (prefix.desc.as_str(), caps(prefix)),
            ("The prefix: tap it, then the key", vec!["Ctrl Space".into()])
        );
        assert_eq!(caps(&part.sections[0].binds[1]), ["Prefix › Ctrl Space"]);
    }

    #[test]
    fn runs_of_tmux_binds_merge_as_hyprlands_do() {
        let part = tmux_part(&notes_in(CONFIG), None, Some("C-Space"));
        let find = |desc: &str| {
            part.sections.iter().flat_map(|section| &section.binds).find(|bind| bind.desc == desc).cloned()
        };
        assert_eq!(caps(&find("Focus the pane left / down / up / right").unwrap()), ["Prefix › H J K L"]);
        assert_eq!(caps(&find("Resize the pane left / down / up / right").unwrap()), ["Prefix › Shift H J K L"]);
        assert_eq!(caps(&find("Go to window N").unwrap()), ["Alt 1–3"]);
        assert_eq!(caps(&find("Clear the selection, then leave").unwrap()), ["Esc"]);
    }

    #[test]
    fn a_tables_noted_keys_are_read_from_list_keys_n() {
        // As tmux 3.4 prints them, the keys padded to the longest.
        let listed = "Escape Copy mode: clear the selection, then leave\n[      Copy mode: previous command's output\n";
        assert_eq!(
            table_notes("copy-mode-vi", listed),
            [
                note("copy-mode-vi", "Escape", "Copy mode: clear the selection, then leave"),
                note("copy-mode-vi", "[", "Copy mode: previous command's output"),
            ]
        );
        assert_eq!(table_notes("prefix", ";       Move to the previously active pane\n\n")[0].key, ";");
        assert_eq!(table_notes("root", "lonely\n"), []);
    }

    #[test]
    fn a_running_server_keeps_only_what_it_has_bound() {
        let config = notes_in(CONFIG);
        let listed =
            "prefix\t|\tSplit side by side\nprefix\tc\tNew window in this folder\nprefix\tq\tDisplay pane numbers\n";
        let server = server_notes(listed);
        let part = tmux_part(&config, Some(&server), None);
        let descriptions: Vec<&str> =
            part.sections.iter().flat_map(|section| &section.binds).map(|bind| bind.desc.as_str()).collect();
        assert_eq!(descriptions, ["Split side by side", "New window in this folder"]);
    }
}
