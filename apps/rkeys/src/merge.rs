//! Runs of the same bind become one row, as `hypr-keybind-index` merges them:
//! workspaces 1 to 9 are `1–9`, the four directions are `H J K L` and the
//! arrows, and two keys for one action are one row with both.

use std::collections::HashMap;

use crate::sheet::{Bind, Chord, Sequence};

const DIRECTIONS: [&str; 4] = ["left", "down", "up", "right"];
const LETTERS: [&str; 4] = ["H", "J", "K", "L"];
const ARROWS: [&str; 4] = ["←", "↓", "↑", "→"];

/// Merges a section's binds, each pressed one way, keeping the order in
/// which each merged row first appears. `title` names the section, for a run
/// of binds described only by their number (the leader's "send to workspace"
/// keys are called "1", "2", ...).
pub fn merge(binds: Vec<Bind>, title: &str) -> Vec<Bind> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<Bind>> = HashMap::new();
    for bind in binds {
        let group = group_of(&bind);
        if !groups.contains_key(&group) {
            order.push(group.clone());
        }
        groups.entry(group).or_default().push(bind);
    }
    order.into_iter().filter_map(|group| groups.remove(&group).map(|binds| collapse(&group, binds, title))).collect()
}

/// What makes binds one row: a digit run, a family of directions, or the
/// same description.
fn group_of(bind: &Bind) -> String {
    let Some((lead, last)) = single(bind) else { return format!("desc|{}", bind.desc) };
    let lead: Vec<String> = lead.iter().map(chord_text).collect();
    let lead = lead.join(" ");
    let mods = last.mods.join("+");
    let key = last.keys.first().map(String::as_str).unwrap_or_default();
    if key.len() == 1 && key.as_bytes()[0].is_ascii_digit() {
        return format!("digit|{lead}|{mods}|{}", numbered(&bind.desc));
    }
    if let Some((prefix, _)) = direction(&bind.desc)
        && (LETTERS.contains(&key) || ARROWS.contains(&key))
    {
        return format!("dir|{lead}|{mods}|{prefix}");
    }
    format!("desc|{}", bind.desc)
}

fn collapse(group: &str, mut binds: Vec<Bind>, title: &str) -> Bind {
    if binds.len() == 1 {
        return binds.remove(0);
    }
    let first = binds[0].clone();
    let Some((lead, last)) = single(&first) else { return alternatives(first, binds) };
    let with = |keys: Vec<String>| -> Sequence {
        let mut sequence = lead.to_vec();
        sequence.push(Chord { mods: last.mods.clone(), keys });
        sequence
    };
    if group.starts_with("digit|") {
        let mut digits: Vec<String> =
            binds.iter().filter_map(|bind| Some(single(bind)?.1.keys.first()?.clone())).collect();
        digits.sort_by_key(|digit| ordinal(digit));
        let span = spans(&digits);
        let desc = numbered(&first.desc);
        let desc = if desc == "N" { format!("{} N", capitalised(title)) } else { desc };
        return Bind { desc, keys: vec![with(vec![span])] };
    }
    if group.starts_with("dir|") {
        let keys: Vec<&str> =
            binds.iter().filter_map(|bind| single(bind)?.1.keys.first().map(String::as_str)).collect();
        let dirs: Vec<&str> = binds.iter().filter_map(|bind| Some(direction(&bind.desc)?.1)).collect();
        let present = |family: [&str; 4]| -> Vec<String> {
            family.iter().filter(|key| keys.contains(key)).map(|key| (*key).to_owned()).collect()
        };
        let prefix = direction(&first.desc).map(|(prefix, _)| prefix).unwrap_or_default();
        let named: Vec<&str> = DIRECTIONS.into_iter().filter(|dir| dirs.contains(dir)).collect();
        let keys = [present(LETTERS), present(ARROWS)].into_iter().filter(|keys| !keys.is_empty()).map(with).collect();
        return Bind { desc: format!("{prefix} {}", named.join(" / ")), keys };
    }
    alternatives(first, binds)
}

/// One action with several keys: every way of pressing it, once each.
fn alternatives(first: Bind, binds: Vec<Bind>) -> Bind {
    let mut keys: Vec<Sequence> = Vec::new();
    for sequence in binds.into_iter().flat_map(|bind| bind.keys) {
        if !keys.contains(&sequence) {
            keys.push(sequence);
        }
    }
    Bind { desc: first.desc, keys }
}

/// A bind pressed only one way, split into what comes before its last chord
/// and that chord.
fn single(bind: &Bind) -> Option<(&[Chord], &Chord)> {
    let [sequence] = bind.keys.as_slice() else { return None };
    let (last, lead) = sequence.split_last()?;
    Some((lead, last))
}

fn chord_text(chord: &Chord) -> String {
    chord.mods.iter().chain(&chord.keys).cloned().collect::<Vec<_>>().join("+")
}

/// "Go to workspace 1" as "Go to workspace N".
fn numbered(desc: &str) -> String {
    let mut out = String::new();
    let mut in_number = false;
    for character in desc.chars() {
        if character.is_ascii_digit() {
            if !in_number {
                out.push('N');
            }
            in_number = true;
        } else {
            out.push(character);
            in_number = false;
        }
    }
    out
}

/// "Focus left" as ("Focus", "left").
fn direction(desc: &str) -> Option<(&str, &'static str)> {
    let (prefix, last) = desc.rsplit_once(' ')?;
    let dir = DIRECTIONS.into_iter().find(|dir| *dir == last)?;
    Some((prefix, dir))
}

