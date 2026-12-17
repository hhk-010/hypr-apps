//! On Windows: the light or dark mode set for apps, and the accent colour in
//! the shade Windows itself uses for accent text in that mode.

use std::ffi::c_void;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RegGetValueW,
};
use windows::core::{PCWSTR, w};

use super::SystemTheme;
use crate::config::Rgb;

const PERSONALIZE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
const ACCENT: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent");

pub fn read() -> Option<SystemTheme> {
    let light = read_value(PERSONALIZE, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD)?;
    let light = light.first().is_some_and(|byte| *byte != 0);
    let accent = read_value(ACCENT, w!("AccentPalette"), RRF_RT_REG_BINARY).and_then(|bytes| accent(&bytes, light));
    Some(SystemTheme::Mode { light, accent })
}

/// A value of the current user's, as its bytes.
fn read_value(key: PCWSTR, value: PCWSTR, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let mut data = vec![0u8; 64];
    let mut size = data.len() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            kind,
            None,
            Some(data.as_mut_ptr().cast::<c_void>()),
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    data.truncate(size as usize);
    Some(data)
}

/// `AccentPalette` holds eight colours as red, green, blue and alpha: three
/// lighter shades of the accent, the accent, then darker shades. Windows
/// draws accent text with the second lighter shade in dark mode and the
/// first darker one in light mode, so it stays readable on either.
fn accent(palette: &[u8], light: bool) -> Option<Rgb> {
    let shade = if light { 4 } else { 1 };
    let colour = palette.get(shade * 4..shade * 4 + 3)?;
    Some(Rgb(colour[0], colour[1], colour[2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accent_shade_suits_the_mode() {
        let palette: Vec<u8> = (0..8u8).flat_map(|shade| [shade, shade, shade, 0xff]).collect();
        assert_eq!(accent(&palette, false), Some(Rgb(1, 1, 1)));
        assert_eq!(accent(&palette, true), Some(Rgb(4, 4, 4)));
        assert_eq!(accent(&palette[..8], true), None, "a short palette has no accent");
    }

    #[test]
    #[ignore = "reads this PC's theme settings"]
    fn this_pc_names_light_or_dark() {
        assert!(read().is_some());
    }
}
