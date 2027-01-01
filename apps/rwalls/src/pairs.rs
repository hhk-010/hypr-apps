//! Two pictures as one for an ultrawide monitor, which is two 16:9 pictures
//! side by side: joined, blended where they meet, and which pictures of the
//! wallpaper folder would go together. It replaces the dotfiles' `wall-pair`
//! script and its ImageMagick calls, and joins and scores as that did.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use image::imageops::FilterType;
use image::{DynamicImage, Rgb, RgbImage};

use crate::crop::Size;
use crate::local::Picture;

/// The height pictures are compared at: enough to tell two skies apart.
const COMPARED_HEIGHT: u32 = 90;
/// A pair scoring more than this does not go together: 0 is two strips that
/// are the same, 1 black against white.
const MOST: f32 = 0.22;
/// Suggestions one picture is in, so a plain one does not fill the list.
const USES: usize = 2;

/// Under about 21:9 each half would be a narrow slice of its picture.
pub fn wide_enough((width, height): Size) -> bool {
    u64::from(width) * 10 >= u64::from(height) * 23
}

/// The width of each half, and how much of it lies under the other: a third
/// of the height, a pixel more where that makes the halves whole.
fn halves((width, height): Size) -> (u32, u32) {
    let overlap = height / 3 + (width + height / 3) % 2;
    ((width + overlap) / 2, overlap)
}

/// `left` and `right` as one picture of `size`: each fills its half, cut about
/// its middle, and the left one fades into the right one where they overlap,
/// on a smooth curve so neither end of the fade shows.
pub fn join(left: &DynamicImage, right: &DynamicImage, size: Size) -> RgbImage {
    let (half, overlap) = halves(size);
    let fill = |picture: &DynamicImage| picture.resize_to_fill(half, size.1, FilterType::Lanczos3).to_rgb8();
    let (left, right) = thread::scope(|scope| {
        let left = scope.spawn(|| fill(left));
        let right = fill(right);
        (left.join().expect("the left half's thread panicked"), right)
    });
    let fade_from = half - overlap;
    let shares: Vec<f32> = (0..overlap)
        .map(|at| {
            let along = at as f32 / overlap.saturating_sub(1).max(1) as f32;
            along * along * (3.0 - 2.0 * along)
        })
        .collect();
    RgbImage::from_fn(size.0, size.1, |x, y| {
        if x < fade_from {
            return *left.get_pixel(x, y);
        }
        let on_right = right.get_pixel(x - fade_from, y);
        let Some(share) = shares.get((x - fade_from) as usize) else { return *on_right };
        let on_left = left.get_pixel(x, y);
        Rgb(std::array::from_fn(|channel| {
            let (from, to) = (f32::from(on_left[channel]), f32::from(on_right[channel]));
            (from + (to - from) * share).round() as u8
        }))
    })
}

/// Whether this picture is one of the two in `pair`, a joined one's name after `pair-`.
fn is_half_of(stem: &str, pair: &str) -> bool {
    pair.strip_prefix(stem).is_some_and(|rest| rest.starts_with('+') && rest.len() > 1)
        || pair.strip_suffix(stem).is_some_and(|rest| rest.ends_with('+') && rest.len() > 1)
}

/// The joined picture's name, without its extension.
pub fn stem_of(left: &str, right: &str) -> String {
    format!("pair-{left}+{right}")
}

/// A picture's name without its extension.
pub fn stem(picture: &Picture) -> &str {
    picture.name.rsplit_once('.').map_or(&picture.name, |(stem, _)| stem)
}

/// Two pictures that go together.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub left: Picture,
    pub right: Picture,
    pub theme: String,
    pub score: f32,
}

/// The theme of a picture named `<theme>-<number>-<name>`, as the dotfiles'
/// install names Omarchy's. Joined pictures and fitted copies have none.
fn theme_of(stem: &str) -> Option<&str> {
    if stem.starts_with("pair-") || is_fitted(stem) {
        return None;
    }
    // The last number between dashes, so a theme's own name may hold one.
    stem.match_indices('-').rev().find_map(|(at, _)| {
        let (number, _) = stem[at + 1..].split_once('-')?;
        let counted = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
        (counted && at > 0).then(|| &stem[..at])
    })
}

