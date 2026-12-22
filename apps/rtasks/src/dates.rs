//! Finding the date in a task being typed, so it can be highlighted and sent
//! as the date: the English phrases Todoist's help lists, with the short
//! forms people type (`tod`, `2day`, `tom`, `2moro`). Only where the phrase
//! starts and ends is worked out here; which day it means is Todoist's to say,
//! so `next week` follows the account's own settings.

use std::ops::Range;

const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
const SHORT_DAYS: [&str; 10] = ["mon", "tue", "tues", "wed", "weds", "thu", "thur", "thurs", "fri", "sat"];
const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
const NUMBERS: [&str; 12] =
    ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];

/// The last date in `text`, as the last one typed is the one meant. A phrase
/// `skipped` accepts is plain words.
pub fn find(text: &str, skipped: impl Fn(&str) -> bool) -> Option<Range<usize>> {
    let words = words(text);
    let lower: Vec<String> = words.iter().map(|word| text[word.clone()].to_lowercase()).collect();
    let lower: Vec<&str> = lower.iter().map(String::as_str).collect();
    let mut found = None;
    let mut at = 0;
    while at < lower.len() {
        let length = phrase(&lower[at..]);
        if length == 0 {
            at += 1;
            continue;
        }
        let range = words[at].start..words[at + length - 1].end;
        if !skipped(&text[range.clone()]) {
            found = Some(range);
        }
        at += length;
    }
    found
}

/// The date as Todoist's documentation spells it: its help lists `tod` and
/// `tom` but not the shorter ways to write them.
pub fn in_todoists_words(phrase: &str) -> String {
    let word = |word: &str| match word.to_lowercase().as_str() {
        "2day" | "tdy" => "today".to_owned(),
        "2moro" | "2morrow" | "2mrw" | "tmr" | "tmrw" | "tmw" => "tomorrow".to_owned(),
        _ => word.to_owned(),
    };
    phrase.split_whitespace().map(word).collect::<Vec<_>>().join(" ")
}

/// Each word's place, without the punctuation after it: `today,` is a date.
fn words(text: &str) -> Vec<Range<usize>> {
    let mut words = Vec::new();
    let mut start = None;
    for (at, character) in text.char_indices().chain([(text.len(), ' ')]) {
        match (start, character.is_whitespace()) {
            (None, false) => start = Some(at),
            (Some(from), true) => {
                let word = text[from..at].trim_end_matches([',', '.', ';', ':', '?', ')']);
                if !word.is_empty() {
                    words.push(from..from + word.len());
                }
                start = None;
            }
            _ => {}
        }
    }
    words
}

/// How many words from the first make a date, or nought.
fn phrase(words: &[&str]) -> usize {
    let repeating = repeating(words);
    if repeating > 0 {
        return repeating;
    }
    let time = time(words);
    if time > 0 {
        // `5pm tomorrow` as well as `tomorrow 5pm`.
        return time + day(&words[time..]);
    }
    let day = day(words);
    if day == 0 { 0 } else { day + when(&words[day..]) }
}

/// A time or a part of the day after a day.
fn when(words: &[&str]) -> usize {
    match words.first() {
        Some(&"morning" | &"afternoon" | &"evening" | &"night") => 1,
        Some(&"in") if part_of_day(&words[1..]) => 3,
        _ => time(words),
    }
}

fn part_of_day(words: &[&str]) -> bool {
    matches!(words, ["the", "morning" | "afternoon" | "evening", ..])
}

/// `6pm`, `6 pm`, `16:00`, `at 10`, `at noon`.
fn time(words: &[&str]) -> usize {
    let (at, words) = match words {
        ["at" | "@", rest @ ..] => (1, rest),
        _ => (0, words),
    };
    let Some(word) = words.first() else { return 0 };
    let hours = |text: &str, most: u32| digits(text).is_some_and(|hour| hour <= most);
    let half = word.strip_suffix("am").or_else(|| word.strip_suffix("pm"));
    let clock = |text: &str, most| {
        text.split_once(':').is_some_and(|(hour, minute)| hours(hour, most) && minute.len() == 2 && hours(minute, 59))
    };
    if half.is_some_and(|half| hours(half, 12) || clock(half, 12)) {
        return at + 1;
    }
    if (hours(word, 12) || clock(word, 12)) && matches!(words.get(1), Some(&"am" | &"pm")) {
        return at + 2;
    }
    if clock(word, 23) || at == 1 && (hours(word, 23) || matches!(*word, "noon" | "midnight")) {
        return at + 1;
    }
    0
}

