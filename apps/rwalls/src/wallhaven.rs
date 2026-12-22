//! Wallhaven's search API, as the Noctalia plugin asked it: the same query
//! options, the same API key header, and the same corrections for what the
//! API gets wrong (an empty first page when sorting by relevance with no
//! words, a ratio filter that lets others through).
//!
//! Building the address and reading the answer are pure; `fetch` is the one
//! call, made on the worker thread.

use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::monitor::Monitor;

/// The ratios Wallhaven's `ratios` parameter knows.
pub const RATIOS: [&str; 12] =
    ["16x9", "16x10", "21x9", "32x9", "48x9", "9x16", "10x16", "9x18", "1x1", "3x2", "4x3", "5x4"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    General,
    Anime,
    People,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purity {
    Sfw,
    Sketchy,
    Nsfw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sorting {
    Relevance,
    Random,
    DateAdded,
    Views,
    Favorites,
    Toplist,
    Hot,
}

/// `s` and `S` go through the sortings in the plugin's order.
const SORTINGS: [Sorting; 7] = [
    Sorting::Relevance,
    Sorting::Random,
    Sorting::DateAdded,
    Sorting::Views,
    Sorting::Favorites,
    Sorting::Toplist,
    Sorting::Hot,
];

impl Sorting {
    pub fn word(self) -> &'static str {
        match self {
            Sorting::Relevance => "relevance",
            Sorting::Random => "random",
            Sorting::DateAdded => "date_added",
            Sorting::Views => "views",
            Sorting::Favorites => "favorites",
            Sorting::Toplist => "toplist",
            Sorting::Hot => "hot",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Sorting::Relevance => "Relevance",
            Sorting::Random => "Random",
            Sorting::DateAdded => "Date added",
            Sorting::Views => "Views",
            Sorting::Favorites => "Favorites",
            Sorting::Toplist => "Toplist",
            Sorting::Hot => "Hot",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    Desc,
    Asc,
}

/// `c` and `C` go through these: anime, general, people, then all three.
const CATEGORY_SETS: [[bool; 3]; 4] =
    [[false, true, false], [true, false, false], [false, false, true], [true, true, true]];

/// What the Wallhaven tab asks for. Categories and purity are in Wallhaven's
/// order: general, anime, people; sfw, sketchy, nsfw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    pub words: String,
    pub categories: [bool; 3],
    pub purity: [bool; 3],
    pub sorting: Sorting,
    pub order: Order,
    pub ratio: String,
    pub at_least: String,
    /// The page shown, from one.
    pub page: u32,
    /// Wallhaven's shuffle for Random, from its first page, so the pages after
    /// it continue the same shuffle rather than drawing a new one each time.
    pub seed: Option<String>,
}

impl Search {
    pub fn new(config: &crate::config::Wallhaven) -> Self {
        let has = |categories: &[Category], category| categories.contains(&category);
        let pure = |purity: &[Purity], purity_wanted| purity.contains(&purity_wanted);
        Self {
            words: String::new(),
            categories: [
                has(&config.categories, Category::General),
                has(&config.categories, Category::Anime),
                has(&config.categories, Category::People),
            ],
            purity: [
                pure(&config.purity, Purity::Sfw),
                pure(&config.purity, Purity::Sketchy),
                pure(&config.purity, Purity::Nsfw),
            ],
            sorting: config.sorting,
            order: config.order,
            ratio: config.ratio.clone(),
            at_least: config.at_least.clone(),
            page: 1,
            seed: None,
        }
    }

    pub fn cycle_categories(&mut self, step: i32) {
        let count = CATEGORY_SETS.len() as i32;
        let next = match CATEGORY_SETS.iter().position(|set| *set == self.categories) {
            Some(at) => (at as i32 + step).rem_euclid(count),
            None if step > 0 => 0,
            None => count - 1,
        };
        self.categories = CATEGORY_SETS[next as usize];
        self.restart();
    }

    pub fn cycle_sorting(&mut self, step: i32) {
        let at = SORTINGS.iter().position(|sorting| *sorting == self.sorting).unwrap_or(0) as i32;
        self.sorting = SORTINGS[(at + step).rem_euclid(SORTINGS.len() as i32) as usize];
        self.restart();
    }

    /// `o`: random has no order, so it only shuffles again.
    pub fn flip_order(&mut self) {
        if self.sorting != Sorting::Random {
            self.order = if self.order == Order::Desc { Order::Asc } else { Order::Desc };
        }
        self.restart();
    }

    /// Back to the first page of a new search, shuffled afresh for Random.
    pub fn restart(&mut self) {
        self.page = 1;
        self.seed = None;
    }

    pub fn category_names(&self) -> String {
        match self.categories {
            [true, true, true] => "All".to_owned(),
            categories => ["General", "Anime", "People"]
                .iter()
                .zip(categories)
                .filter(|(_, on)| *on)
                .map(|(name, _)| *name)
                .collect::<Vec<_>>()
                .join(" + "),
        }
    }

    /// Wallhaven answers an empty first page for relevance with no words.
    fn relevance_without_words(&self) -> bool {
        self.sorting == Sorting::Relevance && self.words.trim().is_empty()
    }

    /// The search's address under `base` (`https://wallhaven.cc/api/v1`).
    pub fn address(&self, base: &str, monitor: Option<&Monitor>, has_key: bool) -> String {
        let page = if self.relevance_without_words() { self.page + 1 } else { self.page };
        let mut parameters = vec![
            format!("categories={}", bits(self.categories)),
            format!("purity={}", bits([self.purity[0], self.purity[1], self.purity[2] && has_key])),
            format!("page={page}"),
            format!("sorting={}", self.sorting.word()),
            format!("order={}", if self.order == Order::Desc { "desc" } else { "asc" }),
        ];
        let words = self.words.trim();
        if !words.is_empty() {
            parameters.push(format!("q={}", url_encode(words)));
        }
        if let Some(size) = self.at_least_size(monitor) {
            parameters.push(format!("atleast={size}"));
        }
        if let Some(ratio) = self.ratio_parameter(monitor) {
            parameters.push(format!("ratios={ratio}"));
        }
        if let Some(seed) = self.seed.as_deref().filter(|_| self.sorting == Sorting::Random && self.page > 1) {
            parameters.push(format!("seed={}", url_encode(seed)));
        }
        format!("{}/search?{}", base.trim_end_matches('/'), parameters.join("&"))
    }

    fn at_least_size(&self, monitor: Option<&Monitor>) -> Option<String> {
        match self.at_least.trim() {
            "" => None,
            "monitor" => monitor.map(|monitor| format!("{}x{}", monitor.width, monitor.height)),
            size => parse_size(size).map(|(width, height)| format!("{width}x{height}")),
        }
    }

    fn ratio_parameter(&self, monitor: Option<&Monitor>) -> Option<String> {
        match self.ratio.trim() {
            "" => None,
            "monitor" => {
                let monitor = monitor?;
                let standard = standard_ratio(monitor.width, monitor.height);
                if RATIOS.contains(&standard.as_str()) {
                    return Some(standard);
                }
                // Wallhaven only knows its own ratios; for an unusual monitor,
                // the side it is long on, and the exact check is rWalls' own.
                Some(
                    match monitor.width.cmp(&monitor.height) {
                        std::cmp::Ordering::Greater => "landscape",
                        std::cmp::Ordering::Less => "portrait",
                        std::cmp::Ordering::Equal => "1x1",
                    }
                    .to_owned(),
                )
            }
            ratio => Some(ratio.to_owned()),
        }
    }

    /// Whether a wallpaper of `size` is the ratio asked for: Wallhaven's
    /// filter is often loose, so the plugin checked each one again.
    pub fn ratio_fits(&self, (width, height): (u32, u32), monitor: Option<&Monitor>) -> bool {
        if width == 0 || height == 0 {
            return true;
        }
        let ratio = f64::from(width) / f64::from(height);
        let (wanted, tolerance) = match self.ratio.trim() {
            "" => return true,
            "landscape" => return ratio > 1.0,
            "portrait" => return ratio < 1.0,
            "monitor" => {
                let Some(monitor) = monitor else { return true };
                let exact = f64::from(monitor.width) / f64::from(monitor.height);
                // The API was asked for the nearest standard ratio, so let that one through.
                let tolerance = parse_ratio(&standard_ratio(monitor.width, monitor.height))
                    .map_or(0.08, |standard| (exact - standard).abs().max(0.06) + 0.02);
                (exact, tolerance)
            }
            other => match parse_ratio(other) {
                Some(wanted) => (wanted, 0.05),
                None => return true,
            },
        };
        (ratio - wanted).abs() <= tolerance
    }
}

/// The page typed after `:`, kept within the `pages` there are, as the
/// plugin's page box did; `None` when it is not a number from one.
pub fn typed_page(text: &str, pages: u32) -> Option<u32> {
    let page = text.trim().parse::<u32>().ok().filter(|page| *page > 0)?;
    Some(page.min(pages.max(1)))
}

/// Wallhaven's three on-or-off flags; none at all means the first.
fn bits(flags: [bool; 3]) -> String {
    let bits: String = flags.iter().map(|on| if *on { '1' } else { '0' }).collect();
    if bits == "000" { "100".to_owned() } else { bits }
}

/// The standard ratio nearest a monitor's, within 0.12, or its own reduced.
pub fn standard_ratio(width: u32, height: u32) -> String {
    if height == 0 {
        return "1x1".to_owned();
    }
    let ratio = f64::from(width) / f64::from(height);
    let nearest = RATIOS
        .iter()
        .filter_map(|standard| Some((*standard, (ratio - parse_ratio(standard)?).abs())))
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((standard, difference)) = nearest
        && difference <= 0.12
    {
        return standard.to_owned();
    }
    let (mut a, mut b) = (width, height);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let divisor = a.max(1);
    format!("{}x{}", width / divisor, height / divisor)
}

fn parse_ratio(text: &str) -> Option<f64> {
    let (width, height) = parse_size(text)?;
    Some(f64::from(width) / f64::from(height))
}

/// `2560x1440` as two positive numbers.
pub fn parse_size(text: &str) -> Option<(u32, u32)> {
    let (width, height) = text.trim().split_once('x')?;
    let (width, height) = (width.trim().parse::<u32>().ok()?, height.trim().parse::<u32>().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

/// Percent-encodes everything but the unreserved characters.
fn url_encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Thumbs {
    pub large: String,
    pub original: String,
    pub small: String,
}

/// One result, with only what rWalls uses.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Wallpaper {
    pub id: String,
    /// The full picture's address.
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub resolution: String,
    #[serde(default)]
    pub file_type: String,
    #[serde(default)]
    pub file_size: u64,
    #[serde(default)]
    pub purity: String,
    #[serde(default)]
    pub thumbs: Thumbs,
}

impl Wallpaper {
    pub fn size(&self) -> Option<(u32, u32)> {
        parse_size(&self.resolution)
    }

    pub fn extension(&self) -> &'static str {
        if self.file_type == "image/png" { "png" } else { "jpg" }
    }

    /// The thumbnail the plugin showed, or a smaller one if that is missing.
    pub fn thumbnail(&self) -> &str {
        [&self.thumbs.large, &self.thumbs.original, &self.thumbs.small]
            .into_iter()
            .find(|address| !address.is_empty())
            .map_or("", String::as_str)
    }

    /// The name the picture is saved under in the wallpaper folder.
    pub fn file_stem(&self) -> String {
        format!("wallhaven-{}", self.id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub wallpapers: Vec<Wallpaper>,
    /// Pages there are, as the window counts them.
    pub pages: u32,
    /// The shuffle Wallhaven answered a Random search with.
    pub seed: Option<String>,
}

/// An id goes into file names, so anything but a short plain token is refused
/// before it can reach a path.
pub fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Reads a search's answer into the page shown, leaving out what the ratio
/// check refuses and anything malformed.
pub fn read_page(body: &str, search: &Search, monitor: Option<&Monitor>) -> Result<Page, String> {
    let answer: Value = serde_json::from_str(body).map_err(|_| "Wallhaven's answer was not JSON".to_owned())?;
    let Some(data) = answer["data"].as_array() else {
        return Err(answer["error"].as_str().unwrap_or("Wallhaven's answer had no results").to_owned());
    };
    let last_page = answer["meta"]["last_page"].as_u64().unwrap_or(1).max(1) as u32;
    let pages = if search.relevance_without_words() { last_page.saturating_sub(1).max(1) } else { last_page };
    let wallpapers = data
        .iter()
        .filter_map(|item| serde_json::from_value::<Wallpaper>(item.clone()).ok())
        .filter(|wallpaper| is_safe_id(&wallpaper.id) && !wallpaper.path.is_empty())
        .filter(|wallpaper| wallpaper.size().is_none_or(|size| search.ratio_fits(size, monitor)))
        .collect();
    let seed = answer["meta"]["seed"].as_str().filter(|seed| !seed.is_empty()).map(str::to_owned);
    Ok(Page { wallpapers, pages, seed })
}

/// The agent searches and thumbnails go through: failures are read, not
/// thrown, since Wallhaven says why in its body.
pub fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .user_agent("rWalls")
        .build();
    config.into()
}

/// The agent full pictures come through. A large PNG on a slow link takes
/// longer than a search's 30 seconds to arrive, and one cut off starts again
/// from nothing, so only connecting and the answer's start are limited, and
/// the body gets ten minutes.
pub fn picture_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(600)))
        .http_status_as_error(false)
        .user_agent("rWalls")
        .build();
    config.into()
}

