//! Turning interleaved 8-bit samples into planar normalized floats.
//!
//! Both preprocessing stages need the same three things — which
//! `fast_image_resize` pixel type a `DynamicImage` is, which source channel
//! feeds each model channel, and the per-channel affine transform
//! `(raw * scale - mean) / std` — so they live here once rather than twice.
//!
//! The transform is folded into three 256-entry lookup tables, rebuilt only
//! when the normalization constants change. Two savings fall out of that:
//!
//! - The inner loop is a table read and a store, with no per-pixel arithmetic.
//! - Two model channels that read the same source channel *through the same
//!   table* produce byte-identical planes, so the second one is a memcpy. That
//!   is the recognizer's whole production path: grayscale crops through
//!   PP-OCR's `mean = std = [0.5; 3]`, which is one LUT pass instead of three.

use fast_image_resize::PixelType;
use image::DynamicImage;

use crate::error::{EngineError, EngineResult};
use crate::manifest::ChannelOrder;

/// Which `fast_image_resize` pixel type a source image resizes as.
///
/// Grayscale is kept as one channel rather than converted up front: `gr-ocr`'s
/// preprocessing emits `Luma8`, and expanding to RGB before the resize would
/// allocate and then resize three identical planes.
///
/// # Errors
/// Returns [`EngineError::Image`] if the image is not an 8-bit format.
pub fn source_pixel_type(img: &DynamicImage) -> EngineResult<PixelType> {
    match img {
        DynamicImage::ImageLuma8(_) => Ok(PixelType::U8),
        DynamicImage::ImageLumaA8(_) => Ok(PixelType::U8x2),
        DynamicImage::ImageRgb8(_) => Ok(PixelType::U8x3),
        DynamicImage::ImageRgba8(_) => Ok(PixelType::U8x4),
        other => Err(EngineError::Image(format!(
            "unsupported pixel format {:?}; the OCR pipeline only produces 8-bit images",
            other.color()
        ))),
    }
}

/// Samples per pixel for a pixel type this crate can hand to a resizer.
#[must_use]
pub fn channels_of(pixel_type: PixelType) -> usize {
    match pixel_type {
        PixelType::U8 => 1,
        PixelType::U8x2 => 2,
        PixelType::U8x3 => 3,
        _ => 4,
    }
}

/// Which source channel feeds each model channel. A source with fewer than
/// three channels feeds all three from its first; RGB sources are reordered to
/// the model's expectation.
fn channel_pick(src_channels: usize, order: ChannelOrder) -> [usize; 3] {
    if src_channels < 3 {
        [0, 0, 0]
    } else {
        match order {
            ChannelOrder::Rgb => [0, 1, 2],
            ChannelOrder::Bgr => [2, 1, 0],
        }
    }
}

/// Cached normalization tables. Reused across frames; rebuilt only when the
/// spec's constants change, which in production is never.
#[derive(Debug)]
pub struct Normalizer {
    luts: [[f32; 256]; 3],
    /// `(scale, mean, std)` the tables were built from.
    key: Option<(f32, [f32; 3], [f32; 3])>,
}

impl Default for Normalizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Normalizer {
    /// Creates the scratch. The tables are built on first use.
    #[must_use]
    pub fn new() -> Self {
        Self {
            luts: [[0.0; 256]; 3],
            key: None,
        }
    }

    fn tables(&mut self, scale: f32, mean: [f32; 3], std: [f32; 3]) {
        if self.key == Some((scale, mean, std)) {
            return;
        }
        for c in 0..3 {
            let a = scale / std[c];
            let b = -mean[c] / std[c];
            for (raw, slot) in self.luts[c].iter_mut().enumerate() {
                *slot = raw as f32 * a + b;
            }
        }
        self.key = Some((scale, mean, std));
    }

    /// Writes `src` into `out` as three planar normalized channels.
    ///
    /// `src` is `height` rows of `width` interleaved pixels, `src_channels`
    /// samples each. In `out`, model channel `c` starts at `c * plane_stride`
    /// and each of its rows starts `row_stride` floats after the last — so a
    /// caller writing a narrow crop into a wider padded buffer passes the crop's
    /// width and the buffer's stride, and the padding it pre-zeroed is left
    /// untouched.
    ///
    /// # Panics
    /// Panics if `out` is shorter than `2 * plane_stride + (height - 1) *
    /// row_stride + width`, or `src` shorter than `width * height *
    /// src_channels`. Both are checked by the callers against a tensor shape.
    #[allow(clippy::too_many_arguments)]
    pub fn write_planes(
        &mut self,
        src: &[u8],
        src_channels: usize,
        width: usize,
        height: usize,
        order: ChannelOrder,
        scale: f32,
        mean: [f32; 3],
        std: [f32; 3],
        out: &mut [f32],
        row_stride: usize,
        plane_stride: usize,
    ) {
        self.tables(scale, mean, std);
        let pick = channel_pick(src_channels, order);

        for c in 0..3 {
            // A plane that reads the same source channel through the same table
            // as an earlier one is byte-identical to it, so copy rather than
            // re-run the lookup. This is the grayscale recognition path.
            if let Some(prev) =
                (0..c).find(|p| pick[*p] == pick[c] && self.luts[*p] == self.luts[c])
            {
                copy_plane(
                    out,
                    prev * plane_stride,
                    c * plane_stride,
                    width,
                    height,
                    row_stride,
                );
                continue;
            }

            let lut = &self.luts[c];
            let src_channel = pick[c];
            for y in 0..height {
                let src_row = &src[y * width * src_channels..][..width * src_channels];
                let dst_row = &mut out[c * plane_stride + y * row_stride..][..width];
                if src_channels == 1 {
                    // The production path: bounds-check-free over both slices.
                    for (slot, raw) in dst_row.iter_mut().zip(src_row) {
                        *slot = lut[*raw as usize];
                    }
                } else {
                    for (slot, px) in dst_row.iter_mut().zip(src_row.chunks_exact(src_channels)) {
                        *slot = lut[px[src_channel] as usize];
                    }
                }
            }
        }
    }
}

