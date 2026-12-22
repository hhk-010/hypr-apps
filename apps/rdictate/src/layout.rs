//! The real keyboard's active layout, from Hyprland, for the name of the
//! keymap rDictate types with. The real keyboard is the main one, or the first
//! that is not a virtual keyboard while a virtual one is main, as the
//! dotfiles' `noctalia-layout-resync` picks it.

use serde::Deserialize;

#[derive(Deserialize)]
struct Devices {
    #[serde(default)]
    keyboards: Vec<Keyboard>,
}

#[derive(Deserialize)]
struct Keyboard {
    name: String,
    #[serde(default)]
    main: bool,
    #[serde(default)]
    active_keymap: String,
}

/// The layout's name, or `None` outside Hyprland. Asked on Hyprland's socket,
/// as the other apps ask it, rather than by starting hyprctl for every text.
pub fn current() -> Option<String> {
    let devices = hyprland::Hyprland::connect().ok()?.request("j/devices").ok()?;
    active(devices.as_bytes())
}

pub fn active(devices: &[u8]) -> Option<String> {
    let devices: Devices = serde_json::from_slice(devices).ok()?;
    let real = devices.keyboards.iter().filter(|keyboard| !keyboard.name.starts_with("hl-virtual-keyboard"));
    let keyboard = real.clone().find(|keyboard| keyboard.main).or_else(|| real.clone().next())?;
    Some(keyboard.active_keymap.clone()).filter(|name| !name.is_empty() && name != "none")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_keyboards_layout_is_taken() {
        let devices = br#"{"mice":[],"keyboards":[
            {"name":"at-translated-set-2-keyboard","main":false,"active_keymap":"English (US)"},
            {"name":"kanata","main":true,"active_keymap":"Arabic"}]}"#;
        assert_eq!(active(devices).as_deref(), Some("Arabic"));
    }

    #[test]
    fn a_virtual_keyboard_is_never_the_real_one() {
        let devices = br#"{"keyboards":[
            {"name":"hl-virtual-keyboard-wtype","main":true,"active_keymap":"none"},
            {"name":"kanata","main":false,"active_keymap":"English (US)"}]}"#;
        assert_eq!(active(devices).as_deref(), Some("English (US)"));
    }

    #[test]
    fn no_keyboard_or_no_name_gives_nothing() {
        assert_eq!(active(br#"{"keyboards":[]}"#), None);
        assert_eq!(active(br#"{"keyboards":[{"name":"k","main":true,"active_keymap":"none"}]}"#), None);
        assert_eq!(active(b"not json"), None);
    }
}
