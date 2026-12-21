//! The crop to the monitor, as the Noctalia plugin and its `crop_stream.py`
//! drew and applied it: a box of the monitor's shape, at first the monitor's
//! own size in the picture's pixels (or, for a smaller picture, the largest
//! that fits), around a centre that `h` `j` `k` `l` move and `+` `-` grow and
//! shrink. The exact pixel rectangle the outline is drawn from is the one cut,
//! and the cut is then scaled to exactly the monitor's size, as ImageMagick's
//! `-crop WxH+X+Y +repage -resize MWxMH!` did.

use image::DynamicImage;
use image::imageops::FilterType;

/// On-screen pixels one key moves the box, or grows it by.
pub const STEP: f64 = 24.0;
/// The narrowest the box can be shrunk to on screen.
pub const LEAST_WIDTH: f64 = 128.0;

/// A size in pixels: the picture's or the monitor's.
pub type Size = (u32, u32);

/// Where the box is: its centre as a share of the picture's width and height,
/// and its size against the default, one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

impl Default for Crop {
    fn default() -> Self {
        Self { x: 0.5, y: 0.5, zoom: 1.0 }
    }
}

/// The pixels to cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// A rectangle on screen, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The shrink that makes the monitor's shape fit in the picture: one when the
/// picture is the monitor's size or larger both ways.
fn fit_scale((image_width, image_height): Size, (monitor_width, monitor_height): Size) -> f64 {
    1f64.min(f64::from(image_width) / f64::from(monitor_width)).min(f64::from(image_height) / f64::from(monitor_height))
}

/// Where the picture sits when fitted into `room`, centred.
pub fn shown_at((image_width, image_height): Size, room: (f64, f64)) -> Area {
    let scale = (room.0 / f64::from(image_width)).min(room.1 / f64::from(image_height));
    let (width, height) = (f64::from(image_width) * scale, f64::from(image_height) * scale);
    Area { x: (room.0 - width) / 2.0, y: (room.1 - height) / 2.0, width, height }
}

impl Crop {
    /// The box's width and height as shares of the picture's.
    pub fn share(&self, image: Size, monitor: Size) -> (f64, f64) {
        let scale = fit_scale(image, monitor) * self.zoom.max(0.0);
        (f64::from(monitor.0) * scale / f64::from(image.0), f64::from(monitor.1) * scale / f64::from(image.1))
    }

    /// Keeps the box inside the picture; one larger than it stays centred.
    pub fn clamp(&mut self, image: Size, monitor: Size) {
        let (width, height) = self.share(image, monitor);
        self.x = self.x.clamp((width / 2.0).min(0.5), (1.0 - width / 2.0).max(0.5));
        self.y = self.y.clamp((height / 2.0).min(0.5), (1.0 - height / 2.0).max(0.5));
    }

    /// The pixels the box covers, rounded as the plugin rounded them.
    pub fn rect(&self, image: Size, monitor: Size) -> Rect {
        let (share_width, share_height) = self.share(image, monitor);
        let round = |value: f64| (value + 0.5).floor();
        let width = round(share_width * f64::from(image.0)).clamp(1.0, f64::from(image.0));
        let height = round(share_height * f64::from(image.1)).clamp(1.0, f64::from(image.1));
        let x = round(self.x * f64::from(image.0) - width / 2.0).clamp(0.0, f64::from(image.0) - width);
        let y = round(self.y * f64::from(image.1) - height / 2.0).clamp(0.0, f64::from(image.1) - height);
        Rect { x: x as u32, y: y as u32, width: width as u32, height: height as u32 }
    }

    /// Moves the box one step of on-screen pixels per `dx` and `dy`, the
    /// picture being shown at `shown`.
    pub fn moved(&mut self, (dx, dy): (f64, f64), shown: Area, image: Size, monitor: Size) {
        if shown.width <= 0.0 || shown.height <= 0.0 {
            return;
        }
        self.x += dx * STEP / shown.width;
        self.y += dy * STEP / shown.height;
        self.clamp(image, monitor);
    }

    /// Grows the box by `steps` steps of on-screen width, or shrinks it, about
    /// its centre; never past the picture or below `LEAST_WIDTH`. Says whether
    /// its size changed.
    pub fn resized(&mut self, steps: i32, shown: Area, image: Size, monitor: Size) -> bool {
        let default_width = f64::from(monitor.0) * fit_scale(image, monitor) / f64::from(image.0) * shown.width;
        if default_width <= 0.0 {
            return false;
        }
        let available = shown.width.min(shown.height * f64::from(monitor.0) / f64::from(monitor.1));
        // Rounding can put the default box a fraction past the picture; it stays reachable.
        let widest = default_width.max(available);
        let narrowest = LEAST_WIDTH.min(widest);
        let current = default_width * self.zoom;
        let wanted = (current + STEP * f64::from(steps)).clamp(narrowest, widest);
        if (wanted - current).abs() < 0.01 {
            return false;
        }
        self.zoom = wanted / default_width;
        self.clamp(image, monitor);
        true
    }

    /// The box on screen, the picture being shown at `shown`.
    pub fn on_screen(&self, shown: Area, image: Size, monitor: Size) -> Area {
        let rect = self.rect(image, monitor);
        let scale = shown.width / f64::from(image.0);
        Area {
            x: shown.x + f64::from(rect.x) * scale,
            y: shown.y + f64::from(rect.y) * scale,
            width: f64::from(rect.width) * scale,
            height: f64::from(rect.height) * scale,
        }
    }
}

