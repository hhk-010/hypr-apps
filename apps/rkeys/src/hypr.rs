//! Hyprland's binds and the leader keys, read as `hypr-keybind-index` reads
//! them. The keys come from the running Hyprland (its `binds` list), so the
//! sheet shows what is really bound. Which section a global bind goes in
//! comes from the bind files: a bind belongs under the `-- N. Name` heading
//! above the line that writes its description out as a literal
//! (`description = "..."`, or `"..." .. n` as the start of one).
//!
//! The leader is a tree of submaps (`leader`, `leader a`, `leader a d`):
//! each submap is a section, its binds are sequences that start with the
//! leader, and a bind whose description starts with `+` names the group it
//! opens rather than doing something.

use serde::Deserialize;

use crate::merge::{capitalised, merge};
use crate::sheet::{Bind, Chord, Part, Place, Section};

/// One of Hyprland's binds, as its `binds` list has it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct HyprBind {
    pub modmask: u32,
    pub submap: String,
    pub key: String,
    pub keycode: u32,
    pub release: bool,
    pub has_description: bool,
    pub description: String,
}

pub fn binds_of(json: serde_json::Value) -> Result<Vec<HyprBind>, String> {
    serde_json::from_value(json).map_err(|problem| format!("Hyprland's binds were not as expected: {problem}"))
}

/// The headings of the bind files, and the descriptions written under each.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Categories {
    literals: Vec<Literal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Literal {
    number: u32,
    heading: String,
    text: String,
    /// Written as the start of a description (`"Go to workspace " .. i`).
    prefix: bool,
}

/// The heading of a bind no heading claims.
const OTHER: (u32, &str) = (99, "Other");

impl Categories {
    /// Takes in one bind file. A file's lines before its first heading count
    /// for nothing.
    pub fn read(&mut self, text: &str) {
        let mut heading: Option<(u32, String)> = None;
        for line in text.lines() {
            if let Some(found) = heading_of(line) {
                heading = Some(found);
                continue;
            }
            let Some((number, name)) = &heading else { continue };
            let Some((text, prefix)) = description_in(line) else { continue };
            self.literals.push(Literal { number: *number, heading: name.clone(), text, prefix });
        }
    }

    /// The heading a description is written under: its exact text first,
    /// then the longest literal it starts with, then the heading an extra bind names.
    fn of(&self, desc: &str, extra: Option<&str>) -> (u32, String) {
        let found = self
            .literals
            .iter()
            .find(|literal| !literal.prefix && literal.text == desc)
            .or_else(|| {
                // The longest prefix, so `"Move window to workspace " .. i`
                // wins over an earlier `"Move " .. dir`; an empty one says
                // nothing.
                self.literals
                    .iter()
                    .filter(|literal| literal.prefix && !literal.text.is_empty() && desc.starts_with(&literal.text))
                    .max_by_key(|literal| literal.text.len())
            })
            .or_else(|| extra.and_then(|extra| self.literals.iter().find(|literal| literal.heading == extra)));
        match found {
            Some(literal) => (literal.number, literal.heading.clone()),
            None => (OTHER.0, OTHER.1.to_owned()),
        }
    }
}

/// The literal a line writes as its `description` (`description = "..."`,
/// spaces around `=` or not, single or double quotes, `\"` inside), and
/// whether it is only the start of one (`"..." .. n`).
fn description_in(line: &str) -> Option<(String, bool)> {
    let mut rest = line;
    while let Some(at) = rest.find("description") {
        rest = &rest[at + "description".len()..];
        let Some(value) = rest.trim_start().strip_prefix('=') else { continue };
        let value = value.trim_start();
        let Some(quote) = value.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
        let mut text = String::new();
        let mut characters = value[1..].char_indices();
        while let Some((at, character)) = characters.next() {
            match character {
                '\\' => text.extend(characters.next().map(|(_, escaped)| escaped)),
                c if c == quote => {
                    let after = &value[1 + at + 1..];
                    return Some((text, after.trim_start().starts_with("..")));
                }
                c => text.push(c),
            }
        }
        return None;
    }
    None
}

