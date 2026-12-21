//! Turning a picture file into pixels the window can show. Photos are turned
//! the way the camera says they were held, and a picture larger than the
//! graphics card takes is shrunk to fit it; the status line still gives the
//! picture's own size.
//!
//! An SVG has no pixels of its own, only a size it is meant to be drawn at, so
//! it is drawn first at that size and again by `draw_vector` at each zoom, to
//! stay sharp however close it is looked at.

use std::path::Path;
use std::sync::OnceLock;

use eframe::egui::ColorImage;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageReader};
use resvg::{tiny_skia, usvg};

/// More screen pixels than this in one drawing of an SVG would take too much
/// memory (128 MB), so a closer look than that is drawn this large and scaled.
const MOST_VECTOR_PIXELS: u64 = 32 * 1024 * 1024;

/// A decoded picture.
#[derive(Debug)]
pub struct Picture {
    /// The picture's own size in pixels, turned upright. For an SVG, the size
    /// it says it is meant to be drawn at.
    pub size: [usize; 2],
    /// Its pixels, shrunk if the picture is larger than the window can draw.
    pub image: ColorImage,
    /// An SVG, which `draw_vector` can draw again at another size.
    pub vector: bool,
}

/// Whether `path` names an SVG, compressed or not. SVG is text, so its
/// contents cannot be told from other text the way a PNG's can.
pub fn is_vector(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "svg" | "svgz"))
}

/// Decodes `path`, shrinking it to at most `largest` pixels a side.
pub fn decode(path: &Path, largest: usize) -> Result<Picture, String> {
    if is_vector(path) {
        let tree = read_vector(path)?;
        let size = tree.size();
        let own = [size.width().round().max(1.0) as usize, size.height().round().max(1.0) as usize];
        return Ok(Picture { size: own, image: draw(&tree, fitting(own, largest)), vector: true });
    }
    let reader = ImageReader::open(path).map_err(|error| error.to_string())?;
    // The contents, not the extension, say what the file is: a PNG named .jpg still opens.
    let reader = reader.with_guessed_format().map_err(|error| error.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
    // A missing or broken EXIF block only means the photo is shown as stored.
    let orientation = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    let size = [picture.width() as usize, picture.height() as usize];
    let largest = largest.max(1) as u32;
    if picture.width() > largest || picture.height() > largest {
        // `resize` keeps the shape, fitting the picture inside the square.
        picture = picture.resize(largest, largest, FilterType::Triangle);
    }
    let pixels = picture.into_rgba8();
    let image = ColorImage::from_rgba_unmultiplied([pixels.width() as usize, pixels.height() as usize], &pixels);
    Ok(Picture { size, image, vector: false })
}

/// Draws the SVG at `path` `pixels` in size, or as near as fits in `largest`
/// pixels a side and in memory, keeping its shape.
pub fn draw_vector(path: &Path, pixels: [usize; 2], largest: usize) -> Result<Picture, String> {
    let tree = read_vector(path)?;
    let size = tree.size();
    let own = [size.width().round().max(1.0) as usize, size.height().round().max(1.0) as usize];
    Ok(Picture { size: own, image: draw(&tree, fitting(pixels, largest)), vector: true })
}

/// `pixels` shrunk, keeping its shape, until no side is over `largest` and the
/// whole is no more than `MOST_VECTOR_PIXELS`.
pub fn fitting(pixels: [usize; 2], largest: usize) -> [usize; 2] {
    let [width, height] = pixels.map(|side| side.max(1) as f64);
    let by_side = largest.max(1) as f64 / width.max(height);
    let by_area = (MOST_VECTOR_PIXELS as f64 / (width * height)).sqrt();
    let shrink = by_side.min(by_area).min(1.0);
    [(width * shrink).round().max(1.0) as usize, (height * shrink).round().max(1.0) as usize]
}

fn read_vector(path: &Path) -> Result<usvg::Tree, String> {
    let data = std::fs::read(path).map_err(|error| error.to_string())?;
    let options = usvg::Options {
        // Pictures an SVG links to sit beside it.
        resources_dir: path.parent().map(Path::to_owned),
        ..usvg::Options::default()
    };
    let resolvers = usvg::Resolvers { font: fonts(), ..usvg::Resolvers::default() };
    // A compressed SVG (.svgz) is unpacked here too.
    usvg::Tree::from_data(&data, &options, &resolvers).map_err(|error| error.to_string())
}

/// The system's fonts, for text in an SVG. They are looked through only when
/// the first SVG with text needs one, and then kept: that takes longer than
/// drawing most SVGs.
fn fonts() -> &'static usvg::FontdbResolver {
    static FONTS: OnceLock<usvg::FontdbResolver> = OnceLock::new();
    FONTS.get_or_init(usvg::FontdbResolver::system)
}

