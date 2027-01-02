//! Two pictures as one for an ultrawide monitor, which is two 16:9 pictures
//! side by side: joined, blended where they meet, and which pictures of the
//! wallpaper folder would go together. It replaces the dotfiles' `wall-pair`
//! script and its ImageMagick calls, and joins as that did.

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
/// Edges closer than this count as the same, so two plain black ones are not
/// put before two that go together all over.
const ALIKE: f32 = 0.08;
/// How far apart the colours of two whole pictures may be, and what that
/// counts for beside their edges. Both were chosen by looking at the pairs
/// among some forty of Wallhaven's pictures: with the edges alone, a fire goes
/// beside a grey fence.
const COLOURS_MOST: f32 = 0.09;
const COLOURS_WEIGHT: f32 = 1.5;
/// The steps from a picture's least to most of a colour that are compared.
const STEPS: usize = 16;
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
    pub score: f32,
}

/// Whether the name is one `crop::fitted_name` gave: `…-fit-<W>x<H>-<X>-<Y>-<W>x<H>`.
fn is_fitted(stem: &str) -> bool {
    let Some((_, cut)) = stem.rsplit_once("-fit-") else { return false };
    let parts: Vec<&str> = cut.split('-').collect();
    parts.len() == 4 && parts[0].contains('x') && parts[3].contains('x')
}

/// What is compared of a picture: the strips of a small copy that would lie
/// under another picture, its left edge and its right one, and its colours.
struct Look {
    left: Vec<u8>,
    right: Vec<u8>,
    colours: Vec<f32>,
}

impl Look {
    fn of(picture: &DynamicImage, size: Size) -> Self {
        // The copy is cut as `join` cuts the picture, so the strips are the ones that would be blended.
        let width = (u64::from(COMPARED_HEIGHT) * u64::from(size.0) / u64::from(size.1)) as u32;
        let (half, overlap) = halves((width, COMPARED_HEIGHT));
        let small = picture.resize_to_fill(half, COMPARED_HEIGHT, FilterType::Triangle).to_rgb8();
        let strip =
            |from: u32| image::imageops::crop_imm(&small, from, 0, overlap, COMPARED_HEIGHT).to_image().into_raw();
        Self { left: strip(0), right: strip(half - overlap), colours: colours(&small) }
    }
}

/// How light, how red against green and how yellow against blue a picture is,
/// each as `STEPS` values from its least to its most, wherever in it they are.
fn colours(picture: &RgbImage) -> Vec<f32> {
    let measures: [fn([f32; 3]) -> f32; 3] = [
        |[red, green, blue]| (red + green + blue) / 3.0,
        |[red, green, _]| red - green,
        |[red, green, blue]| (red + green) / 2.0 - blue,
    ];
    measures
        .iter()
        .flat_map(|measure| {
            let mut values: Vec<f32> =
                picture.pixels().map(|pixel| measure(pixel.0.map(|channel| f32::from(channel) / 255.0))).collect();
            values.sort_unstable_by(f32::total_cmp);
            (0..STEPS).map(move |step| values[(2 * step + 1) * values.len() / (2 * STEPS)])
        })
        .collect()
}

/// How far apart two pictures' colours are, the mean of their differences.
fn colours_apart(one: &[f32], other: &[f32]) -> f32 {
    one.iter().zip(other).map(|(one, other)| (one - other).abs()).sum::<f32>() / one.len().max(1) as f32
}

/// How badly `right` goes beside `left`, or `None` when it does not.
fn score(left: &Look, right: &Look) -> Option<f32> {
    let edges = difference(&left.right, &right.left);
    let colours = colours_apart(&left.colours, &right.colours);
    (edges <= MOST && colours <= COLOURS_MOST).then(|| edges.max(ALIKE) + colours * COLOURS_WEIGHT)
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
/// best first: two of one folder whose edges and colours match, each two once,
/// the better way round. Left out are joined pictures and their halves, fitted
/// copies, and pictures already as wide as such a monitor. `small` gives a
/// picture's thumbnail, which is enough to compare; one that cannot be read is
/// left out too.
/// Whether two scenes make sense side by side is for the eye to say.
pub fn suggest(
    pictures: &[Picture],
    size: Size,
    small: &(dyn Fn(&Picture) -> Option<DynamicImage> + Sync),
) -> Vec<Suggestion> {
    let joined: Vec<&str> = pictures.iter().filter_map(|picture| stem(picture).strip_prefix("pair-")).collect();
    let single: Vec<&Picture> = pictures
        .iter()
        .filter(|picture| !stem(picture).starts_with("pair-") && !is_fitted(stem(picture)))
        .filter(|picture| !joined.iter().any(|pair| is_half_of(stem(picture), pair)))
        .collect();
    let looks = looks_of(&single, size, small);
    let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
    for (at, picture) in single.iter().enumerate() {
        groups.entry(&picture.folder).or_default().push(at);
    }
    let mut scored: Vec<(f32, usize, usize)> = Vec::new();
    for members in groups.values() {
        for &left in members {
            for &right in members {
                let (Some(on_left), Some(on_right)) = (&looks[left], &looks[right]) else { continue };
                if left == right {
                    continue;
                }
                if let Some(score) = score(on_left, on_right) {
                    scored.push((score, left, right));
                }
            }
        }
    }
    // By name where two score the same, so the order does not change from one start to the next.
    let names = |(_, left, right): &(f32, usize, usize)| (&single[*left].name, &single[*right].name);
    scored.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| names(a).cmp(&names(b))));
    let mut uses = vec![0; single.len()];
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
        .map(|(score, left, right)| Suggestion { left: single[left].clone(), right: single[right].clone(), score })
        .collect()
}