/// One search, answered as the page to show.
pub fn fetch(
    agent: &ureq::Agent,
    base: &str,
    api_key: &str,
    search: &Search,
    monitor: Option<&Monitor>,
) -> Result<Page, String> {
    let address = search.address(base, monitor, !api_key.is_empty());
    let mut request = agent.get(&address).header("Accept", "application/json");
    if !api_key.is_empty() {
        request = request.header("X-API-Key", api_key);
    }
    let mut response = request.call().map_err(|error| format!("Could not reach Wallhaven: {error}"))?;
    let status = response.status().as_u16();
    let body = response.body_mut().read_to_string().unwrap_or_default();
    match status {
        200 => read_page(&body, search, monitor),
        401 => Err("Wallhaven refused the API key".to_owned()),
        429 => Err("Wallhaven allows 45 searches a minute: wait a moment and press r".to_owned()),
        status => {
            let reason = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|answer| answer["error"].as_str().map(str::to_owned));
            Err(reason.unwrap_or_else(|| format!("Wallhaven answered {status}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use fake_server::{FakeServer, Reply};
    use serde_json::json;

    use super::*;
    use crate::config::Config;

    fn search() -> Search {
        Search::new(&Config::default().wallhaven)
    }

    fn monitor(width: u32, height: u32) -> Monitor {
        Monitor { name: "DP-1".to_owned(), width, height }
    }

    fn result(id: &str, resolution: &str) -> Value {
        json!({
            "id": id,
            "url": format!("https://wallhaven.cc/w/{id}"),
            "short_url": format!("https://whvn.cc/{id}"),
            "views": 12, "favorites": 3, "source": "", "purity": "sfw", "category": "anime",
            "dimension_x": 1, "dimension_y": 1,
            "resolution": resolution, "ratio": "1.78",
            "file_size": 4_000_000, "file_type": "image/jpeg",
            "created_at": "2024-01-01 10:00:00", "colors": ["#000000"],
            "path": format!("https://w.wallhaven.cc/full/{0}/wallhaven-{id}.jpg", &id[..2]),
            "thumbs": {
                "large": format!("https://th.wallhaven.cc/lg/{0}/{id}.jpg", &id[..2]),
                "original": format!("https://th.wallhaven.cc/orig/{0}/{id}.jpg", &id[..2]),
                "small": format!("https://th.wallhaven.cc/small/{0}/{id}.jpg", &id[..2]),
            },
        })
    }

    fn answer(results: Vec<Value>, last_page: u32) -> Value {
        json!({
            "data": results,
            "meta": { "current_page": 1, "last_page": last_page, "per_page": 24, "total": 24 * last_page, "query": null, "seed": null },
        })
    }

    #[test]
    fn the_first_search_asks_for_anime_on_the_toplist_in_sixteen_by_nine() {
        assert_eq!(
            search().address("https://wallhaven.cc/api/v1", None, false),
            "https://wallhaven.cc/api/v1/search?categories=010&purity=100&page=1&sorting=toplist&order=desc&ratios=16x9"
        );
    }

    #[test]
    fn words_are_encoded_and_nsfw_needs_a_key() {
        let mut search = search();
        search.words = "kimi no na wa & sky".to_owned();
        search.purity = [true, false, true];
        search.ratio.clear();
        let without = search.address("http://w", None, false);
        assert!(without.contains("purity=100&"), "{without}");
        assert!(without.ends_with("q=kimi%20no%20na%20wa%20%26%20sky"), "{without}");
        assert!(search.address("http://w", None, true).contains("purity=101&"));
    }

    #[test]
    fn relevance_with_no_words_skips_wallhavens_empty_first_page() {
        let mut search = search();
        search.sorting = Sorting::Relevance;
        assert!(search.address("http://w", None, false).contains("page=2&"));
        let body = answer(vec![result("abcdef", "1920x1080")], 5).to_string();
        assert_eq!(read_page(&body, &search, None).unwrap().pages, 4);
        search.words = "sky".to_owned();
        assert!(search.address("http://w", None, false).contains("page=1&"));
        assert_eq!(read_page(&body, &search, None).unwrap().pages, 5);
    }

    #[test]
    fn the_monitors_ratio_and_size_come_from_the_focused_monitor() {
        let mut search = search();
        search.ratio = "monitor".to_owned();
        search.at_least = "monitor".to_owned();
        let address = search.address("http://w", Some(&monitor(5120, 1440)), false);
        assert!(address.ends_with("&atleast=5120x1440&ratios=32x9"), "{address}");
        let address = search.address("http://w", Some(&monitor(1440, 900)), false);
        assert!(address.ends_with("&ratios=16x10"), "{address}");
        // 2:1 is nearest none of Wallhaven's within 0.12.
        let address = search.address("http://w", Some(&monitor(2000, 1000)), false);
        assert!(address.ends_with("&ratios=landscape"), "{address}");
        search.at_least = "2560x1440".to_owned();
        assert!(search.address("http://w", None, false).contains("&atleast=2560x1440"));
    }

    #[test]
    fn later_pages_of_random_continue_the_shuffle_its_first_page_began() {
        let mut search = search();
        search.sorting = Sorting::Random;
        let mut body = answer(vec![result("abcdef", "1920x1080")], 5);
        body["meta"]["seed"] = json!("Xy12Ab");
        let page = read_page(&body.to_string(), &search, None).unwrap();
        assert_eq!(page.seed.as_deref(), Some("Xy12Ab"));
        search.seed = page.seed;
        assert!(!search.address("http://w", None, false).contains("seed="), "the first page is shuffled afresh");
        search.page = 2;
        assert!(search.address("http://w", None, false).ends_with("&seed=Xy12Ab"));
        search.flip_order();
        assert_eq!((search.page, search.seed.as_deref()), (1, None), "o shuffles again");
    }

    #[test]
    fn a_typed_page_is_a_number_from_one_kept_within_the_pages() {
        assert_eq!(typed_page(" 4 ", 30), Some(4));
        assert_eq!(typed_page("99", 30), Some(30));
        assert_eq!(typed_page("2", 0), Some(1));
        for text in ["", "0", "-3", "two", "1.5"] {
            assert_eq!(typed_page(text, 30), None, "{text}");
        }
    }

    #[test]
    fn nearest_standard_ratios() {
        assert_eq!(standard_ratio(2560, 1440), "16x9");
        assert_eq!(standard_ratio(3440, 1440), "21x9");
        assert_eq!(standard_ratio(2000, 1000), "2x1");
        assert_eq!(standard_ratio(1080, 1920), "9x16");
    }

    #[test]
    fn results_of_another_ratio_and_unsafe_ids_are_left_out() {
        let body = answer(
            vec![
                result("94x38z", "1920x1080"),
                result("zzyyxx", "1080x1920"),
                result("../etc", "1920x1080"),
                json!({ "id": "nopath1" }),
            ],
            3,
        )
        .to_string();
        let page = read_page(&body, &search(), None).unwrap();
        assert_eq!(page.wallpapers.iter().map(|wallpaper| wallpaper.id.as_str()).collect::<Vec<_>>(), ["94x38z"]);
        assert_eq!(page.pages, 3);
        let wallpaper = &page.wallpapers[0];
        assert_eq!(wallpaper.thumbnail(), "https://th.wallhaven.cc/lg/94/94x38z.jpg");
        assert_eq!((wallpaper.size(), wallpaper.extension()), (Some((1920, 1080)), "jpg"));
    }

    #[test]
    fn c_s_and_o_go_round_as_in_the_plugin() {
        let mut search = search();
        search.page = 4;
        search.cycle_categories(1);
        assert_eq!((search.category_names(), search.page), ("General".to_owned(), 1));
        search.cycle_categories(1);
        search.cycle_categories(1);
        assert_eq!(search.category_names(), "All");
        search.cycle_categories(1);
        assert_eq!(search.category_names(), "Anime");
        search.cycle_categories(-1);
        assert_eq!(search.category_names(), "All");
        search.cycle_sorting(1);
        assert_eq!(search.sorting, Sorting::Hot);
        search.cycle_sorting(1);
        assert_eq!(search.sorting, Sorting::Relevance);
        search.flip_order();
        assert_eq!(search.order, Order::Asc);
        search.sorting = Sorting::Random;
        search.flip_order();
        assert_eq!(search.order, Order::Asc, "random has no order to flip");
    }

    #[test]
    fn a_search_sends_the_key_and_reads_the_page() {
        let server = FakeServer::start(vec![Reply::json(200, answer(vec![result("94x38z", "3840x2160")], 7))]);
        let page = fetch(&agent(), &server.address(), "secret", &search(), None).unwrap();
        assert_eq!((page.wallpapers.len(), page.pages), (1, 7));
        let request = &server.requests()[0];
        assert!(request.target.starts_with("/search?categories=010"), "{}", request.target);
        assert_eq!(request.header("x-api-key"), Some("secret"));
        assert_eq!(request.header("accept"), Some("application/json"));
    }

    #[test]
    fn without_a_key_no_key_header_is_sent() {
        let server = FakeServer::start(vec![Reply::json(200, answer(vec![], 1))]);
        fetch(&agent(), &server.address(), "", &search(), None).unwrap();
        assert_eq!(server.requests()[0].header("x-api-key"), None);
    }

    #[test]
    fn wallhavens_refusals_say_why() {
        let server = FakeServer::start(vec![
            Reply::json(401, json!({ "error": "Unauthorized" })),
            Reply::json(429, json!({})),
            Reply::json(500, json!({ "error": "Down for maintenance" })),
            Reply::json(200, json!({ "error": "Bad query" })),
        ]);
        let agent = agent();
        let mut problems = Vec::new();
        for _ in 0..4 {
            problems.push(fetch(&agent, &server.address(), "", &search(), None).unwrap_err());
        }
        assert_eq!(problems[0], "Wallhaven refused the API key");
        assert!(problems[1].contains("45 searches a minute"));
        assert_eq!(problems[2], "Down for maintenance");
        assert_eq!(problems[3], "Bad query");
        assert!(
            fetch(&agent, &FakeServer::closed_address(), "", &search(), None)
                .unwrap_err()
                .starts_with("Could not reach")
        );
    }
}