/// `-- 3. Workspaces` as (3, "Workspaces"). What follows the name, a note
/// after a colon or in brackets at the end, is left off.
fn heading_of(line: &str) -> Option<(u32, String)> {
    let rest = line.strip_prefix("-- ")?;
    let (number, name) = rest.split_once(". ")?;
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let name = name.split(": ").next().unwrap_or(name);
    let name = match name.find(" (") {
        Some(at) if name.ends_with(')') => &name[..at],
        _ => name,
    };
    Some((number.parse().ok()?, name.trim_end().to_owned()))
}

/// Globals that other code binds without a description (HyprVim), by
/// modmask and key, with the heading they belong under.
const EXTRAS: [(u32, &str, &str, &str); 2] = [
    (64, "semicolon", "Vim mode in any app (HyprVim: gh or :help lists its keys)", "Clipboard and tools"),
    (65, "SLASH", "Which-key for Vim mode (HyprVim): the keys of the mode you are in", "Clipboard and tools"),
];

/// Hyprland's modifiers in the order a key cap row shows them. Every bit of
/// the modmask has a name, so a bind on AltGr never reads as a different
/// key without it.
fn mods_of(modmask: u32) -> Vec<String> {
    [("Super", 64), ("Ctrl", 4), ("Alt", 8), ("AltGr", 128), ("Shift", 1), ("Mod3", 32), ("Caps", 2), ("Mod2", 16)]
        .into_iter()
        .filter(|(_, bit)| modmask & bit != 0)
        .map(|(name, _)| name.to_owned())
        .collect()
}

/// Binds by keycode: the digits (bound by keycode so any layout works) and
/// the keys kanata sends for its double taps and chords.
fn code_name(keycode: u32) -> Option<&'static str> {
    Some(match keycode {
        10..=18 => ["1", "2", "3", "4", "5", "6", "7", "8", "9"][keycode as usize - 10],
        19 => "0",
        192 => "Alt ×2",
        193 => "Shift ×2",
        194 => "Ctrl ×2",
        196 => "Right Alt",
        197 => "f + j",
        _ => return None,
    })
}

/// Hyprland's key names as a key cap writes them.
fn key_name(key: &str) -> Option<&'static str> {
    Some(match key {
        "Return" => "Enter",
        "Escape" => "Esc",
        "bracketleft" => "[",
        "bracketright" => "]",
        "period" => ".",
        "comma" => ",",
        "slash" | "SLASH" => "/",
        "minus" => "-",
        "equal" => "=",
        "semicolon" => ";",
        "Left" => "←",
        "Right" => "→",
        "Up" => "↑",
        "Down" => "↓",
        "mouse:272" => "Left drag",
        "mouse:273" => "Right drag",
        "mouse_down" => "Scroll ↓",
        "mouse_up" => "Scroll ↑",
        "Print" => "PrtSc",
        "XF86AudioRaiseVolume" => "Vol +",
        "XF86AudioLowerVolume" => "Vol −",
        "XF86AudioMute" => "Mute",
        "XF86AudioMicMute" => "Mic mute",
        "XF86AudioPlay" => "Play",
        "XF86AudioPause" => "Pause",
        "XF86AudioNext" => "Next",
        "XF86AudioPrev" => "Prev",
        "XF86MonBrightnessUp" => "Bright +",
        "XF86MonBrightnessDown" => "Bright −",
        "XF86Calculator" => "Calculator",
        "XF86TouchpadToggle" => "Touchpad",
        _ => return None,
    })
}

/// A leader bind's key as Hyprland names it: a bind by keycode (`code:11`)
/// has no key, so its code's name stands in.
fn leader_key(bind: &HyprBind) -> String {
    if !bind.key.is_empty() {
        return bind.key.clone();
    }
    code_name(bind.keycode).map_or_else(|| format!("code:{}", bind.keycode), str::to_owned)
}

fn key_label(bind: &HyprBind) -> String {
    if bind.key == "Super_L" {
        return "Super tap".to_owned();
    }
    if bind.key.is_empty() && bind.keycode == 196 {
        return if bind.release { "Right Alt released" } else { "Right Alt held" }.to_owned();
    }
    if bind.key.is_empty() {
        return code_name(bind.keycode).map_or_else(|| format!("code:{}", bind.keycode), str::to_owned);
    }
    match key_name(&bind.key) {
        Some(name) => name.to_owned(),
        None if bind.key.chars().count() == 1 => bind.key.to_uppercase(),
        None => bind.key.clone(),
    }
}

