use image::{DynamicImage, RgbaImage};

/// Calls `f` with the image's RGBA bytes, borrowing them when the frame is
/// already `ImageRgba8` (the common case for captured frames) and converting
/// only other pixel formats.
pub(super) fn with_rgba<T>(img: &DynamicImage, f: impl FnOnce(&RgbaImage) -> T) -> T {
    match img {
        DynamicImage::ImageRgba8(rgba) => f(rgba),
        other => f(&other.to_rgba8()),
    }
}