/// Whether the name is one `crop::fitted_name` gave: `…-fit-<W>x<H>-<X>-<Y>-<W>x<H>`.
fn is_fitted(stem: &str) -> bool {
    let Some((_, cut)) = stem.rsplit_once("-fit-") else { return false };
    let parts: Vec<&str> = cut.split('-').collect();
    parts.len() == 4 && parts[0].contains('x') && parts[3].contains('x')
}

/// A small copy's strips that would lie under another picture: its left edge
/// and its right one.
struct Edges {
    left: Vec<u8>,
    right: Vec<u8>,
}

impl Edges {
    fn of(picture: &DynamicImage, size: Size) -> Self {
        // The copy is cut as `join` cuts the picture, so the strips are the ones that would be blended.
        let width = (u64::from(COMPARED_HEIGHT) * u64::from(size.0) / u64::from(size.1)) as u32;
        let (half, overlap) = halves((width, COMPARED_HEIGHT));
        let small = picture.resize_to_fill(half, COMPARED_HEIGHT, FilterType::Triangle).to_rgb8();
        let strip =
            |from: u32| image::imageops::crop_imm(&small, from, 0, overlap, COMPARED_HEIGHT).to_image().into_raw();
        Self { left: strip(0), right: strip(half - overlap) }
    }
}

/// How far apart two strips are, the root of their mean squared difference.
fn difference(one: &[u8], other: &[u8]) -> f32 {
    let sum: f64 = one
        .iter()
        .zip(other)
        .map(|(one, other)| {
            let apart = (f64::from(*one) - f64::from(*other)) / 255.0;
            apart * apart
        })
        .sum();
    (sum / one.len().max(1) as f64).sqrt() as f32
}

/// The pairs among `pictures` that go together on a monitor of `size`, the
/// best first: two of one folder and theme whose edges match, each two once,
/// the better way round, and none that is half of a joined one already. `small` gives a picture's
/// thumbnail, which is enough to compare; one that cannot be read is left out.
/// Whether two scenes make sense side by side is for the eye to say.
pub fn suggest(
    pictures: &[Picture],
    size: Size,
    small: &(dyn Fn(&Picture) -> Option<DynamicImage> + Sync),
) -> Vec<Suggestion> {
    let joined: Vec<&str> = pictures.iter().filter_map(|picture| stem(picture).strip_prefix("pair-")).collect();
    let themed: Vec<(&Picture, &str)> = pictures
        .iter()
        .filter(|picture| !joined.iter().any(|pair| is_half_of(stem(picture), pair)))
        .filter_map(|picture| Some((picture, theme_of(stem(picture))?)))
        .collect();
    let edges = edges_of(&themed, size, small);
    let mut groups: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for (at, (picture, theme)) in themed.iter().enumerate() {
        groups.entry((&picture.folder, theme)).or_default().push(at);
    }
    let mut scored: Vec<(f32, usize, usize)> = Vec::new();
    for members in groups.values() {
        for &left in members {
            for &right in members {
                let (Some(on_left), Some(on_right)) = (&edges[left], &edges[right]) else { continue };
                if left == right {
                    continue;
                }
                let score = difference(&on_left.right, &on_right.left);
                if score <= MOST {
                    scored.push((score, left, right));
                }
            }
        }
    }
    // By name where two score the same, so the order does not change from one start to the next.
    let names = |(_, left, right): &(f32, usize, usize)| (&themed[*left].0.name, &themed[*right].0.name);
    scored.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| names(a).cmp(&names(b))));
    let mut uses = vec![0; themed.len()];
    let mut seen = HashSet::new();
    scored
        .into_iter()
        .filter(|&(_, left, right)| {
            let wanted = uses[left] < USES && uses[right] < USES && seen.insert((left.min(right), left.max(right)));
            if wanted {
                uses[left] += 1;
                uses[right] += 1;
            }
            wanted
        })
        .map(|(score, left, right)| Suggestion {
            left: themed[left].0.clone(),
            right: themed[right].0.clone(),
            theme: themed[left].1.to_owned(),
            score,
        })
        .collect()
}