/// Every picture's look, on a few threads: the first time each thumbnail is
/// made from the full picture, which takes a while.
fn looks_of(
    pictures: &[&Picture],
    size: Size,
    small: &(dyn Fn(&Picture) -> Option<DynamicImage> + Sync),
) -> Vec<Option<Look>> {
    let found: Vec<Mutex<Option<Look>>> = pictures.iter().map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    let threads = thread::available_parallelism().map_or(4, usize::from).min(8);
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(picture) = pictures.get(at) else { return };
                    let look = small(picture)
                        .filter(|picture| !wide_enough((picture.width(), picture.height())))
                        .map(|picture| Look::of(&picture, size));
                    *found[at].lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = look;
                }
            });
        }
    });
    found.into_iter().map(|look| look.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner())).collect()
}

/// The folders `suggestions` are from, by name.
pub fn folders(suggestions: &[Suggestion]) -> Vec<&str> {
    let mut folders: Vec<&str> =
        suggestions.iter().map(|pair| pair.left.folder.as_str()).filter(|folder| !folder.is_empty()).collect();
    folders.sort_unstable();
    folders.dedup();
    folders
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
    fn two_whose_edges_match_are_suggested_the_better_way_round() {
        let pictures = [picture("wallhaven", "abc.jpg"), picture("wallhaven", "def.png"), picture("", "ghi.jpg")];
        // The first ends where the second begins; the second ends far from where the first begins. The third
        // would go with both, from another folder.
        let small =
            |picture: &Picture| Some(if picture.name == "abc.jpg" { fading(70, 110) } else { fading(110, 130) });
        let found = suggest(&pictures, (7680, 2160), &small);
        assert_eq!(names(&found), [("abc.jpg", "def.png")]);
        assert!(found[0].score < 0.25, "{}", found[0].score);
    }

    /// Black at both edges, with `colour` in the middle half.
    fn black_edged(colour: [u8; 3]) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(320, 180, |x, _| {
            Rgb(if (80..240).contains(&x) { colour } else { [0; 3] })
        }))
    }

    #[test]
    fn matching_edges_are_not_enough_when_the_colours_are_far_apart() {
        let pictures = ["fire.jpg", "embers.jpg", "sea.jpg"].map(|name| picture("wallhaven", name));
        let small = |picture: &Picture| {
            Some(black_edged(match picture.name.as_str() {
                "fire.jpg" => [220, 80, 20],
                "embers.jpg" => [200, 70, 30],
                _ => [20, 90, 220],
            }))
        };
        assert_eq!(names(&suggest(&pictures, (7680, 2160), &small)), [("embers.jpg", "fire.jpg")]);
    }

    #[test]
    fn two_plain_edges_do_not_come_before_closer_colours() {
        let pictures = ["a.jpg", "b.jpg", "c.jpg", "d.jpg"].map(|name| picture("wallhaven", name));
        // a and b have the same black edges; c and d, a little apart at the edges, are the same all over.
        let small = |picture: &Picture| {
            Some(match picture.name.as_str() {
                "a.jpg" => black_edged([120, 120, 120]),
                "b.jpg" => black_edged([170, 170, 170]),
                "c.jpg" => plain(320, 180, [200, 200, 200]),
                _ => plain(320, 180, [212, 212, 212]),
            })
        };
        assert_eq!(names(&suggest(&pictures, (7680, 2160), &small)), [("c.jpg", "d.jpg"), ("a.jpg", "b.jpg")]);
    }

    #[test]
    fn joined_and_fitted_and_already_wide_pictures_are_not_suggested() {
        let pictures = ["a.jpg", "pair-x+y.jpg", "a-fit-3840x2160-0-10-3840x2160.jpg", "wide.jpg", "b.jpg"]
            .map(|name| picture("", name));
        let small = |picture: &Picture| Some(plain(if picture.name == "wide.jpg" { 64 } else { 32 }, 18, [9, 9, 9]));
        assert_eq!(names(&suggest(&pictures, (7680, 2160), &small)), [("a.jpg", "b.jpg")]);
        assert!(!is_fitted("nord-1-fit-for-a-king"), "only a fitted copy's whole ending counts");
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
    fn the_folders_are_named_once_each() {
        let of =
            |folder: &str| Suggestion { left: picture(folder, "a.jpg"), right: picture(folder, "b.jpg"), score: 0.1 };
        assert_eq!(folders(&[of("wallhaven"), of("omarchy"), of(""), of("wallhaven")]), ["omarchy", "wallhaven"]);
    }
}