/// "Double Ctrl: terminal (Ghostty)" on the `Ctrl ×2` cap reads as "Terminal
/// (Ghostty)": the cap already says which key it is.
fn tidy(desc: &str) -> String {
    let Some((head, rest)) = desc.split_once(": ") else { return desc.to_owned() };
    let doubled =
        head.strip_prefix("Double ").is_some_and(|key| key.chars().all(|c| c.is_ascii_alphabetic() || c == ' '));
    let named = ["Hold Right Alt", "Release Right Alt", "f + j together", "Tap Super"].contains(&head);
    if doubled || named { capitalised(rest) } else { desc.to_owned() }
}

/// The global binds, one section per heading in heading order, each with its
/// runs merged.
pub fn hyprland_part(binds: &[HyprBind], categories: &Categories) -> Part {
    let mut headed: Vec<(u32, String, Bind)> = Vec::new();
    for bind in binds.iter().filter(|bind| bind.submap.is_empty()) {
        let extra = EXTRAS.iter().find(|(modmask, key, ..)| *modmask == bind.modmask && *key == bind.key);
        let raw = match (bind.has_description && !bind.description.is_empty(), extra) {
            (true, _) => bind.description.as_str(),
            (false, Some((_, _, desc, _))) => desc,
            (false, None) => continue,
        };
        let (number, heading) = categories.of(raw, extra.map(|(.., heading)| *heading));
        let special = bind.key == "Super_L" || (bind.key.is_empty() && bind.keycode >= 192);
        let desc = if special { tidy(raw) } else { raw.to_owned() };
        let mods = if bind.key == "Super_L" { Vec::new() } else { mods_of(bind.modmask) };
        let chord = Chord { mods, keys: vec![key_label(bind)] };
        headed.push((number, heading, Bind { desc, keys: vec![vec![chord]] }));
    }
    let mut numbers: Vec<u32> = headed.iter().map(|(number, ..)| *number).collect();
    numbers.sort_unstable();
    numbers.dedup();
    let sections = numbers
        .into_iter()
        .filter_map(|number| {
            let mut title = None;
            let mut binds = Vec::new();
            for (at, heading, bind) in &headed {
                if *at == number {
                    title.get_or_insert_with(|| heading.clone());
                    binds.push(bind.clone());
                }
            }
            let title = title?;
            Some(Section { binds: merge(binds, &title), title })
        })
        .collect();
    Part { place: Place::Hyprland, sections, trouble: None }
}

/// A leader key as its cap writes it: the key typed, with Shift for a
/// capital, and a shifted symbol as the symbol it types.
fn leader_chord(key: &str, modmask: u32) -> Chord {
    let lower = key.to_lowercase();
    let shift = modmask & 1 != 0;
    let shifted = match lower.as_str() {
        "slash" => Some("?"),
        "bracketleft" => Some("{"),
        "bracketright" => Some("}"),
        "comma" => Some("<"),
        "period" => Some(">"),
        "semicolon" => Some(":"),
        "minus" => Some("_"),
        "equal" => Some("+"),
        _ => None,
    };
    if shift && let Some(symbol) = shifted {
        return Chord { mods: mods_of(modmask & !1), keys: vec![symbol.to_owned()] };
    }
    let name = match lower.as_str() {
        "space" => "Space".to_owned(),
        "return" | "enter" => "Enter".to_owned(),
        "tab" => "Tab".to_owned(),
        "escape" => "Esc".to_owned(),
        "backspace" => "Backspace".to_owned(),
        "slash" => "/".to_owned(),
        "bracketleft" => "[".to_owned(),
        "bracketright" => "]".to_owned(),
        "comma" => ",".to_owned(),
        "period" => ".".to_owned(),
        "semicolon" => ";".to_owned(),
        "minus" => "-".to_owned(),
        "equal" => "=".to_owned(),
        other if other.chars().count() == 1 => other.to_uppercase(),
        _ => key.to_owned(),
    };
    Chord { mods: mods_of(modmask), keys: vec![name] }
}

