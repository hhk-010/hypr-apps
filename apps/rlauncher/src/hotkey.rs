//! Global hotkeys, and how a second `rLauncher` process tells the running one
//! what to do. A hotkey is read here, and `linux.rs` has Hyprland bind it
//! to a command that runs rLauncher again.

mod linux;

pub use linux::{HotkeyService, is_running, send_to_running_instance};

use crate::events::Mode;

/// Modifiers as Hyprland's `j/binds` gives them in a bind's mask.
const SHIFT: u32 = 1;
const CTRL: u32 = 4;
const ALT: u32 = 8;
const SUPER: u32 = 64;
/// Each modifier with its name in a bind, in the order a bind writes them.
const MODIFIERS: [(u32, &str); 4] = [(SUPER, "SUPER"), (CTRL, "CTRL"), (ALT, "ALT"), (SHIFT, "SHIFT")];
const FUNCTION_KEYS: std::ops::RangeInclusive<u32> = 1..=24;

/// Keys as Hyprland lists a bind: its modifier mask and the key's XKB name.
#[derive(Debug, Clone)]
pub struct Keys {
    pub mask: u32,
    pub key: String,
}

/// Hyprland finds a key by its name whatever the case, so `V` and `v` are
/// one key.
impl PartialEq for Keys {
    fn eq(&self, other: &Self) -> bool {
        self.mask == other.mask && self.key.eq_ignore_ascii_case(&other.key)
    }
}

impl Keys {
    /// The keys as a bind writes them, such as `SUPER + SHIFT + v`.
    pub fn written(&self) -> String {
        let held = MODIFIERS.iter().filter(|(mask, _)| self.mask & mask != 0).map(|(_, name)| *name);
        held.chain([self.key.as_str()]).collect::<Vec<_>>().join(" + ")
    }
}

/// Reads a hotkey such as `Ctrl+Shift+V`. An empty string is `Ok(None)`: the
/// hotkey is switched off.
pub fn parse(text: &str) -> Result<Option<Keys>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let (mut mask, mut key) = (0, None);
    for part in text.split('+').map(str::trim) {
        if let Some(modifier) = modifier(part) {
            mask |= modifier;
        } else if key.is_some() {
            return Err(format!("\"{text}\" names more than one key"));
        } else {
            key = Some(key_name(part).ok_or_else(|| unknown_key(part, text))?);
        }
    }
    let key = key.ok_or_else(|| format!("\"{text}\" has only modifiers and no key"))?;
    if mask == 0 && function_key(&key).is_none() {
        return Err(format!("\"{text}\" needs Ctrl, Alt, Shift or Super"));
    }
    Ok(Some(Keys { mask, key }))
}

fn unknown_key(part: &str, text: &str) -> String {
    format!("\"{part}\" in \"{text}\" is not a key rLauncher knows")
}

fn modifier(name: &str) -> Option<u32> {
    match name.to_lowercase().as_str() {
        "ctrl" | "control" => Some(CTRL),
        "alt" => Some(ALT),
        "shift" => Some(SHIFT),
        "super" | "win" | "meta" => Some(SUPER),
        _ => None,
    }
}

/// The XKB name of a key, by which Hyprland binds it.
fn key_name(name: &str) -> Option<String> {
    let name = name.to_lowercase();
    named_key(&name).map(str::to_owned).or_else(|| function_key(&name)).or_else(|| letter_or_digit(&name))
}

fn named_key(name: &str) -> Option<&'static str> {
    Some(match name {
        "space" => "space",
        "enter" | "return" => "Return",
        "tab" => "Tab",
        "esc" | "escape" => "Escape",
        "backspace" => "BackSpace",
        "insert" => "Insert",
        "delete" | "del" => "Delete",
        "home" => "Home",
        "end" => "End",
        "pageup" => "Prior",
        "pagedown" => "Next",
        "left" => "Left",
        "up" => "Up",
        "right" => "Right",
        "down" => "Down",
        ";" => "semicolon",
        "=" => "equal",
        "," => "comma",
        "-" => "minus",
        "." => "period",
        "/" => "slash",
        "`" => "grave",
        "[" => "bracketleft",
        "\\" => "backslash",
        "]" => "bracketright",
        "'" => "apostrophe",
        _ => return None,
    })
}

fn function_key(name: &str) -> Option<String> {
    let number: u32 = name.strip_prefix(['f', 'F'])?.parse().ok()?;
    FUNCTION_KEYS.contains(&number).then(|| format!("F{number}"))
}

fn letter_or_digit(name: &str) -> Option<String> {
    let mut characters = name.chars();
    let (character, None) = (characters.next()?, characters.next()) else {
        return None;
    };
    character.is_ascii_alphanumeric().then(|| name.to_owned())
}

/// What a second `rLauncher` process can ask of the running one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Remote {
    Toggle(Mode),
    Quit,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(text: &str) -> String {
        parse(text).unwrap().unwrap().written()
    }

    #[test]
    fn parses_modifiers_and_keys_in_any_case_and_order() {
        assert_eq!(written("Alt+Space"), "ALT + space");
        assert_eq!(written("ctrl + SHIFT + v"), "CTRL + SHIFT + v");
        assert_eq!(written("V+Shift+Ctrl"), "CTRL + SHIFT + v");
        assert_eq!(written("Super+Ctrl+Alt+1"), "SUPER + CTRL + ALT + 1");
        assert_eq!(written("Shift+Super+Enter"), "SUPER + SHIFT + Return");
        assert_eq!(written("Win+A"), "SUPER + a");
    }

    #[test]
    fn modifiers_have_the_masks_hyprland_lists() {
        assert_eq!(parse("Super+Ctrl+Alt+Shift+A").unwrap().unwrap().mask, 64 + 4 + 8 + 1);
        assert_eq!(parse("Alt+Shift+V"), Ok(Some(Keys { mask: 9, key: "V".to_owned() })));
        assert_ne!(parse("Alt+Shift+V"), Ok(Some(Keys { mask: 8, key: "v".to_owned() })));
    }

    #[test]
    fn parses_punctuation_and_function_keys() {
        assert_eq!(written("Ctrl+;"), "CTRL + semicolon");
        assert_eq!(written("Alt+`"), "ALT + grave");
        assert_eq!(written(r"Ctrl+\"), "CTRL + backslash");
        assert_eq!(written("Ctrl+F5"), "CTRL + F5");
        assert_eq!(written("Alt+F"), "ALT + f");
        assert_eq!(written("F1"), "F1");
        assert_eq!(written("F24"), "F24");
    }

    #[test]
    fn empty_text_switches_the_hotkey_off() {
        assert_eq!(parse(""), Ok(None));
        assert_eq!(parse("   "), Ok(None));
    }

    #[test]
    fn rejects_what_cannot_be_a_hotkey() {
        let rejected = [
            "Space",       // a bare key would swallow ordinary typing
            "Ctrl+Alt",    // no key
            "Ctrl+A+B",    // two keys
            "Ctrl+Banana", // unknown key
            "Ctrl++",      // empty key name
            "Ctrl+F25",    // no such function key
            "Ctrl+F0",
            "Hyper+A", // unknown modifier reads as a second key
        ];
        for text in rejected {
            assert!(parse(text).is_err(), "{text} should be rejected");
        }
    }

    #[test]
    fn errors_quote_the_offending_text() {
        assert!(parse("Ctrl+Banana").unwrap_err().contains("Banana"));
        assert!(parse("Space").unwrap_err().contains("needs Ctrl"));
    }
}
