//! A record's frontmatter, read and written exactly as the vault's own
//! `.claude/scripts/records.py` does, so a note rLibrary changes and one the
//! AniList or Steam sync writes come out byte for byte the same. Only what
//! records use is understood: scalars, dates, and block or flow lists. A key
//! that is not changed keeps its bytes, and the body after the frontmatter is
//! never looked at.

/// A value to write: `Raw` goes in as it is (numbers and dates), `Text` is
/// quoted when YAML could read it as something else, and a list's items each
/// follow the same rule.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Raw(String),
    Text(String),
    List(Vec<Value>),
}

impl Value {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    pub fn raw(raw: impl ToString) -> Self {
        Self::Raw(raw.to_string())
    }

    pub fn texts<S: AsRef<str>>(items: &[S]) -> Self {
        Self::List(items.iter().map(|item| Self::text(item.as_ref())).collect())
    }

    /// Left out when written: nothing, an empty list or an empty string.
    fn is_empty(&self) -> bool {
        match self {
            Value::Raw(text) | Value::Text(text) => text.is_empty(),
            Value::List(items) => items.is_empty(),
        }
    }
}

/// A key and its value; `None` takes the key out.
pub type Field = (String, Option<Value>);

/// A value as read: one scalar, unquoted, or a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    One(String),
    Many(Vec<String>),
}

impl Read {
    pub fn one(&self) -> Option<&str> {
        match self {
            Read::One(text) => Some(text),
            Read::Many(_) => None,
        }
    }

    /// A list as a list, and a single value as a list of one.
    pub fn many(&self) -> Vec<String> {
        match self {
            Read::One(text) => vec![text.clone()],
            Read::Many(items) => items.clone(),
        }
    }
}

/// The frontmatter's text (between the `---` lines) and the body after it;
/// no frontmatter at all is `None`, and the whole text is the body.
pub fn split(text: &str) -> (Option<&str>, &str) {
    let Some(rest) = text.strip_prefix("---\n") else { return (None, text) };
    // The first line that starts with `---` ends it, as records.py's pattern does.
    let mut start = 0;
    loop {
        if rest[start..].starts_with("---") {
            let mut end = start + 3;
            end += rest[end..].len() - rest[end..].trim_start_matches([' ', '\t']).len();
            if rest[end..].starts_with('\n') {
                end += 1;
            }
            return (Some(&rest[..start]), &rest[end..]);
        }
        match rest[start..].find('\n') {
            Some(at) => start += at + 1,
            None => return (None, text),
        }
    }
}

/// Each top-level key with its raw lines, continuation lines included, in
/// the order they come. A key given twice keeps its first place and its last
/// value, as a Python dict does; lines before the first key are dropped.
pub fn blocks(frontmatter: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut current: Option<usize> = None;
    for line in frontmatter.split_inclusive('\n') {
        if let Some(key) = key_of(line) {
            match out.iter().position(|(seen, _)| *seen == key) {
                Some(at) => {
                    out[at].1 = line.to_owned();
                    current = Some(at);
                }
                None => {
                    out.push((key, line.to_owned()));
                    current = Some(out.len() - 1);
                }
            }
        } else if let Some(at) = current {
            out[at].1.push_str(line);
        }
    }
    out
}

/// The key a line starts, as records.py's `^([^\s#:][^:]*):(?:\s|$)` finds it.
fn key_of(line: &str) -> Option<String> {
    let first = line.chars().next()?;
    if first.is_whitespace() || first == '#' || first == ':' {
        return None;
    }
    let colon = line.find(':')?;
    let after = line[colon + 1..].chars().next();
    if after.is_some_and(|character| !character.is_whitespace()) {
        return None;
    }
    Some(line[..colon].trim().to_owned())
}

/// The value on a block's key line, unquoted; `None` when empty.
pub fn scalar(block: &str) -> Option<String> {
    let first = block.split('\n').next().unwrap_or_default();
    let raw = first.split_once(':').map_or("", |(_, value)| value).trim();
    if raw.is_empty() {
        return None;
    }
    Some(unquote(raw))
}

fn unquote(raw: &str) -> String {
    if raw.starts_with('"') {
        return serde_json::from_str(raw).unwrap_or_else(|_| raw.to_owned());
    }
    // records.py's `raw[1:-1]`, by characters: a closing quote left off
    // costs the last character, as there, and never splits one in two.
    if let Some(inner) = raw.strip_prefix('\'') {
        let mut characters = inner.chars();
        characters.next_back();
        return characters.as_str().replace("''", "'");
    }
    raw.to_owned()
}

