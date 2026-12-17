//! Converts between the clipboard's formats and plain Rust values, for the
//! formats both systems use. Pure byte work with no system calls, so every
//! branch can be tested.

use std::io::Cursor;

use anyhow::Result;
use image::{ImageFormat, RgbaImage};

pub fn decode_png(png: &[u8]) -> Result<RgbaImage> {
    let image = image::load_from_memory_with_format(png, ImageFormat::Png)?;
    Ok(image.to_rgba8())
}

pub fn encode_png(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png)?;
    Ok(png.into_inner())
}

/// Shrinks an image to fit `max_side`, keeping its shape. Small images are
/// returned as they are.
pub fn preview_of(image: &RgbaImage, max_side: u32) -> RgbaImage {
    let longest = image.width().max(image.height());
    if longest <= max_side || max_side == 0 {
        return image.clone();
    }
    let scale = |side: u32| ((u64::from(side) * u64::from(max_side)) / u64::from(longest)).max(1) as u32;
    image::imageops::thumbnail(image, scale(image.width()), scale(image.height()))
}

/// Whether the text is nothing but one web, file or data address.
pub fn is_link(text: &str) -> bool {
    let text = text.trim();
    let schemes = ["http://", "https://", "file:", "data:"];
    let has_scheme = schemes.iter().any(|scheme| text.to_lowercase().starts_with(scheme));
    has_scheme && !text.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    fn gradient(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| Rgba([(x * 40) as u8, (y * 60) as u8, 200, 255]))
    }

    #[test]
    fn png_round_trips() {
        let image = gradient(5, 3);
        assert_eq!(decode_png(&encode_png(&image).unwrap()).unwrap(), image);
    }

    #[test]
    fn a_damaged_png_is_an_error_not_a_panic() {
        assert!(decode_png(b"not a png").is_err());
    }

    #[test]
    fn preview_shrinks_only_large_images_and_keeps_their_shape() {
        assert_eq!(preview_of(&gradient(40, 20), 64).dimensions(), (40, 20));
        assert_eq!(preview_of(&gradient(400, 100), 100).dimensions(), (100, 25));
        assert_eq!(preview_of(&gradient(10, 4000), 100).dimensions(), (1, 100));
        assert_eq!(preview_of(&gradient(40, 20), 0).dimensions(), (40, 20));
    }

    #[test]
    fn a_link_is_one_address_and_nothing_else() {
        for link in ["https://example.com/a.png", " HTTP://x.y/z ", "data:image/png;base64,AAAA", "file:///C:/a.png"] {
            assert!(is_link(link), "{link}");
        }
        for other in ["", "example.com", "see https://example.com", "https://a.b and more", "total: 5"] {
            assert!(!is_link(other), "{other}");
        }
    }
}