/// The cut, scaled to exactly the monitor's size.
pub fn fitted(picture: &DynamicImage, rect: Rect, monitor: Size) -> DynamicImage {
    let cut = picture.crop_imm(rect.x, rect.y, rect.width, rect.height);
    if (cut.width(), cut.height()) == monitor {
        cut
    } else {
        cut.resize_exact(monitor.0, monitor.1, FilterType::Lanczos3)
    }
}

/// The fitted file's name, as the plugin named it: its own for each crop and
/// monitor size, so applying another crop changes the path and Noctalia loads it.
pub fn fitted_name(stem: &str, rect: Rect, monitor: Size, extension: &str) -> String {
    format!("{stem}-fit-{}x{}-{}-{}-{}x{}.{extension}", rect.width, rect.height, rect.x, rect.y, monitor.0, monitor.1)
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};

    use super::*;

    const SCREEN: Size = (2560, 1440);

    #[test]
    fn a_larger_picture_is_cut_at_the_monitors_own_size_in_the_middle() {
        let rect = Crop::default().rect((3840, 2160), SCREEN);
        assert_eq!(rect, Rect { x: 640, y: 360, width: 2560, height: 1440 });
    }

    #[test]
    fn a_smaller_picture_gives_the_largest_box_of_the_monitors_shape() {
        assert_eq!(Crop::default().rect((1920, 1200), SCREEN), Rect { x: 0, y: 60, width: 1920, height: 1080 });
        // Taller than the monitor's shape: the whole width, cut top and bottom.
        assert_eq!(Crop::default().rect((1000, 1000), (5120, 1440)), Rect { x: 0, y: 360, width: 1000, height: 281 });
    }

    #[test]
    fn the_box_never_leaves_the_picture() {
        let mut crop = Crop { x: 0.95, y: 0.02, zoom: 1.0 };
        crop.clamp((3840, 2160), SCREEN);
        assert_eq!(crop.rect((3840, 2160), SCREEN), Rect { x: 1280, y: 0, width: 2560, height: 1440 });
        // A box larger than the picture stays in the middle.
        let mut crop = Crop { x: 0.9, y: 0.1, zoom: 3.0 };
        crop.clamp((1920, 1080), (1920, 1080));
        assert_eq!((crop.x, crop.y), (0.5, 0.5));
        assert_eq!(crop.rect((1920, 1080), (1920, 1080)), Rect { x: 0, y: 0, width: 1920, height: 1080 });
    }

    #[test]
    fn keys_move_the_box_by_steps_of_the_screen() {
        let image = (3840, 2160);
        let shown = shown_at(image, (960.0, 600.0));
        assert_eq!(shown, Area { x: 0.0, y: 30.0, width: 960.0, height: 540.0 });
        let mut crop = Crop::default();
        crop.moved((1.0, 0.0), shown, image, SCREEN);
        // 24 of 960 on screen is 96 of 3840 pixels.
        assert_eq!(crop.rect(image, SCREEN).x, 640 + 96);
        for _ in 0..20 {
            crop.moved((1.0, -1.0), shown, image, SCREEN);
        }
        assert_eq!(crop.rect(image, SCREEN), Rect { x: 1280, y: 0, width: 2560, height: 1440 });
    }

    #[test]
    fn plus_grows_up_to_the_whole_picture_and_minus_shrinks_to_the_least() {
        let image = (3840, 2160);
        let shown = shown_at(image, (960.0, 600.0));
        let mut crop = Crop::default();
        assert!(crop.resized(1, shown, image, SCREEN));
        // The default is 640 wide on screen; one step adds 24.
        assert_eq!(crop.rect(image, SCREEN).width, ((640.0 + 24.0) * 4.0) as u32);
        while crop.resized(1, shown, image, SCREEN) {}
        assert_eq!(crop.rect(image, SCREEN), Rect { x: 0, y: 0, width: 3840, height: 2160 });
        while crop.resized(-1, shown, image, SCREEN) {}
        assert_eq!(crop.rect(image, SCREEN).width, 512);
        let on_screen = crop.on_screen(shown, image, SCREEN);
        assert!((on_screen.width - LEAST_WIDTH).abs() < 0.01, "{on_screen:?}");
    }

    #[test]
    fn the_cut_is_scaled_to_exactly_the_monitor() {
        let mut picture = RgbImage::from_pixel(40, 30, Rgb([0, 0, 255]));
        for x in 10..30 {
            for y in 0..30 {
                picture.put_pixel(x, y, Rgb([255, 0, 0]));
            }
        }
        let picture = DynamicImage::ImageRgb8(picture);
        let rect = Rect { x: 10, y: 5, width: 20, height: 10 };
        let fitted = fitted(&picture, rect, (64, 32)).to_rgb8();
        assert_eq!(fitted.dimensions(), (64, 32));
        assert!(fitted.pixels().all(|pixel| pixel[0] > 200 && pixel[2] < 60), "only the red middle is kept");
        let same = super::fitted(&picture, Rect { x: 0, y: 0, width: 40, height: 30 }, (40, 30));
        assert_eq!(same.to_rgb8(), picture.to_rgb8());
    }

    #[test]
    fn a_fitted_file_is_named_after_its_crop_and_monitor() {
        let rect = Rect { x: 640, y: 360, width: 2560, height: 1440 };
        assert_eq!(
            fitted_name("wallhaven-94x38z", rect, SCREEN, "jpg"),
            "wallhaven-94x38z-fit-2560x1440-640-360-2560x1440.jpg"
        );
    }
}