/// A block's value: a list for block or flow lists, else the scalar.
pub fn value(block: &str) -> Option<Read> {
    let items: Vec<&str> = block
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|line| line.starts_with("- "))
        .map(|line| line[2..].trim())
        .collect();
    let one = scalar(block);
    let raw: Vec<&str> = if !items.is_empty() {
        items
    } else if let Some(flow) = one.as_deref().filter(|_| after_colon(block).starts_with('[')) {
        flow.trim_matches(['[', ']']).split(',').map(str::trim).filter(|item| !item.is_empty()).collect()
    } else {
        return one.map(Read::One);
    };
    let list = raw
        .into_iter()
        .map(|item| match item.starts_with('"') {
            true => serde_json::from_str(item).unwrap_or_else(|_| item.to_owned()),
            false => item.trim_matches('\'').to_owned(),
        })
        .collect();
    Some(Read::Many(list))
}

fn after_colon(block: &str) -> &str {
    block.split_once(':').map_or("", |(_, value)| value).trim_start()
}

/// Every key's value.
pub fn read(frontmatter: &str) -> Vec<(String, Read)> {
    blocks(frontmatter).into_iter().filter_map(|(key, block)| Some((key, value(&block)?))).collect()
}

/// How records.py's `_str` writes a value.
fn written(value: &Value) -> String {
    match value {
        Value::Raw(raw) => raw.clone(),
        Value::Text(text) if is_plain(text) => text.clone(),
        Value::Text(text) => serde_json::to_string(text).unwrap_or_default(),
        Value::List(_) => String::new(),
    }
}

/// Text YAML reads back as the same text without quotes: `^[A-Za-z][\w .'()&+/!-]*$`,
/// not a word YAML reads as true, false or null, and no space at either end.
fn is_plain(text: &str) -> bool {
    const RESERVED: [&str; 9] = ["yes", "no", "true", "false", "null", "on", "off", "y", "n"];
    let mut characters = text.chars();
    let starts_well = characters.next().is_some_and(|first| first.is_ascii_alphabetic());
    let rest_plain = characters.all(|character| character.is_alphanumeric() || " _.'()&+/!-".contains(character));
    starts_well && rest_plain && !RESERVED.contains(&text.to_lowercase().as_str()) && text == text.trim()
}

/// The lines for `fields`, in order, with empty values left out.
pub fn render(fields: &[Field]) -> String {
    let mut out = String::new();
    for (key, value) in fields {
        let Some(value) = value.as_ref().filter(|value| !value.is_empty()) else { continue };
        match value {
            Value::List(items) => {
                out.push_str(&format!("{key}:\n"));
                for item in items {
                    out.push_str(&format!("  - {}\n", written(item)));
                }
            }
            one => out.push_str(&format!("{key}: {}\n", written(one))),
        }
    }
    out
}

fn ended(raw: &str) -> String {
    if raw.ends_with('\n') { raw.to_owned() } else { format!("{raw}\n") }
}

/// The old frontmatter with `fields`' keys replaced where they stand and new
/// keys added at the end, every other key kept byte for byte: what rLibrary
/// writes into a note whose fields are hhk's.
pub fn merge(old: &str, fields: &[Field]) -> String {
    let mut out = String::new();
    let mut done = Vec::new();
    for (key, raw) in blocks(old) {
        match fields.iter().find(|(name, _)| *name == key) {
            Some(field) => {
                out.push_str(&render(std::slice::from_ref(field)));
                done.push(key);
            }
            None => out.push_str(&ended(&raw)),
        }
    }
    let new: Vec<Field> = fields.iter().filter(|(key, _)| !done.contains(key)).cloned().collect();
    out.push_str(&render(&new));
    out
}

/// `fields` first, then the old keys a sync does not own, as the AniList
/// sync writes a note.
pub fn compose(fields: &[Field], old: &str, owned: impl Fn(&str) -> bool) -> String {
    let mut out = render(fields);
    for (key, raw) in blocks(old) {
        if !owned(&key) {
            out.push_str(&ended(&raw));
        }
    }
    out
}

/// The whole note: the frontmatter between its lines, and the body as it was.
pub fn note(frontmatter: &str, body: &str) -> String {
    format!("---\n{frontmatter}---\n{body}")
}

