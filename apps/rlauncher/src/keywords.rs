//! Keywords: a short word and a space that make the launcher search one place
//! only, such as `gg rust` for Google. Raycast's way rather than a leading
//! `/`, since a slash already starts a path search and every Linux path.

use serde::{Deserialize, Deserializer};

use crate::item::Item;
use crate::web::SearchUrl;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keyword {
    /// What is typed before the space; never empty and without spaces.
    pub key: String,
    /// What the search bar shows once the keyword is in use.
    pub title: String,
    pub action: Action,
}

/// What a keyword searches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// A site, through the browser.
    Web(SearchUrl),
    /// One part of what the launcher knows.
    Scope(Scope),
}

/// The parts of the catalog a keyword can search on their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Apps,
    Files,
    /// rLauncher's own commands and those other programs list.
    Commands,
}

/// The keyword as written in the config, checked into a `Keyword` so that a
/// mistake is reported with its line like any other.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    key: String,
    title: String,
    url: Option<SearchUrl>,
    scope: Option<Scope>,
}

impl<'de> Deserialize<'de> for Keyword {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let written = Written::deserialize(deserializer)?;
        Self::try_from(written).map_err(serde::de::Error::custom)
    }
}

impl TryFrom<Written> for Keyword {
    type Error = String;

    fn try_from(written: Written) -> Result<Self, String> {
        let key = written.key.trim().to_owned();
        if key.is_empty() || key.contains(char::is_whitespace) {
            return Err(format!("the keyword \"{}\" must be one word", written.key));
        }
        let action = match (written.url, written.scope) {
            (Some(url), None) => Action::Web(url),
            (None, Some(scope)) => Action::Scope(scope),
            (None, None) => return Err(format!("the keyword {key} needs a url or a scope")),
            _ => return Err(format!("the keyword {key} takes only one of url and scope")),
        };
        Ok(Self { key, title: written.title.trim().to_owned(), action })
    }
}

impl Keyword {
    pub fn web(key: &str, title: &str, url: &str) -> Self {
        let url = SearchUrl::parse(url).expect("a built-in search address is valid");
        Self { key: key.to_owned(), title: title.to_owned(), action: Action::Web(url) }
    }

    pub fn scope(key: &str, title: &str, scope: Scope) -> Self {
        Self { key: key.to_owned(), title: title.to_owned(), action: Action::Scope(scope) }
    }

    /// Words for the empty search bar while the keyword is in use.
    pub fn placeholder(&self) -> String {
        format!("Search {}", self.title)
    }
}

/// The keywords a new config starts with.
pub fn defaults() -> Vec<Keyword> {
    vec![
        Keyword::web("gg", "Google", "https://www.google.com/search?q={query}"),
        Keyword::web("yt", "YouTube", "https://www.youtube.com/results?search_query={query}"),
        Keyword::scope("file", "Files", Scope::Files),
    ]
}

/// A key used twice would make one of the two unreachable.
pub fn check(keywords: &[Keyword]) -> Result<(), String> {
    for (index, keyword) in keywords.iter().enumerate() {
        if keywords[..index].iter().any(|earlier| earlier.key.eq_ignore_ascii_case(&keyword.key)) {
            return Err(format!("the keyword {} is listed twice", keyword.key));
        }
    }
    Ok(())
}

/// The keyword `query` starts with, followed by a space, and what comes after
/// it. Case does not matter, as nowhere else in a search.
pub fn typed<'a, 'q>(query: &'q str, keywords: &'a [Keyword]) -> Option<(&'a Keyword, &'q str)> {
    let (word, rest) = query.split_once(' ')?;
    let keyword = keywords.iter().find(|keyword| keyword.key.eq_ignore_ascii_case(word))?;
    Some((keyword, rest.trim_start()))
}

/// Each keyword as a row of its own, so searching for its key or title finds
/// it, and shows the key to type next time.
pub fn items(keywords: &[Keyword]) -> Vec<Item> {
    keywords.iter().map(|keyword| Item::keyword(&keyword.key, &keyword.title)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::ItemKind;

    fn parse(text: &str) -> Result<Vec<Keyword>, String> {
        #[derive(Deserialize)]
        struct File {
            keywords: Vec<Keyword>,
        }
        toml::from_str::<File>(text).map(|file| file.keywords).map_err(|error| error.to_string())
    }

    #[test]
    fn a_web_keyword_is_read_from_the_config() {
        let keywords =
            parse("[[keywords]]\nkey = ' gh '\ntitle = 'GitHub'\nurl = 'https://github.com/search?q={query}'").unwrap();
        assert_eq!(keywords, [Keyword::web("gh", "GitHub", "https://github.com/search?q={query}")]);
    }

    #[test]
    fn a_keyword_needs_one_word_and_something_to_do() {
        let url = "url = 'https://a.com/?q={query}'";
        assert!(parse(&format!("[[keywords]]\nkey = 'g g'\ntitle = 'G'\n{url}")).unwrap_err().contains("one word"));
        assert!(parse(&format!("[[keywords]]\nkey = ''\ntitle = 'G'\n{url}")).is_err());
        assert!(parse("[[keywords]]\nkey = 'g'\ntitle = 'G'").unwrap_err().contains("needs a url or a scope"));
        let both = format!("[[keywords]]\nkey = 'g'\ntitle = 'G'\nscope = 'files'\n{url}");
        assert!(parse(&both).unwrap_err().contains("only one"));
        assert!(parse("[[keywords]]\nkey = 'g'\ntitle = 'G'\nscope = 'music'").is_err());
        assert!(parse("[[keywords]]\nkey = 'g'\ntitle = 'G'\nurl = 'calc.exe'").is_err());
        assert!(parse(&format!("[[keywords]]\nkey = 'g'\ntitle = 'G'\nlink = 'x'\n{url}")).is_err());
    }

    #[test]
    fn a_key_may_be_used_once() {
        assert_eq!(check(&defaults()), Ok(()));
        let twice =
            [Keyword::web("gg", "A", "https://a.com/?q={query}"), Keyword::web("GG", "B", "https://b.com/?q={query}")];
        assert!(check(&twice).unwrap_err().contains("twice"));
    }

    #[test]
    fn a_keyword_is_typed_as_its_key_and_a_space() {
        let keywords = defaults();
        let (keyword, rest) = typed("gg rust egui", &keywords).unwrap();
        assert_eq!((keyword.key.as_str(), rest), ("gg", "rust egui"));
        assert_eq!(typed("YT ", &keywords).map(|(keyword, rest)| (keyword.key.as_str(), rest)), Some(("yt", "")));
        for not_yet in ["gg", "ggg rust", " gg rust", "g g", "zz rust"] {
            assert!(typed(not_yet, &keywords).is_none(), "{not_yet}");
        }
    }

    #[test]
    fn a_scope_keyword_is_read_from_the_config() {
        let keywords = parse("[[keywords]]\nkey = 'app'\ntitle = 'Apps'\nscope = 'apps'").unwrap();
        assert_eq!(keywords, [Keyword::scope("app", "Apps", Scope::Apps)]);
        assert_eq!(keywords[0].placeholder(), "Search Apps");
    }

    #[test]
    fn each_keyword_is_a_row_that_shows_its_key() {
        let rows = items(&defaults());
        assert_eq!(rows[1].kind, ItemKind::Keyword);
        assert_eq!(rows[1].title, "YouTube");
        assert_eq!(rows[1].target, "yt");
        assert_eq!(rows[1].keys, ["yt", "Space"]);
    }
}