/// Every picture's edges, on a few threads: the first time each thumbnail is
/// made from the full picture, which takes a while.
fn edges_of(
    themed: &[(&Picture, &str)],
    size: Size,
    small: &(dyn Fn(&Picture) -> Option<DynamicImage> + Sync),
) -> Vec<Option<Edges>> {
    let found: Vec<Mutex<Option<Edges>>> = themed.iter().map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    let threads = thread::available_parallelism().map_or(4, usize::from).min(8);
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some((picture, _)) = themed.get(at) else { return };
                    let edges = small(picture).map(|picture| Edges::of(&picture, size));
                    *found[at].lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = edges;
                }
            });
        }
    });
    found.into_iter().map(|edges| edges.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner())).collect()
}

/// The themes of `suggestions`, by name.
pub fn themes(suggestions: &[Suggestion]) -> Vec<&str> {
    let mut themes: Vec<&str> = suggestions.iter().map(|suggestion| suggestion.theme.as_str()).collect();
    themes.sort_unstable();
    themes.dedup();
    themes
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::SystemTime;

    use super::*;

    fn plain(width: u32, height: u32, colour: [u8; 3]) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb(colour)))
    }

    fn picture(folder: &str, name: &str) -> Picture {
        Picture {
            path: PathBuf::from("/walls").join(folder).join(name),
            name: name.to_owned(),
            folder: folder.to_owned(),
            modified: SystemTime::UNIX_EPOCH,
            bytes: 1,
        }
    }

    /// A picture fading across from one grey to another.
    fn fading(from: u8, to: u8) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(320, 180, |x, _| {
            let grey = f32::from(from) + (f32::from(to) - f32::from(from)) * x as f32 / 319.0;
            Rgb([grey as u8; 3])
        }))
    }

    fn names(suggestions: &[Suggestion]) -> Vec<(&str, &str)> {
        suggestions.iter().map(|pair| (pair.left.name.as_str(), pair.right.name.as_str())).collect()
    }

    #[test]
    fn only_a_monitor_of_21_by_9_or_wider_takes_two() {
        for size in [(7680, 2160), (5120, 1440), (3440, 1440), (2560, 1080)] {
            assert!(wide_enough(size), "{size:?}");
        }
        for size in [(3840, 2160), (2880, 1800), (1440, 2560)] {
            assert!(!wide_enough(size), "{size:?}");
        }
    }

    #[test]
    fn the_halves_cover_the_whole_width_with_the_overlap_shared() {
        for size in [(7680, 2160), (5120, 1440), (3440, 1440), (2561, 1080), (320, 90)] {
            let (half, overlap) = halves(size);
            assert_eq!(2 * half - overlap, size.0, "{size:?}");
        }
        assert_eq!(halves((7680, 2160)), (4200, 720));
    }

    #[test]
    fn the_left_one_fades_into_the_right_one_over_the_overlap() {
        let size = (320, 90);
        let joined = join(&plain(160, 90, [0, 0, 0]), &plain(320, 180, [200, 100, 50]), size);
        assert_eq!(joined.dimensions(), size);
        let (half, overlap) = halves(size);
        let from = half - overlap;
        for x in [0, from - 1, from] {
            assert_eq!(joined.get_pixel(x, 40).0, [0, 0, 0], "{x}");
        }
        for x in [half - 1, half, size.0 - 1] {
            assert_eq!(joined.get_pixel(x, 40).0, [200, 100, 50], "{x}");
        }
        let reds: Vec<u8> = (from..half).map(|x| joined.get_pixel(x, 10)[0]).collect();
        assert!(reds.is_sorted(), "{reds:?}");
        assert!((90..=110).contains(&reds[reds.len() / 2]), "half way in the middle: {reds:?}");
    }

    #[test]
    fn a_theme_is_what_comes_before_the_last_number_in_the_name() {
        assert_eq!(theme_of("rose-pine-1-misty-mountain-valley"), Some("rose-pine"));
        assert_eq!(theme_of("tokyo-2-night-3-rain"), Some("tokyo-2-night"));
        for stem in [
            "wallhaven-94x38z",
            "1-a",
            "-1-a",
            "nord-1",
            "pair-nord-1-a+nord-2-b",
            "nord-1-a-fit-3840x2160-0-10-3840x2160",
        ] {
            assert_eq!(theme_of(stem), None, "{stem}");
        }
        assert_eq!(theme_of("nord-1-fit-for-a-king"), Some("nord"), "only a fitted copy's whole ending counts");
    }

    #[test]
    fn two_whose_edges_match_are_suggested_the_better_way_round() {
        let pictures =
            [picture("omarchy", "nord-1-a.jpg"), picture("omarchy", "nord-2-b.jpg"), picture("", "nord-3-c.jpg")];
        // 1 ends where 2 begins; 2 ends far from where 1 begins. 3 would go with both, from another folder.
        let small =
            |picture: &Picture| Some(if picture.name.contains("-1-") { fading(0, 120) } else { fading(120, 255) });
        let found = suggest(&pictures, (7680, 2160), &small);
        assert_eq!(names(&found), [("nord-1-a.jpg", "nord-2-b.jpg")]);
        assert_eq!(found[0].theme, "nord");
        assert!(found[0].score < 0.2, "{}", found[0].score);
    }

    #[test]
    fn one_picture_is_in_two_suggestions_at_most_and_unreadable_ones_in_none() {
        let pictures: Vec<Picture> = (1..=6).map(|at| picture("", &format!("plain-{at}-x.png"))).collect();
        let small = |picture: &Picture| (!picture.name.contains("-6-")).then(|| plain(32, 18, [9, 9, 9]));
        let found = suggest(&pictures, (7680, 2160), &small);
        for picture in &pictures {
            let uses = found.iter().filter(|pair| pair.left == *picture || pair.right == *picture).count();
            assert!(uses <= if picture.name.contains("-6-") { 0 } else { USES }, "{}: {uses}", picture.name);
        }
        assert_eq!(names(&found)[0], ("plain-1-x.png", "plain-2-x.png"), "by name where all score the same");
    }

    #[test]
    fn a_half_is_known_by_its_whole_name() {
        assert!(is_half_of("nord-1-a", "nord-1-a+nord-2-b") && is_half_of("nord-2-b", "nord-1-a+nord-2-b"));
        for other in ["nord-1", "nord-1-a+", "2-b", "nord-2", "nord-3-c"] {
            assert!(!is_half_of(other, "nord-1-a+nord-2-b"), "{other}");
        }
    }

    #[test]
    fn a_picture_joined_already_is_not_suggested_with_any_other() {
        let mut pictures: Vec<Picture> = ["nord-1-a.jpg", "nord-2-b.jpg", "nord-3-c.jpg", "nord-4-d.jpg"]
            .map(|name| picture("omarchy", name))
            .into();
        let small = |_: &Picture| Some(plain(32, 18, [9, 9, 9]));
        assert_eq!(suggest(&pictures, (7680, 2160), &small).len(), 3, "the first three with each other");
        pictures.push(picture("ultrawide", "pair-nord-2-b+nord-1-a.webp"));
        assert_eq!(names(&suggest(&pictures, (7680, 2160), &small)), [("nord-3-c.jpg", "nord-4-d.jpg")]);
    }

    #[test]
    fn the_themes_are_named_once_each() {
        let of = |theme: &str| Suggestion {
            left: picture("", "a.jpg"),
            right: picture("", "b.jpg"),
            theme: theme.to_owned(),
            score: 0.1,
        };
        assert_eq!(themes(&[of("nord"), of("everforest"), of("nord")]), ["everforest", "nord"]);
    }
}