/// Draws `tree` stretched to exactly `pixels`, on a clear background.
fn draw(tree: &usvg::Tree, [width, height]: [usize; 2]) -> ColorImage {
    let Some(mut canvas) = tiny_skia::Pixmap::new(width as u32, height as u32) else {
        return ColorImage::new([1, 1], vec![eframe::egui::Color32::TRANSPARENT]);
    };
    let size = tree.size();
    let transform = tiny_skia::Transform::from_scale(width as f32 / size.width(), height as f32 / size.height());
    resvg::render(tree, transform, &mut canvas.as_mut());
    // tiny-skia keeps its colours already multiplied by their opacity, as egui wants them.
    ColorImage::from_rgba_premultiplied([width, height], canvas.data())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    use image::{ImageFormat, Rgba, RgbaImage};

    /// Writes a picture `width` by `height` whose top-left pixel is red and the rest blue.
    pub fn write_picture(path: &Path, width: u32, height: u32) {
        let mut picture = RgbaImage::from_pixel(width, height, Rgba([0, 0, 255, 255]));
        picture.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        picture.save_with_format(path, ImageFormat::Png).unwrap();
    }

    #[test]
    fn a_picture_is_decoded_with_its_size_and_pixels() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("small.png");
        write_picture(&path, 3, 2);
        let picture = decode(&path, 4096).unwrap();
        assert_eq!(picture.size, [3, 2]);
        assert_eq!(picture.image.size, [3, 2]);
        assert_eq!(picture.image.pixels[0], eframe::egui::Color32::from_rgb(255, 0, 0));
    }

    #[test]
    fn a_picture_larger_than_the_window_can_draw_is_shrunk_but_keeps_its_size() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("wide.png");
        write_picture(&path, 400, 100);
        let picture = decode(&path, 200).unwrap();
        assert_eq!(picture.size, [400, 100]);
        assert_eq!(picture.image.size, [200, 50]);
    }

    #[test]
    fn the_contents_decide_the_format_not_the_name() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("really a png.jpg");
        write_picture(&path, 2, 2);
        assert!(decode(&path, 4096).is_ok());
    }

    /// Writes an SVG `width` by `height`, its left half red and its right half blue.
    pub fn write_vector(path: &Path, width: u32, height: u32) {
        let half = width / 2;
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">
            <rect width="{half}" height="{height}" fill="red"/>
            <rect x="{half}" width="{half}" height="{height}" fill="blue"/></svg>"#
        );
        std::fs::write(path, svg).unwrap();
    }

    #[test]
    fn an_svg_is_drawn_at_its_own_size_first() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("drawing.svg");
        write_vector(&path, 40, 20);
        let picture = decode(&path, 4096).unwrap();
        assert!(picture.vector);
        assert_eq!(picture.size, [40, 20]);
        assert_eq!(picture.image.size, [40, 20]);
        assert_eq!(picture.image.pixels[0], eframe::egui::Color32::from_rgb(255, 0, 0));
        assert_eq!(picture.image.pixels[39], eframe::egui::Color32::from_rgb(0, 0, 255));
    }

    #[test]
    fn an_svg_is_drawn_again_sharp_at_a_larger_size_keeping_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("drawing.svg");
        write_vector(&path, 40, 20);
        let picture = draw_vector(&path, [400, 200], 4096).unwrap();
        assert_eq!(picture.size, [40, 20]);
        assert_eq!(picture.image.size, [400, 200]);
        // Sharp: the pixels either side of the middle are wholly one colour or the other.
        let row = 100 * 400;
        assert_eq!(picture.image.pixels[row + 199], eframe::egui::Color32::from_rgb(255, 0, 0));
        assert_eq!(picture.image.pixels[row + 200], eframe::egui::Color32::from_rgb(0, 0, 255));
    }

    #[test]
    fn a_compressed_svg_opens_too() {
        use std::io::Write;
        let folder = tempfile::tempdir().unwrap();
        let plain = folder.path().join("plain.svg");
        write_vector(&plain, 10, 10);
        let path = folder.path().join("packed.svgz");
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        packed.write_all(&std::fs::read(&plain).unwrap()).unwrap();
        std::fs::write(&path, packed.finish().unwrap()).unwrap();
        assert_eq!(decode(&path, 4096).unwrap().size, [10, 10]);
    }

    #[test]
    fn a_close_look_at_an_svg_is_drawn_no_larger_than_memory_and_the_card_allow() {
        assert_eq!(fitting([400, 200], 4096), [400, 200]);
        assert_eq!(fitting([8000, 4000], 4096), [4096, 2048]);
        let [width, height] = fitting([16000, 16000], 16384);
        assert_eq!(width, height);
        assert!((width * height) as u64 <= MOST_VECTOR_PIXELS + 2 * width as u64);
        assert_eq!(fitting([0, 5], 100), [1, 5]);
    }

    #[test]
    fn only_svg_names_are_vectors() {
        assert!(is_vector(Path::new("a.svg")));
        assert!(is_vector(Path::new("a.SVGZ")));
        assert!(!is_vector(Path::new("a.png")));
        assert!(!is_vector(Path::new("svg")));
    }

    #[test]
    fn a_broken_svg_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("broken.svg");
        std::fs::write(&path, b"<svg").unwrap();
        assert!(!decode(&path, 4096).unwrap_err().is_empty());
    }

    /// AVIF needs dav1d, which rView takes from the system on Linux only. No
    /// Rust crate writes AVIF without building an encoder, so this one is a
    /// file: 16 by 8, its left half red and its right half blue, made with
    /// ffmpeg's libaom-av1.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_avif_is_decoded() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("two-colours.avif");
        std::fs::write(&path, include_bytes!("../tests/pictures/two-colours.avif")).unwrap();
        let picture = decode(&path, 4096).unwrap();
        assert!(!picture.vector);
        assert_eq!(picture.size, [16, 8]);
        let near = |pixel: eframe::egui::Color32, [r, g, b]: [u8; 3]| {
            pixel.r().abs_diff(r) < 40 && pixel.g().abs_diff(g) < 40 && pixel.b().abs_diff(b) < 40
        };
        let row = 4 * 16;
        assert!(near(picture.image.pixels[row + 1], [255, 0, 0]), "{:?}", picture.image.pixels[row + 1]);
        assert!(near(picture.image.pixels[row + 14], [0, 0, 255]), "{:?}", picture.image.pixels[row + 14]);
    }

    #[test]
    fn a_broken_file_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("broken.png");
        std::fs::write(&path, b"not a picture").unwrap();
        assert!(!decode(&path, 4096).unwrap_err().is_empty());
        assert!(decode(&folder.path().join("missing.png"), 4096).is_err());
    }
}
