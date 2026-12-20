//! The row that hands what was typed to the default browser: a web search,
//! or the address itself when an address was typed.

use serde::{Deserialize, Deserializer};

use crate::item::Item;

const DEFAULT_SEARCH_URL: &str = "https://www.google.com/search?q={query}";
/// Where the search words go in a search address.
const QUERY_PLACEHOLDER: &str = "{query}";
const WEB_SCHEMES: [&str; 2] = ["https://", "http://"];

/// A search engine's address with `{query}` where the words go. Only web
/// addresses are accepted, because the result is handed to Windows to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchUrl(String);

impl Default for SearchUrl {
    fn default() -> Self {
        Self(DEFAULT_SEARCH_URL.to_owned())
    }
}

impl SearchUrl {
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if has_web_scheme(text) && text.contains(QUERY_PLACEHOLDER) && !text.contains(char::is_whitespace) {
            Ok(Self(text.to_owned()))
        } else {
            Err(format!("\"{text}\" is not a search address like {DEFAULT_SEARCH_URL}"))
        }
    }

    fn address_for(&self, query: &str) -> String {
        self.0.replace(QUERY_PLACEHOLDER, &percent_encoded(query))
    }

    /// The site searched, such as `google.com`, to show in the row.
    fn site(&self) -> &str {
        let after_scheme = WEB_SCHEMES.iter().find_map(|scheme| self.0.strip_prefix(scheme)).unwrap_or(&self.0);
        let host = after_scheme.split(['/', '?']).next().unwrap_or(after_scheme);
        host.strip_prefix("www.").unwrap_or(host)
    }
}

impl<'de> Deserialize<'de> for SearchUrl {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// The browser row for `query`; none while nothing is typed.
pub fn item_for(query: &str, search: &SearchUrl) -> Option<Item> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    Some(match typed_address(query) {
        Some(address) => Item::web(&format!("Open {query}"), "In your browser", &address),
        None => Item::web(&format!("Search the web for \"{query}\""), search.site(), &search.address_for(query)),
    })
}

/// The row that searches one site, named `title`, for `query`, as a web
/// keyword lists it; none while nothing is typed.
pub fn site_search(query: &str, title: &str, search: &SearchUrl) -> Option<Item> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    Some(Item::web(&format!("Search {title} for \"{query}\""), search.site(), &search.address_for(query)))
}

/// The address to open when `query` is one: it names its scheme, or starts
/// with `www.`. Anything else, `report.pdf` included, is searched for.
fn typed_address(query: &str) -> Option<String> {
    if query.contains(char::is_whitespace) {
        return None;
    }
    let lower = query.to_lowercase();
    if has_web_scheme(&lower) {
        return Some(query.to_owned());
    }
    let names_a_site = lower.strip_prefix("www.").is_some_and(|rest| rest.contains('.') && !rest.starts_with('.'));
    names_a_site.then(|| format!("https://{query}"))
}

fn has_web_scheme(text: &str) -> bool {
    WEB_SCHEMES.iter().any(|scheme| text.len() > scheme.len() && text.to_lowercase().starts_with(scheme))
}

/// Every byte outside letters, digits and `-._~` as `%XX`, which is safe in
/// any part of an address.
fn percent_encoded(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::ItemKind;

    fn row(query: &str) -> Item {
        item_for(query, &SearchUrl::default()).unwrap()
    }

    #[test]
    fn words_become_a_web_search() {
        let item = row("  rust egui  ");
        assert_eq!(item.kind, ItemKind::Web);
        assert_eq!(item.title, "Search the web for \"rust egui\"");
        assert_eq!(item.subtitle, "google.com");
        assert_eq!(item.target, "https://www.google.com/search?q=rust%20egui");
    }

    #[test]
    fn nothing_typed_means_no_row() {
        assert_eq!(item_for("   ", &SearchUrl::default()), None);
    }

    #[test]
    fn search_words_cannot_break_out_of_the_address() {
        let item = row("a&b=c #1 50% \"é\" 日本");
        assert_eq!(
            item.target,
            "https://www.google.com/search?q=a%26b%3Dc%20%231%2050%25%20%22%C3%A9%22%20%E6%97%A5%E6%9C%AC"
        );
    }

    #[test]
    fn a_typed_address_is_opened_as_it_is() {
        assert_eq!(row("https://github.com/rust-lang?tab=repos").target, "https://github.com/rust-lang?tab=repos");
        assert_eq!(row("HTTP://Example.com").target, "HTTP://Example.com");
        assert_eq!(row("www.example.com/a").target, "https://www.example.com/a");
        assert_eq!(row("www.example.com").title, "Open www.example.com");
    }

    #[test]
    fn file_names_and_other_schemes_are_searched_not_opened() {
        for query in ["report.pdf", "main.rs", "www.", "www..com", "https://", "file:///C:/x", "calc.exe", "a b.com"] {
            assert!(row(query).target.starts_with("https://www.google.com/search?q="), "{query}");
        }
    }

    #[test]
    fn search_address_must_be_a_web_address_with_a_place_for_the_words() {
        let duck = SearchUrl::parse(" https://duckduckgo.com/?q={query} ").unwrap();
        assert_eq!(duck.site(), "duckduckgo.com");
        assert_eq!(duck.address_for("a b"), "https://duckduckgo.com/?q=a%20b");
        for bad in ["", "https://example.com/search", "calc.exe {query}", "file:///c:/x?{query}", "https://a b/{query}"]
        {
            assert!(SearchUrl::parse(bad).is_err(), "{bad}");
        }
    }
}
