//! The rain's colours: the terminal's own unless the config names others, and
//! the shades a tail goes through until it is lost in the background.

use crate::config::Look;

/// How many shades a tail has. More would be redrawn more often without
/// looking smoother.
pub const TAIL: u8 = 12;
/// The shades by number, as a `Cell` holds them: nothing, then the tail from
/// its darkest (1) to its brightest (`TAIL`), then these two.
pub const NOTHING: u8 = 0;
pub const FIRST: u8 = TAIL + 1;
pub const NOTE: u8 = TAIL + 2;

/// How much of the rain's colour is left at the very end of a tail.
const FAINTEST: f32 = 0.12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// `#00ff41`.
    pub fn from_hex(text: &str) -> Option<Rgb> {
        let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6 && digits.is_ascii())?;
        let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
        Some(Rgb(part(0)?, part(2)?, part(4)?))
    }

    /// `rgb:f8f8/baba/8989`, as a terminal answers. Each part has one to four
    /// digits, and `rgba:` has a fourth part, which says nothing about the colour.
    pub fn from_answer(text: &str) -> Option<Rgb> {
        let parts = text.strip_prefix("rgb:").or_else(|| text.strip_prefix("rgba:"))?;
        let mut parts = parts.split('/').map(|part| {
            let most =
                16u32.checked_pow(u32::try_from(part.len()).ok()?).filter(|_| (1..=4).contains(&part.len()))? - 1;
            u8::try_from(u32::from_str_radix(part, 16).ok()? * 255 / most).ok()
        });
        Some(Rgb(parts.next()??, parts.next()??, parts.next()??))
    }

    /// `share` of this colour over `under`.
    fn over(self, under: Rgb, share: f32) -> Rgb {
        let mix = |top: u8, bottom: u8| (f32::from(top) * share + f32::from(bottom) * (1.0 - share)).round() as u8;
        Rgb(mix(self.0, under.0), mix(self.1, under.1), mix(self.2, under.2))
    }
}

/// The colours a terminal can be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Green,
    Text,
    Background,
}

/// What the terminal said its colours are. Until it answers, and for one that
/// never does, the film's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terminal {
    green: Rgb,
    text: Rgb,
    background: Rgb,
}

impl Default for Terminal {
    fn default() -> Self {
        Self { green: Rgb(0, 255, 65), text: Rgb(230, 255, 235), background: Rgb(0, 0, 0) }
    }
}

impl Terminal {
    /// Whether that was news.
    pub fn learn(&mut self, slot: Slot, colour: Rgb) -> bool {
        let known = match slot {
            Slot::Green => &mut self.green,
            Slot::Text => &mut self.text,
            Slot::Background => &mut self.background,
        };
        std::mem::replace(known, colour) != colour
    }
}

/// What to send before a character of each shade. The background is never set,
/// so the terminal's own shows, see-through or not.
pub struct Shades(Vec<String>);

impl Shades {
    pub fn new(terminal: &Terminal, look: &Look) -> Shades {
        let rain = Rgb::from_hex(&look.colour).unwrap_or(terminal.green);
        let first = Rgb::from_hex(&look.first).unwrap_or(terminal.text);
        let plain = |Rgb(red, green, blue): Rgb| format!("\x1b[0;38;2;{red};{green};{blue}m");
        let tail = (1..=TAIL).map(|shade| {
            let along = f32::from(shade - 1) / f32::from(TAIL - 1);
            plain(rain.over(terminal.background, FAINTEST + (1.0 - FAINTEST) * along))
        });
        let mut shades = vec!["\x1b[0m".to_owned()];
        shades.extend(tail);
        shades.push(plain(first).replacen("[0;", "[0;1;", 1));
        shades.push(plain(terminal.text));
        Shades(shades)
    }

    pub fn of(&self, shade: u8) -> &str {
        &self.0[usize::from(shade)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminals_answer_is_read_whatever_its_number_of_digits() {
        assert_eq!(Rgb::from_answer("rgb:f8f8/baba/8989"), Some(Rgb(0xf8, 0xba, 0x89)));
        assert_eq!(Rgb::from_answer("rgb:f8/ba/89"), Some(Rgb(0xf8, 0xba, 0x89)));
        assert_eq!(Rgb::from_answer("rgba:ffff/0000/ffff/8000"), Some(Rgb(255, 0, 255)));
        for broken in ["rgb:f8/ba", "rgb:/ba/89", "rgb:12345/0/0", "rgb:xx/00/00", "#f8ba89", ""] {
            assert_eq!(Rgb::from_answer(broken), None, "{broken}");
        }
    }

    #[test]
    fn a_colour_in_the_config_is_six_hex_digits() {
        assert_eq!(Rgb::from_hex("#00ff41"), Some(Rgb(0, 255, 65)));
        for broken in ["00ff41", "#0f4", "#00ff4g", "#00ff411", "#éééé", "green"] {
            assert_eq!(Rgb::from_hex(broken), None, "{broken}");
        }
    }

    #[test]
    fn a_tail_goes_from_near_the_background_to_the_full_colour() {
        let mut terminal = Terminal::default();
        assert!(terminal.learn(Slot::Green, Rgb(200, 100, 0)));
        assert!(terminal.learn(Slot::Background, Rgb(20, 20, 20)));
        assert!(!terminal.learn(Slot::Background, Rgb(20, 20, 20)));
        let shades = Shades::new(&terminal, &Look::default());
        assert_eq!(shades.of(1), "\x1b[0;38;2;42;30;18m");
        assert_eq!(shades.of(TAIL), "\x1b[0;38;2;200;100;0m");
    }

    #[test]
    fn the_configs_colours_come_before_the_terminals() {
        let look = Look { colour: "#00ff41".to_owned(), first: "#ffffff".to_owned() };
        let shades = Shades::new(&Terminal::default(), &look);
        assert_eq!(shades.of(TAIL), "\x1b[0;38;2;0;255;65m");
        assert_eq!(shades.of(FIRST), "\x1b[0;1;38;2;255;255;255m");
    }
}
