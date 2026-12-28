//! What falls: the sets the `c` key goes through.

use serde::Deserialize;
use unicode_width::UnicodeWidthChar;

/// The film's rain is half-width katakana, digits and a few signs. The digits
/// are there twice, or 10 of them would be lost among the 46 katakana.
const FILM: &str = "ｦｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜﾝ01234567890123456789:.\"=*+-<>|";
const NUMBERS: &str = "0123456789";
const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!#$%&*+-/<=>?@";
const BINARY: &str = "01";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Set {
    Film,
    Numbers,
    Letters,
    Binary,
    Custom,
}

impl Set {
    const ALL: [Set; 5] = [Set::Film, Set::Numbers, Set::Letters, Set::Binary, Set::Custom];

    pub fn name(self) -> &'static str {
        match self {
            Set::Film => "film",
            Set::Numbers => "numbers",
            Set::Letters => "letters",
            Set::Binary => "binary",
            Set::Custom => "custom",
        }
    }

    /// The set's characters, each one cell wide. Empty only for a custom set
    /// with none that can be shown.
    pub fn characters(self, custom: &str) -> Vec<char> {
        let text = match self {
            Set::Film => FILM,
            Set::Numbers => NUMBERS,
            Set::Letters => LETTERS,
            Set::Binary => BINARY,
            Set::Custom => custom,
        };
        text.chars().filter(|character| *character != ' ' && character.width() == Some(1)).collect()
    }

    /// The next set that has something to show, after the last the first again.
    pub fn next(self, custom: &str) -> Set {
        let place = Set::ALL.iter().position(|set| *set == self).unwrap_or(0);
        let mut following = Set::ALL.iter().cycle().skip(place + 1);
        *following.find(|set| !set.characters(custom).is_empty()).unwrap_or(&Set::Film)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_character_of_the_built_in_sets_is_one_cell_wide() {
        for (set, text) in [(Set::Film, FILM), (Set::Letters, LETTERS)] {
            assert_eq!(set.characters("").len(), text.chars().count(), "{}", set.name());
        }
    }

    #[test]
    fn a_custom_set_leaves_out_what_would_break_a_row() {
        assert_eq!(Set::Custom.characters("R 日\t🦀é"), ['R', 'é']);
    }

    #[test]
    fn the_custom_set_is_passed_over_while_it_is_empty() {
        assert_eq!(Set::Binary.next(""), Set::Film);
        assert_eq!(Set::Binary.next("日"), Set::Film);
        assert_eq!(Set::Binary.next("ab"), Set::Custom);
        assert_eq!(Set::Custom.next("ab"), Set::Film);
    }
}