fn digits(text: &str) -> Option<u32> {
    (!text.is_empty() && text.len() <= 4 && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

fn number(word: &str) -> bool {
    digits(word).is_some_and(|number| number > 0) || NUMBERS.contains(&word)
}

fn is_day(word: &str) -> bool {
    DAYS.contains(&word) || SHORT_DAYS.contains(&word) || word == "sun"
}

fn is_month(word: &str) -> bool {
    MONTHS.iter().any(|month| *month == word || month[..3] == *word) || word == "sept"
}

fn is_unit(word: &str) -> bool {
    let word = word.strip_suffix('s').unwrap_or(word);
    matches!(word, "minute" | "min" | "hour" | "hr" | "day" | "week" | "month" | "quarter" | "year" | "workday")
}

/// `27th`, `3rd`.
fn ordinal(word: &str) -> bool {
    ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|end| word.strip_suffix(end))
        .and_then(digits)
        .is_some_and(|day| (1..=31).contains(&day))
}

fn day_of_month(word: &str) -> bool {
    ordinal(word) || digits(word).is_some_and(|day| (1..=31).contains(&day))
}

fn year(words: &[&str]) -> usize {
    usize::from(words.first().and_then(|word| digits(word)).is_some_and(|year| (2000..2200).contains(&year)))
}

/// `27/1`, `27/01/2027`, `2027-01-27`.
fn numeric(word: &str) -> bool {
    let separator = if word.contains('/') { '/' } else { '-' };
    let parts: Option<Vec<u32>> = word.split(separator).map(digits).collect();
    let small = |part: &u32| (1..=31).contains(part);
    match parts.as_deref() {
        // `1-2` is more often a range of something than a date.
        Some([a, b]) => separator == '/' && small(a) && small(b) && (*a <= 12 || *b <= 12),
        Some([a, b, c]) => small(b) && (small(a) && *c > 31 || *a > 31 && small(c)),
        _ => false,
    }
}

/// How many words from the first name a day, or nought.
fn day(words: &[&str]) -> usize {
    match words {
        ["on", rest @ ..] => match day(rest) {
            0 => 0,
            length => length + 1,
        },
        ["today" | "tod" | "2day" | "tdy" | "tonight" | "someday", ..] => 1,
        ["tomorrow" | "tom" | "2moro" | "2morrow" | "2mrw" | "tmr" | "tmrw" | "tmw", ..] => 1,
        ["tommorning" | "tomafternoon" | "tomevening" | "tomnight", ..] => 1,
        ["next", "week" | "month" | "year" | "quarter" | "weekday" | "weekend", ..] => 2,
        ["this", "week" | "weekend" | "month" | "morning" | "afternoon" | "evening", ..] => 2,
        ["next" | "this", name, ..] if is_day(name) => 2,
        ["later", "this", "week", ..] => 3,
        ["in", rest @ ..] if part_of_day(rest) => 3,
        ["in", count, unit, ..] if (number(count) || matches!(*count, "a" | "an")) && is_unit(unit) => 3,
        [count, unit, ..] if count.strip_prefix('+').is_some_and(number) && is_unit(unit) => 2,
        ["end", "of", "month", ..] => 3,
        ["end", "of", month, ..] if is_month(month) => 3,
        ["mid", month, ..] if is_month(month) => 2,
        // `3rd friday jan`
        [which, name, month, ..] if ordinal(which) && is_day(name) && is_month(month) => 3 + year(&words[3..]),
        [date, month, rest @ ..] if day_of_month(date) && is_month(month) => 2 + year(rest),
        [month, date, rest @ ..] if is_month(month) && day_of_month(date) => 2 + year(rest),
        // `friday 27 jan`
        [name, rest @ ..] if is_day(name) => {
            let dated = matches!(rest, [a, b, ..] if day_of_month(a) && is_month(b) || is_month(a) && day_of_month(b));
            if dated { 1 + day(rest) } else { 1 }
        }
        [word, ..] if ordinal(word) || numeric(word) => 1,
        _ => 0,
    }
}

/// `every monday at 9`, `every other week`, `every 3rd tuesday starting aug
/// 29 ending in 6 months`, `daily`.
fn repeating(words: &[&str]) -> usize {
    let mut length = match words {
        ["daily" | "weekly" | "monthly" | "quarterly" | "yearly" | "annually", ..] => 1,
        ["every" | "every!" | "ev" | "ev!" | "each", rest @ ..] => match every(rest) {
            0 => return 0,
            length => 1 + length,
        },
        _ => return 0,
    };
    length += when(&words[length..]);
    while let Some(&("starting" | "from" | "until" | "ending" | "for")) = words.get(length) {
        let rest = &words[length + 1..];
        let tail = match rest {
            [count, unit, ..] if number(count) && is_unit(unit) => 2,
            _ => day(rest),
        };
        if tail == 0 {
            break;
        }
        length += 1 + tail;
    }
    length
}

/// What follows `every`.
fn every(words: &[&str]) -> usize {
    let one = |words: &[&str]| match words {
        ["other", what, ..] if is_unit(what) || is_day(what) => 2,
        [count, unit, ..] if number(count) && is_unit(unit) => 2,
        [which, name, ..] if (ordinal(which) || *which == "last") && (is_day(name) || *name == "day") => 2,
        [date, month, ..] if day_of_month(date) && is_month(month) => 2,
        [month, date, ..] if is_month(month) && day_of_month(date) => 2,
        ["weekday" | "weekend" | "morning" | "afternoon" | "evening" | "night", ..] => 1,
        [word, ..] if is_unit(word) || is_day(word) || ordinal(word) => 1,
        _ => 0,
    };
    let mut length = one(words);
    // `every monday, wednesday and friday`: the comma is already left out.
    while length > 0 {
        let joined = usize::from(matches!(words.get(length), Some(&"and" | &"&")));
        match words.get(length + joined..).map_or(0, one) {
            0 => break,
            more => length += joined + more,
        }
    }
    length
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Option<&str> {
        find(text, |_| false).map(|range| &text[range])
    }

    #[test]
    fn the_short_ways_to_write_today_and_tomorrow_are_dates() {
        for word in ["today", "tod", "2day", "Tomorrow", "tom", "2moro", "tmrw"] {
            assert_eq!(found(&format!("Pay rent {word}")), Some(word));
        }
        assert_eq!(in_todoists_words("2day 5pm"), "today 5pm");
        assert_eq!(in_todoists_words("2moro"), "tomorrow");
        assert_eq!(in_todoists_words("every Monday"), "every Monday");
    }

    #[test]
    fn the_phrases_todoists_help_lists_are_found_whole() {
        for phrase in [
            "next week",
            "next friday",
            "this weekend",
            "later this week",
            "jan 27",
            "27 jan",
            "27 January 2027",
            "27/1",
            "27/01/2027",
            "2027-01-27",
            "27th",
            "mid january",
            "end of month",
            "3rd friday jan",
            "today at 10",
            "tomorrow at 16:00",
            "fri 7pm",
            "Fri at 7 pm",
            "6pm",
            "6:30pm",
            "5pm tomorrow",
            "in 5 days",
            "+5 days",
            "in 2 hours",
            "in a week",
            "in the morning",
            "tom morning",
            "on friday 27 jan at noon",
            "daily",
            "every day",
            "every other tuesday",
            "every 3 months",
            "every monday, wednesday and friday at 9am",
            "every 3rd tuesday starting aug 29 ending in 6 months",
            "every! 2 weeks",
            "every last day",
            "every 27th",
        ] {
            assert_eq!(found(&format!("Call Ann {phrase} please")), Some(phrase));
            assert_eq!(found(phrase), Some(phrase));
        }
    }

    #[test]
    fn everyday_words_and_numbers_are_not_dates() {
        for text in [
            "Buy 2 apples",
            "May call back",
            "Read pages 10-12",
            "Every student passes",
            "Meet at the cafe",
            "Fix version 1.2",
            "Room 27",
            "In the kitchen",
            "Next step",
            "March on",
            "",
        ] {
            assert_eq!(found(text), None, "{text}");
        }
    }

    #[test]
    fn the_last_date_is_meant_unless_it_was_made_plain_words() {
        let text = "Finish the monday report friday.";
        assert_eq!(found(text), Some("friday"));
        let range = find(text, |phrase| phrase == "friday").unwrap();
        assert_eq!(&text[range], "monday");
        assert_eq!(find("Write the monthly report", |phrase| phrase == "monthly"), None);
    }
}
