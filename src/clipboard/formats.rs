//! Converts between the clipboard's raw formats and plain Rust values. Pure
//! byte work with no system calls, so every branch can be tested.

use std::io::Cursor;
use std::path::PathBuf;

use anyhow::{Context, Result, bail, ensure};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, RgbaImage};

/// A BMP file is a 14-byte file header followed by exactly what the clipboard
/// calls a DIB.
const BMP_FILE_HEADER_SIZE: usize = 14;
const INFO_HEADER_SIZE: u32 = 40;
const BI_BITFIELDS: u32 = 3;
const BI_ALPHABITFIELDS: u32 = 6;
/// `DROPFILES`: offset of the file list, a point, and two flags.
const DROPFILES_SIZE: usize = 20;
const DROPFILES_WIDE_FLAG_OFFSET: usize = 16;

pub fn decode_png(png: &[u8]) -> Result<RgbaImage> {
    let image = image::load_from_memory_with_format(png, ImageFormat::Png)?;
    Ok(image.to_rgba8())
}

pub fn encode_png(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png)?;
    Ok(png.into_inner())
}

/// Reads a `CF_DIB` block by putting the BMP file header back in front of it.
pub fn dib_to_image(dib: &[u8]) -> Result<RgbaImage> {
    let pixels_at = BMP_FILE_HEADER_SIZE + pixel_offset(dib)?;
    let mut bmp = Vec::with_capacity(BMP_FILE_HEADER_SIZE + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&((BMP_FILE_HEADER_SIZE + dib.len()) as u32).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&(pixels_at as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    let image = image::load_from_memory_with_format(&bmp, ImageFormat::Bmp)?;
    Ok(image.to_rgba8())
}

/// Where the pixels start inside a DIB: after the header, the colour masks a
/// 40-byte header keeps outside itself, and the palette.
fn pixel_offset(dib: &[u8]) -> Result<usize> {
    ensure!(dib.len() >= INFO_HEADER_SIZE as usize, "bitmap header is cut short");
    let header_size = u32_at(dib, 0);
    let bits_per_pixel = u32::from(u16::from_le_bytes([dib[14], dib[15]]));
    let (compression, colours_used) = (u32_at(dib, 16), u32_at(dib, 32));
    let masks = match (header_size, compression) {
        (INFO_HEADER_SIZE, BI_BITFIELDS) => 12,
        (INFO_HEADER_SIZE, BI_ALPHABITFIELDS) => 16,
        _ => 0,
    };
    let palette_entries = match (colours_used, bits_per_pixel) {
        (0, 1..=8) => 1 << bits_per_pixel,
        (used, _) => used,
    };
    let offset = u64::from(header_size) + masks + u64::from(palette_entries) * 4;
    ensure!(offset <= dib.len() as u64, "bitmap header points past its data");
    Ok(offset as usize)
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]])
}

/// Writes a `CF_DIB` block. It is a plain 24-bit bitmap, the one layout every
/// program reads, so transparency is flattened onto white.
pub fn image_to_dib(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut bmp = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(flatten_onto_white(image)).write_to(&mut bmp, ImageFormat::Bmp)?;
    let mut dib = bmp.into_inner();
    ensure!(dib.len() > BMP_FILE_HEADER_SIZE, "encoded bitmap is empty");
    dib.drain(..BMP_FILE_HEADER_SIZE);
    Ok(dib)
}

fn flatten_onto_white(image: &RgbaImage) -> RgbImage {
    RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let [red, green, blue, alpha] = image.get_pixel(x, y).0;
        let over_white = |channel: u8| {
            let (channel, alpha) = (u32::from(channel), u32::from(alpha));
            ((channel * alpha + 255 * (255 - alpha) + 127) / 255) as u8
        };
        Rgb([over_white(red), over_white(green), over_white(blue)])
    })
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

/// Builds the `CF_HDROP` block Explorer puts on the clipboard for copied
/// files: a `DROPFILES` header, then each path ending in NUL, then one more.
pub fn encode_file_list(paths: &[PathBuf]) -> Vec<u8> {
    let mut block = vec![0u8; DROPFILES_SIZE];
    block[..4].copy_from_slice(&(DROPFILES_SIZE as u32).to_le_bytes());
    block[DROPFILES_WIDE_FLAG_OFFSET] = 1;
    for path in paths {
        push_wide(&mut block, &path.to_string_lossy());
    }
    block.extend_from_slice(&[0, 0]);
    block
}

fn push_wide(block: &mut Vec<u8>, text: &str) {
    for unit in text.encode_utf16().chain([0]) {
        block.extend_from_slice(&unit.to_le_bytes());
    }
}

/// Reads the paths out of a `CF_HDROP` block, in either of its encodings.
pub fn decode_file_list(block: &[u8]) -> Result<Vec<PathBuf>> {
    ensure!(block.len() >= DROPFILES_SIZE, "file list header is cut short");
    let list = block.get(u32_at(block, 0) as usize..).context("file list starts past its end")?;
    let is_wide = u32_at(block, DROPFILES_WIDE_FLAG_OFFSET) != 0;
    let names = if is_wide { wide_strings(list) } else { narrow_strings(list) };
    if names.is_empty() {
        bail!("file list is empty");
    }
    Ok(names.into_iter().map(PathBuf::from).collect())
}

/// NUL-separated UTF-16 strings, ending at the first empty one.
fn wide_strings(bytes: &[u8]) -> Vec<String> {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
    units.split(|unit| *unit == 0).take_while(|name| !name.is_empty()).map(String::from_utf16_lossy).collect()
}

