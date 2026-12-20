//! Turning a picture file into pixels the window can show. Photos are turned
//! the way the camera says they were held, and a picture larger than the
//! graphics card takes is shrunk to fit it; the status line still gives the
//! picture's own size.

use std::path::Path;

use eframe::egui::ColorImage;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageReader};

/// A decoded picture.
#[derive(Debug)]
pub struct Picture {
    /// The picture's own size in pixels, turned upright.
    pub size: [usize; 2],
    /// Its pixels, shrunk if the picture is larger than the window can draw.
    pub image: ColorImage,
}

/// Decodes `path`, shrinking it to at most `largest` pixels a side.
pub fn decode(path: &Path, largest: usize) -> Result<Picture, String> {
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
    Ok(Picture { size, image })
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

    #[test]
    fn a_broken_file_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("broken.png");
        std::fs::write(&path, b"not a picture").unwrap();
        assert!(!decode(&path, 4096).unwrap_err().is_empty());
        assert!(decode(&folder.path().join("missing.png"), 4096).is_err());
    }
}