/// The leader's keys: a section per submap, in the order the tree reads
/// (`leader`, `leader a`, `leader a d`, `leader g`), titled by the groups
/// that lead to it. Esc and BackSpace, which close the leader and step back
/// in every submap, are left out, as are the binds with no description that
/// only keep modifiers and clicks from closing it.
pub fn leader_part(binds: &[HyprBind]) -> Part {
    let in_leader = |bind: &&HyprBind| bind.submap == "leader" || bind.submap.starts_with("leader ");
    let binds: Vec<&HyprBind> = binds
        .iter()
        .filter(in_leader)
        .filter(|bind| !bind.description.is_empty())
        .filter(|bind| bind.modmask != 0 || !["escape", "backspace"].contains(&bind.key.to_lowercase().as_str()))
        .collect();
    // A group's bind names the submap it opens, as leader.lua names it.
    let titles: Vec<(String, String)> = binds
        .iter()
        .filter_map(|bind| {
            let title = bind.description.strip_prefix('+')?;
            Some((format!("{} {}", bind.submap, leader_key(bind).to_lowercase()), capitalised(title)))
        })
        .collect();
    let title_of = |submap: &str| titles.iter().find(|(name, _)| name == submap).map(|(_, title)| title.clone());
    let mut submaps: Vec<&str> = binds.iter().map(|bind| bind.submap.as_str()).collect();
    submaps.sort_unstable();
    submaps.dedup();
    let sections = submaps
        .into_iter()
        .filter_map(|submap| {
            let words: Vec<&str> = submap.split(' ').skip(1).collect();
            let title = if words.is_empty() {
                "After the leader".to_owned()
            } else {
                (1..=words.len())
                    .map(|depth| {
                        let name = format!("leader {}", words[..depth].join(" "));
                        title_of(&name).unwrap_or_else(|| words[depth - 1].to_owned())
                    })
                    .collect::<Vec<_>>()
                    .join(" › ")
            };
            let mut lead = vec![Chord::alone("Leader")];
            lead.extend(words.iter().map(|word| leader_chord(word, 0)));
            let mut actions: Vec<&&HyprBind> =
                binds.iter().filter(|bind| bind.submap == submap && !bind.description.starts_with('+')).collect();
            // Hyprland lists a submap's binds in no useful order.
            actions.sort_by_key(|bind| (sort_key(&leader_key(bind)), bind.modmask));
            let actions = actions
                .into_iter()
                .map(|bind| {
                    let mut sequence = lead.clone();
                    sequence.push(leader_chord(&leader_key(bind), bind.modmask));
                    Bind { desc: bind.description.clone(), keys: vec![sequence] }
                })
                .collect::<Vec<_>>();
            if actions.is_empty() {
                return None;
            }
            let last_title = title.rsplit(" › ").next().unwrap_or(&title).to_owned();
            Some(Section { binds: merge(actions, &last_title), title })
        })
        .collect();
    Part { place: Place::Leader, sections, trouble: None }
}

