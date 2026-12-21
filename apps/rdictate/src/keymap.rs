//! The keymap the virtual keyboard types with. A Wayland keyboard sends key
//! numbers, not letters, so for each piece of text rDictate makes a keymap in
//! which every character it needs has a key of its own, as wtype does, and
//! then presses those keys.
//!
//! The keymap's layout carries a name. wtype's has none, so Hyprland reports
//! the layout as "none" and Noctalia's bar shows "--" until the next layout
//! switch; rDictate names its keymap after the real keyboard's active layout,
//! so the bar keeps showing what it showed.

use std::collections::HashMap;
use std::fmt::Write;

/// The most characters one keymap gives keys to. Key numbers stop at 255 for
/// X11 programs under XWayland, and the first 8 are not keys.
pub const MOST_KEYS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// XKB's text form, as the compositor compiles it.
    pub keymap: String,
    /// The Linux key number to press for each character, in order. XKB's key
    /// numbers are these plus 8.
    pub keys: Vec<u32>,
}

/// `text` as pieces of at most `MOST_KEYS` different characters each.
pub fn pieces(text: &str, layout: Option<&str>) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut symbols: Vec<char> = Vec::new();
    let mut numbers: HashMap<char, u32> = HashMap::new();
    let mut keys = Vec::new();
    for character in text.chars() {
        if !numbers.contains_key(&character) {
            if symbols.len() == MOST_KEYS {
                pieces.push(Piece { keymap: keymap(&symbols, layout), keys: std::mem::take(&mut keys) });
                symbols.clear();
                numbers.clear();
            }
            symbols.push(character);
            numbers.insert(character, symbols.len() as u32);
        }
        keys.push(numbers[&character]);
    }
    if !keys.is_empty() {
        pieces.push(Piece { keymap: keymap(&symbols, layout), keys });
    }
    pieces
}

/// Key `n` (Linux numbering, from 1) types `symbols[n - 1]`.
fn keymap(symbols: &[char], layout: Option<&str>) -> String {
    let mut text = String::from("xkb_keymap {\nxkb_keycodes \"rDictate\" {\nminimum = 8;\nmaximum = 255;\n");
    for number in 1..=symbols.len() {
        let _ = writeln!(text, "<K{number}> = {};", number + 8);
    }
    text.push_str("};\nxkb_types \"rDictate\" { include \"complete\" };\n");
    text.push_str("xkb_compatibility \"rDictate\" { include \"complete\" };\nxkb_symbols \"rDictate\" {\n");
    if let Some(name) = layout.map(quoted).filter(|name| !name.is_empty()) {
        let _ = writeln!(text, "name[Group1] = \"{name}\";");
    }
    for (index, &symbol) in symbols.iter().enumerate() {
        let _ = writeln!(text, "key <K{}> {{ [ {} ] }};", index + 1, keysym(symbol));
    }
    text.push_str("};\n};\n");
    text
}

/// XKB's name for the keysym that types `character`. XKB maps a `U` name
/// below 0x100 to the Latin-1 keysym itself, so one form serves every
/// character.
fn keysym(character: char) -> String {
    match character {
        '\n' => "Return".to_owned(),
        '\t' => "Tab".to_owned(),
        character => format!("U{:04X}", u32::from(character)),
    }
}

/// A layout name made safe inside XKB's quotes, which have no escapes worth
/// trusting.
fn quoted(name: &str) -> String {
    name.chars().filter(|character| !matches!(character, '"' | '\\') && !character.is_control()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_character_has_one_key_and_repeats_reuse_it() {
        let pieces = pieces("abba é", Some("English (US)"));
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].keys, vec![1, 2, 2, 1, 3, 4]);
        let keymap = &pieces[0].keymap;
        assert!(keymap.contains("<K1> = 9;\n<K2> = 10;\n<K3> = 11;\n<K4> = 12;\n"));
        assert!(keymap.contains("key <K1> { [ U0061 ] };\nkey <K2> { [ U0062 ] };\n"));
        assert!(keymap.contains("key <K3> { [ U0020 ] };\nkey <K4> { [ U00E9 ] };\n"));
    }

    #[test]
    fn the_layout_is_named_after_the_real_keyboards() {
        assert!(pieces("x", Some("Arabic")).remove(0).keymap.contains("name[Group1] = \"Arabic\";\n"));
        assert!(pieces("x", Some("bad \"name\"\\\n")).remove(0).keymap.contains("name[Group1] = \"bad name\";\n"));
        assert!(!pieces("x", None).remove(0).keymap.contains("name["));
    }

    #[test]
    fn a_line_break_is_the_return_key() {
        assert!(pieces("a\nb", None).remove(0).keymap.contains("key <K2> { [ Return ] };"));
    }

    #[test]
    fn many_different_characters_go_into_several_keymaps() {
        let text: String = (0..250u32).map(|offset| char::from_u32(0x4E00 + offset).unwrap()).collect();
        let pieces = pieces(&(text.clone() + "\u{4E00}"), None);
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].keys.len(), MOST_KEYS);
        // The second keymap starts its numbering again.
        assert_eq!(pieces[1].keys, (1..=50).chain([51]).collect::<Vec<_>>());
        assert_eq!(pieces[1].keymap.matches("key <K").count(), 51);
    }

    #[test]
    fn nothing_to_type_makes_no_keymap() {
        assert!(pieces("", None).is_empty());
    }
}
