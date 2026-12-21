//! What Whisper heard, made fit to type: its notes about the sound
//! (`[BLANK_AUDIO]`, `(music)`, `*coughs*`) go, and the segments become one
//! line with single spaces.

pub fn clean(heard: &str) -> String {
    let mut kept = String::with_capacity(heard.len());
    let mut closing = None;
    for character in heard.chars() {
        match (closing, character) {
            (Some(close), _) if character == close => closing = None,
            (Some(_), _) => {}
            (None, '[') => closing = Some(']'),
            (None, '(') => closing = Some(')'),
            (None, '*') => closing = Some('*'),
            (None, _) => kept.push(character),
        }
    }
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_about_the_sound_are_dropped() {
        assert_eq!(clean(" [BLANK_AUDIO]"), "");
        assert_eq!(clean(" (music) Hello there. *coughs* "), "Hello there.");
        assert_eq!(clean("[Music]\n (upbeat music)"), "");
    }

    #[test]
    fn segments_become_one_line() {
        assert_eq!(
            clean(" The patient was seen.\n And discharged\t home. "),
            "The patient was seen. And discharged home."
        );
    }

    #[test]
    fn an_unclosed_bracket_drops_the_rest() {
        assert_eq!(clean("Fine [inaudible"), "Fine");
    }
}