/// Sorted digits as the runs they make, `1–3 5`: a cheat sheet that wrote
/// `1–5` would say 4 is bound too.
fn spans(digits: &[String]) -> String {
    let mut runs: Vec<(&str, &str)> = Vec::new();
    for digit in digits {
        match runs.last_mut() {
            Some((_, high)) if ordinal(high) + 1 == ordinal(digit) => *high = digit,
            Some((_, high)) if *high == digit.as_str() => {}
            _ => runs.push((digit, digit)),
        }
    }
    let runs: Vec<String> = runs
        .into_iter()
        .map(|(low, high)| if low == high { low.to_owned() } else { format!("{low}–{high}") })
        .collect();
    runs.join(" ")
}

/// 0 comes after 9, as on the keyboard.
fn ordinal(digit: &str) -> u32 {
    match digit.parse::<u32>() {
        Ok(0) => 10,
        Ok(number) => number,
        Err(_) => u32::MAX,
    }
}

pub fn capitalised(text: &str) -> String {
    let mut characters = text.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn super_bind(desc: &str, mods: &[&str], key: &str) -> Bind {
        Bind::new(desc, vec![Chord::new(mods, key)])
    }

    #[test]
    fn a_run_of_workspaces_becomes_one_row_with_a_span() {
        let binds = (1..=9).rev().map(|n| super_bind(&format!("Go to workspace {n}"), &["Super"], &n.to_string()));
        let merged = merge(binds.collect(), "Workspaces");
        assert_eq!(merged, [super_bind("Go to workspace N", &["Super"], "1–9")]);
    }

    #[test]
    fn different_modifiers_or_words_stay_apart() {
        let binds = vec![
            super_bind("Go to workspace 1", &["Super"], "1"),
            super_bind("Send window to workspace 1", &["Super", "Shift"], "1"),
            super_bind("Go to workspace 2", &["Super"], "2"),
        ];
        let merged = merge(binds, "Workspaces");
        assert_eq!(
            merged.iter().map(|bind| bind.desc.as_str()).collect::<Vec<_>>(),
            ["Go to workspace N", "Send window to workspace 1"]
        );
    }

    #[test]
    fn directions_become_letters_and_arrows_in_vim_order() {
        let binds = ["L", "H", "Right", "K", "J", "Left", "Up", "Down"]
            .into_iter()
            .map(|key| {
                let (dir, key) = match key {
                    "H" | "Left" => ("left", if key == "H" { "H" } else { "←" }),
                    "J" | "Down" => ("down", if key == "J" { "J" } else { "↓" }),
                    "K" | "Up" => ("up", if key == "K" { "K" } else { "↑" }),
                    _ => ("right", if key == "L" { "L" } else { "→" }),
                };
                super_bind(&format!("Focus {dir}"), &["Super"], key)
            })
            .collect();
        let merged = merge(binds, "Windows");
        let chord = |keys: [&str; 4]| vec![Chord { mods: vec!["Super".into()], keys: keys.map(String::from).to_vec() }];
        assert_eq!(
            merged,
            [Bind { desc: "Focus left / down / up / right".into(), keys: vec![chord(LETTERS), chord(ARROWS)] }]
        );
    }

    #[test]
    fn two_keys_for_one_action_are_one_row_with_both() {
        let binds = vec![
            super_bind("Play / pause", &[], "Play"),
            super_bind("Next track", &[], "Next"),
            super_bind("Play / pause", &[], "Pause"),
            super_bind("Play / pause", &["Super", "Shift"], "M"),
            super_bind("Play / pause", &[], "Play"),
        ];
        let merged = merge(binds, "Media");
        assert_eq!(merged[0].desc, "Play / pause");
        assert_eq!(
            merged[0].keys,
            [vec![Chord::alone("Play")], vec![Chord::alone("Pause")], vec![Chord::new(&["Super", "Shift"], "M")]]
        );
        assert_eq!(merged[1].desc, "Next track");
    }

    #[test]
    fn keys_after_a_leader_merge_on_their_last_chord() {
        let binds = ["1", "2", "3"]
            .into_iter()
            .map(|n| Bind::new(n, vec![Chord::alone("Leader"), Chord::alone("W"), Chord::alone("S"), Chord::alone(n)]))
            .collect();
        let merged = merge(binds, "send to workspace");
        assert_eq!(
            merged,
            [Bind::new(
                "Send to workspace N",
                vec![Chord::alone("Leader"), Chord::alone("W"), Chord::alone("S"), Chord::alone("1–3")]
            )]
        );
    }

    #[test]
    fn a_gap_in_a_run_of_digits_is_shown() {
        let binds =
            [1, 2, 3, 5].into_iter().map(|n| super_bind(&format!("Go to workspace {n}"), &["Super"], &n.to_string()));
        assert_eq!(merge(binds.collect(), "Workspaces")[0].keys[0][0].keys, ["1–3 5"]);
        let binds = [1, 3].into_iter().map(|n| super_bind(&format!("Go to workspace {n}"), &["Super"], &n.to_string()));
        assert_eq!(merge(binds.collect(), "Workspaces")[0].keys[0][0].keys, ["1 3"]);
    }

    #[test]
    fn nought_comes_after_nine() {
        let binds = ["0", "9"].into_iter().map(|n| super_bind(&format!("Window {n}"), &["Alt"], n)).collect();
        assert_eq!(merge(binds, "Windows")[0].keys[0][0].keys, ["9–0"]);
    }
}