/// Letters and digits first, as a keyboard reads, then the named keys.
fn sort_key(key: &str) -> (bool, String) {
    let lower = key.to_lowercase();
    (lower.chars().count() != 1, lower)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BINDS_LUA: &str = include_str!("../fixtures/binds.lua");
    const LEADER_LUA: &str = include_str!("../fixtures/leader.lua");
    const BINDS_JSON: &str = include_str!("../fixtures/binds.json");

    fn fixtures() -> (Vec<HyprBind>, Categories) {
        let binds = binds_of(serde_json::from_str(BINDS_JSON).unwrap()).unwrap();
        let mut categories = Categories::default();
        categories.read(BINDS_LUA);
        categories.read(LEADER_LUA);
        (binds, categories)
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

    fn find<'a>(part: &'a Part, desc: &str) -> (&'a str, &'a Bind) {
        part.sections
            .iter()
            .find_map(|section| Some((section.title.as_str(), section.binds.iter().find(|bind| bind.desc == desc)?)))
            .unwrap_or_else(|| panic!("no bind {desc:?} in {part:#?}"))
    }

    #[test]
    fn headings_are_read_with_their_number_and_without_a_trailing_note() {
        assert_eq!(heading_of("-- 3. Workspaces"), Some((3, "Workspaces".into())));
        assert_eq!(heading_of("-- 7. Media and hardware keys"), Some((7, "Media and hardware keys".into())));
        assert_eq!(heading_of("-- 2. Windows (and the scratchpad)"), Some((2, "Windows".into())));
        let voice =
            "-- 4. Voice typing: rDictate (~/projects/personal-apps, apps/rdictate) keeps Whisper's model in memory";
        assert_eq!(heading_of(voice), Some((4, "Voice typing".into())));
        assert_eq!(heading_of("-- Keymap ----"), None);
        assert_eq!(heading_of("--   SUPER + letter  apps"), None);
    }

    #[test]
    fn the_sections_follow_the_headings_of_the_bind_files() {
        let (binds, categories) = fixtures();
        let part = hyprland_part(&binds, &categories);
        let titles: Vec<&str> = part.sections.iter().map(|section| section.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Apps",
                "Windows",
                "Workspaces",
                "Voice typing",
                "Clipboard and tools",
                "Media and hardware keys",
                "Other"
            ]
        );
    }

    #[test]
    fn a_description_built_from_a_literal_and_a_number_finds_its_heading() {
        let (binds, categories) = fixtures();
        let part = hyprland_part(&binds, &categories);
        let (section, bind) = find(&part, "Go to workspace N");
        assert_eq!((section, caps(bind)), ("Workspaces", vec!["Super 1–3".to_owned()]));
        let (section, _) = find(&part, "Focus left / down / up / right");
        assert_eq!(section, "Windows", "\"Focus \" .. dir is a prefix");
    }

    #[test]
    fn the_leaders_own_keys_join_the_apps_from_leader_lua() {
        let (binds, categories) = fixtures();
        let part = hyprland_part(&binds, &categories);
        let (section, bind) = find(&part, "Leader keys (Space: app launcher)");
        assert_eq!((section, caps(bind)), ("Apps", vec!["Super tap".to_owned()]));
        let (section, bind) = find(&part, "Leader keys");
        assert_eq!((section, caps(bind)), ("Apps", vec!["f + j".to_owned()]));
    }

    #[test]
    fn kanatas_keys_read_as_what_they_are_and_lose_the_key_from_their_description() {
        let (binds, categories) = fixtures();
        let part = hyprland_part(&binds, &categories);
        let (_, bind) = find(&part, "Terminal (Ghostty)");
        assert_eq!(caps(bind), ["Super Enter", "Ctrl ×2"]);
        let (_, bind) = find(&part, "Talk (push-to-talk)");
        assert_eq!(caps(bind), ["Right Alt held"]);
        let (_, bind) = find(&part, "Type what you said");
        assert_eq!(caps(bind), ["Right Alt released"]);
    }

    #[test]
    fn keys_are_named_as_their_caps_read() {
        let (binds, categories) = fixtures();
        let part = hyprland_part(&binds, &categories);
        assert_eq!(caps(find(&part, "Screenshot region").1), ["PrtSc"]);
        assert_eq!(caps(find(&part, "Screenshot fullscreen").1), ["Super PrtSc"]);
        assert_eq!(caps(find(&part, "WhatsApp Business (popup)").1), ["Super Shift S"]);
        assert_eq!(caps(find(&part, "Next workspace").1), ["Super ]", "Super Scroll ↓"]);
        assert_eq!(caps(find(&part, "Play / pause").1), ["Play", "Pause", "Super Shift M"]);
        assert_eq!(caps(find(&part, "Focus left / down / up / right").1), ["Super H J K L", "Super ← ↓ ↑ →"]);
    }

    #[test]
    fn hyprvims_undescribed_globals_are_listed_and_other_undescribed_ones_are_not() {
        let (binds, categories) = fixtures();
        let part = hyprland_part(&binds, &categories);
        let (section, bind) = find(&part, "Vim mode in any app (HyprVim: gh or :help lists its keys)");
        assert_eq!((section, caps(bind)), ("Clipboard and tools", vec!["Super ;".to_owned()]));
        let descriptions: Vec<&str> =
            part.sections.iter().flat_map(|section| &section.binds).map(|bind| bind.desc.as_str()).collect();
        assert!(!descriptions.contains(&""));
        assert_eq!(find(&part, "Something no heading names").0, "Other");
    }

    #[test]
    fn the_leader_is_a_section_per_submap_titled_by_the_groups_that_open_it() {
        let (binds, _) = fixtures();
        let part = leader_part(&binds);
        let titles: Vec<&str> = part.sections.iter().map(|section| section.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "After the leader",
                "Apps",
                "Apps › Downloads (Sonarr, Radarr, Prowlarr, qBittorrent)",
                "Move",
                "Window",
                "Window › Send to workspace"
            ]
        );
    }

    #[test]
    fn leader_keys_are_sequences_from_the_leader() {
        let (binds, _) = fixtures();
        let part = leader_part(&binds);
        assert_eq!(
            caps(find(&part, "Claude Code (rAgents popup: what each session does, the limits)").1),
            ["Leader › A › U"]
        );
        assert_eq!(caps(find(&part, "Torrents (qBittorrent, on Media)").1), ["Leader › A › D › Q"]);
        assert_eq!(caps(find(&part, "App launcher").1), ["Leader › Space"]);
        assert_eq!(caps(find(&part, "Keybind list (searchable)").1), ["Leader › ?"]);
        assert_eq!(caps(find(&part, "Keymap (every bind on the keyboard)").1), ["Leader › /"]);
        assert_eq!(caps(find(&part, "Scratch terminal (popup)").1), ["Leader › A › Enter"]);
        assert_eq!(caps(find(&part, "Send window to the previous workspace").1), ["Leader › M › {"]);
    }

    #[test]
    fn the_leaders_runs_merge_and_its_close_and_back_keys_are_left_out() {
        let (binds, _) = fixtures();
        let part = leader_part(&binds);
        assert_eq!(caps(find(&part, "Focus left / down / up / right").1), ["Leader › M › H J K L"]);
        assert_eq!(caps(find(&part, "Move window left").1), ["Leader › M › Shift H"]);
        assert_eq!(caps(find(&part, "Send to workspace N").1), ["Leader › W › S › 1–3"]);
        let descriptions: Vec<&str> =
            part.sections.iter().flat_map(|section| &section.binds).map(|bind| bind.desc.as_str()).collect();
        assert!(!descriptions.contains(&"Close") && !descriptions.contains(&"Back"), "{descriptions:?}");
        assert!(!descriptions.iter().any(|desc| desc.starts_with('+')), "{descriptions:?}");
    }

    #[test]
    fn every_modifier_bit_is_named_on_the_cap() {
        assert_eq!(mods_of(64 | 128), ["Super", "AltGr"]);
        assert_eq!(mods_of(4 | 1 | 32 | 2 | 16), ["Ctrl", "Shift", "Mod3", "Caps", "Mod2"]);
    }

    #[test]
    fn a_leader_key_bound_by_keycode_is_named_by_its_code() {
        let bind = |submap: &str, key: &str, keycode: u32, description: &str| HyprBind {
            submap: submap.into(),
            key: key.into(),
            keycode,
            description: description.into(),
            ..HyprBind::default()
        };
        let binds = [
            bind("leader", "w", 0, "+window"),
            bind("leader w", "s", 0, "+send to workspace"),
            bind("leader w s", "", 10, "1"),
            bind("leader w s", "", 11, "2"),
        ];
        let part = leader_part(&binds);
        let section = part.sections.iter().find(|section| section.binds[0].desc == "Send to workspace N").unwrap();
        assert_eq!(section.title, "Window › Send to workspace");
        assert_eq!(caps(&section.binds[0]), ["Leader › W › S › 1–2"]);
    }

    #[test]
    fn the_longest_prefix_decides_the_heading_and_an_empty_one_none() {
        let mut categories = Categories::default();
        categories.read(
            "-- 1. Everything\nx(description = \"\" .. name)\n-- 2. Windows\nx(description = \"Move \" .. dir)\n-- 3. Workspaces\nx(description = \"Move window to workspace \" .. i)\n",
        );
        assert_eq!(categories.of("Move window to workspace 3", None), (3, "Workspaces".into()));
        assert_eq!(categories.of("Move left", None), (2, "Windows".into()));
        assert_eq!(categories.of("Lock", None), (OTHER.0, OTHER.1.into()));
    }

    #[test]
    fn descriptions_are_read_however_they_are_quoted() {
        assert_eq!(description_in(r#"{ description="Lock" }"#), Some(("Lock".into(), false)));
        assert_eq!(description_in("{ description = 'Lock' }"), Some(("Lock".into(), false)));
        assert_eq!(description_in(r#"{ description = "Say \"hi\"" }"#), Some((r#"Say "hi""#.into(), false)));
        assert_eq!(description_in(r#"{ description = "Go to " .. i }"#), Some(("Go to ".into(), true)));
        assert_eq!(description_in(r#"{ has_description = true }"#), None);
    }

    #[test]
    fn a_list_that_is_not_binds_says_so() {
        assert!(binds_of(serde_json::json!({"error": "nope"})).is_err());
    }
}