/// A filename for `title` as the schema has it: apostrophes dropped, every
/// other mark or symbol made a space, and the spaces collapsed.
pub fn safe_name(title: &str) -> String {
    let kept: String = title
        .chars()
        .filter(|character| !"'’‘`".contains(*character))
        .map(|character| if character.is_alphanumeric() || character == ' ' { character } else { ' ' })
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "---\ntype: anime\ntitle: \"3-gatsu no Lion\"\naliases:\n  - March comes in like a lion\n  - \"３月のライオン\"\nstatus: completed\nscore: 10\nmine: kept\nstarted: 2016-10-11\n---\nMy own words.\n---\nStill mine.\n";

    fn field(key: &str, value: Option<Value>) -> Field {
        (key.to_owned(), value)
    }

    #[test]
    fn the_frontmatter_ends_at_the_first_line_of_dashes_and_the_body_is_the_rest() {
        let (frontmatter, body) = split(NOTE);
        assert!(frontmatter.unwrap().ends_with("started: 2016-10-11\n"));
        assert_eq!(body, "My own words.\n---\nStill mine.\n");
        assert_eq!(split("No frontmatter\n"), (None, "No frontmatter\n"));
        assert_eq!(split("---\nnever closed\n"), (None, "---\nnever closed\n"));
        assert_eq!(split("---\n---   \nbody"), (Some(""), "body"));
    }

    #[test]
    fn values_are_read_unquoted_and_lists_as_lists() {
        let (frontmatter, _) = split(NOTE);
        let read = read(frontmatter.unwrap());
        let get = |key: &str| read.iter().find(|(name, _)| name == key).map(|(_, value)| value.clone());
        assert_eq!(get("title"), Some(Read::One("3-gatsu no Lion".into())));
        assert_eq!(
            get("aliases"),
            Some(Read::Many(vec!["March comes in like a lion".into(), "３月のライオン".into()]))
        );
        assert_eq!(get("score"), Some(Read::One("10".into())));
    }

    #[test]
    fn flow_lists_single_quotes_and_empty_values_are_understood() {
        assert_eq!(
            value("genres: [Drama, 'Slice of Life']\n"),
            Some(Read::Many(vec!["Drama".into(), "Slice of Life".into()]))
        );
        assert_eq!(value("title: 'It''s'\n"), Some(Read::One("It's".into())));
        assert_eq!(value("empty:\n"), None);
        assert_eq!(value("link: \"[[Ship a Game]]\"\n"), Some(Read::One("[[Ship a Game]]".into())));
    }

    #[test]
    fn a_key_needs_a_space_after_its_colon_and_comments_are_not_keys() {
        let blocks = blocks("# a comment\nurl:https://x\ncover: \"https://y\"\n  continued\n");
        assert_eq!(blocks, [("cover".to_owned(), "cover: \"https://y\"\n  continued\n".to_owned())]);
    }

    #[test]
    fn text_is_quoted_only_when_yaml_would_misread_it() {
        let lines = render(&[
            field("a", Some(Value::text("Fullmetal Alchemist"))),
            field("b", Some(Value::text("3-gatsu no Lion"))),
            field("c", Some(Value::text("yes"))),
            field("d", Some(Value::text("Re:Zero"))),
            field("e", Some(Value::text("Pokémon"))),
            field("f", Some(Value::text("Say \"hi\""))),
            field("g", Some(Value::raw(8.5))),
            field("h", Some(Value::raw("2016-10-11"))),
        ]);
        assert_eq!(
            lines,
            "a: Fullmetal Alchemist\nb: \"3-gatsu no Lion\"\nc: \"yes\"\nd: \"Re:Zero\"\ne: Pokémon\nf: \"Say \\\"hi\\\"\"\ng: 8.5\nh: 2016-10-11\n"
        );
    }

    #[test]
    fn empty_values_are_left_out_and_lists_are_block_lists() {
        let lines = render(&[
            field("none", None),
            field("empty", Some(Value::text(""))),
            field("nothing", Some(Value::List(vec![]))),
            field("genres", Some(Value::texts(&["Drama", "Slice of Life"]))),
        ]);
        assert_eq!(lines, "genres:\n  - Drama\n  - Slice of Life\n");
    }

    #[test]
    fn a_merge_changes_only_the_keys_given_and_keeps_every_other_byte() {
        let (frontmatter, body) = split(NOTE);
        let merged = merge(
            frontmatter.unwrap(),
            &[
                field("status", Some(Value::text("current"))),
                field("score", None),
                field("finished", Some(Value::raw("2026-12-21"))),
            ],
        );
        let changed = note(&merged, body);
        let expected = NOTE
            .replace("status: completed\n", "status: current\n")
            .replace("score: 10\n", "")
            .replace("started: 2016-10-11\n", "started: 2016-10-11\nfinished: 2026-12-21\n");
        assert_eq!(changed, expected);
    }

    #[test]
    fn compose_puts_the_owned_fields_first_and_keeps_the_rest_after() {
        let (frontmatter, _) = split(NOTE);
        let composed = compose(&[field("type", Some(Value::text("anime")))], frontmatter.unwrap(), |key| key != "mine");
        assert_eq!(composed, "type: anime\nmine: kept\n");
    }

    #[test]
    fn filenames_drop_apostrophes_and_turn_other_marks_into_spaces() {
        assert_eq!(safe_name("JoJo's Bizarre Adventure: Stone Ocean"), "JoJos Bizarre Adventure Stone Ocean");
        assert_eq!(safe_name("3-gatsu no Lion"), "3 gatsu no Lion");
        assert_eq!(safe_name("Re:Zero  −  Starting Life"), "Re Zero Starting Life");
    }

    #[test]
    fn a_single_quote_left_open_before_an_accent_is_read_as_records_py_reads_it() {
        assert_eq!(scalar("title: 'Pokémon Café"), Some("Pokémon Caf".to_owned()));
        assert_eq!(scalar("title: 'It''s'"), Some("It's".to_owned()));
        assert_eq!(scalar("title: '"), Some(String::new()));
    }
}