fn narrow_strings(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|byte| *byte == 0)
        .take_while(|name| !name.is_empty())
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .collect()
}

/// Reads `CF_UNICODETEXT`: UTF-16 up to the first NUL.
pub fn decode_text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Whether the text is nothing but one web, file or data address.
pub fn is_link(text: &str) -> bool {
    let text = text.trim();
    let schemes = ["http://", "https://", "file:", "data:"];
    let has_scheme = schemes.iter().any(|scheme| text.to_lowercase().starts_with(scheme));
    has_scheme && !text.contains(char::is_whitespace)
}

pub fn encode_text(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity((text.len() + 1) * 2);
    push_wide(&mut bytes, text);
    bytes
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
    fn dib_round_trips_an_opaque_image() {
        let image = gradient(5, 3);
        let dib = image_to_dib(&image).unwrap();
        assert_eq!(u32_at(&dib, 0), INFO_HEADER_SIZE);
        assert_eq!(dib_to_image(&dib).unwrap(), image);
    }

    #[test]
    fn dib_flattens_transparency_onto_white() {
        let mut image = gradient(2, 1);
        image.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
        image.put_pixel(1, 0, Rgba([0, 0, 0, 128]));
        let flattened = dib_to_image(&image_to_dib(&image).unwrap()).unwrap();
        assert_eq!(flattened.get_pixel(0, 0).0, [255, 255, 255, 255]);
        assert_eq!(flattened.get_pixel(1, 0).0, [127, 127, 127, 255]);
    }

    /// A 2x1 32-bit DIB with colour masks after a 40-byte header, as the
    /// system hands out for screenshots.
    fn bitfields_dib() -> Vec<u8> {
        let mut dib = Vec::new();
        dib.extend_from_slice(&INFO_HEADER_SIZE.to_le_bytes());
        dib.extend_from_slice(&2i32.to_le_bytes());
        dib.extend_from_slice(&1i32.to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&BI_BITFIELDS.to_le_bytes());
        dib.extend_from_slice(&[0; 20]);
        for mask in [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff] {
            dib.extend_from_slice(&mask.to_le_bytes());
        }
        dib.extend_from_slice(&[10, 20, 30, 0, 40, 50, 60, 0]);
        dib
    }

    #[test]
    fn dib_with_colour_masks_is_read() {
        let dib = bitfields_dib();
        assert_eq!(pixel_offset(&dib).unwrap(), 52);
        let image = dib_to_image(&dib).unwrap();
        assert_eq!(image.dimensions(), (2, 1));
        assert_eq!(image.get_pixel(0, 0).0, [30, 20, 10, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [60, 50, 40, 255]);
    }

    #[test]
    fn palette_size_is_counted_for_indexed_bitmaps() {
        let mut dib = vec![0u8; 40 + 256 * 4 + 4];
        dib[..4].copy_from_slice(&INFO_HEADER_SIZE.to_le_bytes());
        dib[14] = 8;
        assert_eq!(pixel_offset(&dib).unwrap(), 40 + 256 * 4);
        dib[32..36].copy_from_slice(&16u32.to_le_bytes());
        assert_eq!(pixel_offset(&dib).unwrap(), 40 + 16 * 4);
    }

    #[test]
    fn damaged_bitmaps_are_errors_not_panics() {
        assert!(dib_to_image(&[]).is_err());
        assert!(dib_to_image(&[0; 39]).is_err());
        assert!(dib_to_image(&[0xff; 64]).is_err());
        let mut truncated = bitfields_dib();
        truncated.truncate(45);
        assert!(dib_to_image(&truncated).is_err());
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
    fn file_list_round_trips_with_spaces_and_unicode() {
        let paths = vec![
            PathBuf::from(r"D:\Docs\Annual report 2026.pdf"),
            PathBuf::from(r"D:\Docs\Résumé — final.docx"),
            PathBuf::from(r"C:\日本語\写真.png"),
        ];
        let block = encode_file_list(&paths);
        assert_eq!(u32_at(&block, 0), DROPFILES_SIZE as u32);
        assert_eq!(&block[block.len() - 4..], [0, 0, 0, 0]);
        assert_eq!(decode_file_list(&block).unwrap(), paths);
    }

    #[test]
    fn narrow_file_lists_are_read_too() {
        let mut block = vec![0u8; DROPFILES_SIZE];
        block[0] = DROPFILES_SIZE as u8;
        block.extend_from_slice(b"C:\\a.txt\0C:\\b.txt\0\0");
        let expected = vec![PathBuf::from(r"C:\a.txt"), PathBuf::from(r"C:\b.txt")];
        assert_eq!(decode_file_list(&block).unwrap(), expected);
    }

    #[test]
    fn damaged_file_lists_are_errors_not_panics() {
        assert!(decode_file_list(&[]).is_err());
        assert!(decode_file_list(&[0; 19]).is_err());
        assert!(decode_file_list(&encode_file_list(&[])).is_err());
        let mut past_end = encode_file_list(&[PathBuf::from("a")]);
        past_end[..4].copy_from_slice(&9999u32.to_le_bytes());
        assert!(decode_file_list(&past_end).is_err());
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

    #[test]
    fn text_round_trips_and_stops_at_the_first_nul() {
        for text in ["", "hello", "naïve — 日本語 🎉", "line one\r\nline two"] {
            assert_eq!(decode_text(&encode_text(text)), text);
        }
        let mut with_tail = encode_text("keep");
        with_tail.extend_from_slice(&encode_text("drop"));
        assert_eq!(decode_text(&with_tail), "keep");
        assert_eq!(decode_text(&[0x41]), "");
    }
}