/// Duplicates one already-written plane into another slot of the same buffer.
fn copy_plane(
    out: &mut [f32],
    from: usize,
    to: usize,
    width: usize,
    height: usize,
    row_stride: usize,
) {
    if row_stride == width {
        // Contiguous: one memmove for the whole plane.
        out.copy_within(from..from + width * height, to);
        return;
    }
    for y in 0..height {
        let start = from + y * row_stride;
        out.copy_within(start..start + width, to + y * row_stride);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(raw: f32, scale: f32, mean: f32, std: f32) -> f32 {
        (raw * scale - mean) / std
    }

    #[test]
    fn a_grayscale_source_feeds_all_three_model_channels() {
        let src = [128_u8; 4];
        let mut out = vec![0.0_f32; 12];
        Normalizer::new().write_planes(
            &src,
            1,
            2,
            2,
            ChannelOrder::Bgr,
            1.0 / 255.0,
            [0.485, 0.456, 0.406],
            [0.229, 0.224, 0.225],
            &mut out,
            2,
            4,
        );
        for c in 0..3 {
            let expect = norm(
                128.0,
                1.0 / 255.0,
                [0.485, 0.456, 0.406][c],
                [0.229, 0.224, 0.225][c],
            );
            assert!(
                (out[c * 4] - expect).abs() < 1e-5,
                "channel {c}: {}",
                out[c * 4]
            );
        }
    }

    #[test]
    fn identical_tables_over_one_source_channel_produce_identical_planes() {
        // PP-OCR recognition constants: every plane is the same, so two of the
        // three are memcpys. The output must be indistinguishable either way.
        let src = [0_u8, 64, 200, 255];
        let mut out = vec![0.0_f32; 12];
        Normalizer::new().write_planes(
            &src,
            1,
            4,
            1,
            ChannelOrder::Bgr,
            1.0 / 255.0,
            [0.5; 3],
            [0.5; 3],
            &mut out,
            4,
            4,
        );
        assert_eq!(&out[0..4], &out[4..8]);
        assert_eq!(&out[0..4], &out[8..12]);
        assert!((out[3] - 1.0).abs() < 1e-5, "255 normalizes to 1.0");
        assert!((out[0] + 1.0).abs() < 1e-5, "0 normalizes to -1.0");
    }

    #[test]
    fn bgr_order_swaps_the_outer_channels() {
        // One red pixel, RGB interleaved.
        let src = [255_u8, 0, 0];
        let mut out = vec![0.0_f32; 3];
        Normalizer::new().write_planes(
            &src,
            3,
            1,
            1,
            ChannelOrder::Bgr,
            1.0 / 255.0,
            [0.0; 3],
            [1.0; 3],
            &mut out,
            1,
            1,
        );
        assert_eq!(out[0], 0.0, "model channel 0 reads source blue");
        assert_eq!(out[2], 1.0, "model channel 2 reads source red");
    }

    #[test]
    fn a_narrow_crop_leaves_the_padded_tail_untouched() {
        let src = [255_u8; 2];
        // Two rows of stride 4, three planes: only the first two columns written.
        let mut out = vec![7.0_f32; 24];
        Normalizer::new().write_planes(
            &src,
            1,
            2,
            1,
            ChannelOrder::Bgr,
            1.0 / 255.0,
            [0.5; 3],
            [0.5; 3],
            &mut out,
            4,
            8,
        );
        assert!((out[0] - 1.0).abs() < 1e-5);
        assert_eq!(out[2], 7.0, "padding past the crop width is not written");
        assert_eq!(out[8 + 2], 7.0, "and the same holds for a copied plane");
    }

    #[test]
    fn the_tables_are_rebuilt_only_when_the_constants_change() {
        let mut n = Normalizer::new();
        let src = [1_u8];
        let mut out = vec![0.0_f32; 3];
        n.write_planes(
            &src,
            1,
            1,
            1,
            ChannelOrder::Bgr,
            1.0,
            [0.0; 3],
            [1.0; 3],
            &mut out,
            1,
            1,
        );
        let first = n.key;
        n.write_planes(
            &src,
            1,
            1,
            1,
            ChannelOrder::Bgr,
            1.0,
            [0.0; 3],
            [1.0; 3],
            &mut out,
            1,
            1,
        );
        assert_eq!(n.key, first, "constants unchanged, cache should hold");
        n.write_planes(
            &src,
            1,
            1,
            1,
            ChannelOrder::Bgr,
            2.0,
            [0.0; 3],
            [1.0; 3],
            &mut out,
            1,
            1,
        );
        assert_ne!(n.key, first, "a changed scale must rebuild");
    }

    #[test]
    fn unsupported_pixel_formats_are_reported() {
        let img = DynamicImage::ImageRgb32F(image::Rgb32FImage::new(1, 1));
        assert!(matches!(
            source_pixel_type(&img),
            Err(EngineError::Image(_))
        ));
    }
}
