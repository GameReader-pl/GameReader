//! Cutting a detected quad out of the source frame.
//!
//! Detection always re-fits a minimum-area *rectangle*, so a detected quad is a
//! true rectangle that may be rotated — never an arbitrary trapezoid. That means
//! an affine inverse map is exact and the 8-parameter homography PaddleOCR's
//! `get_rotate_crop_image` solves is unnecessary.
//!
//! Axis-aligned quads (which is every subtitle in practice) take a straight
//! rectangle copy instead of a resample, so the common path really is one
//! memcpy per row — see `copy_rect`, and the note there on why
//! `DynamicImage::crop_imm` is not it.

use image::{DynamicImage, GenericImageView, ImageBuffer, Pixel};

use crate::boxes::Quad;
use crate::error::{EngineError, EngineResult};

/// Rotation below this (in radians, ~0.6 degrees) is treated as axis-aligned.
/// Resampling at that angle changes nothing a recognizer can see, and the copy
/// path is several times cheaper.
const AXIS_ALIGNED_EPSILON: f32 = 0.01;

/// Cuts `quad` out of `src`, de-rotating it if needed.
///
/// The crop **preserves the source's pixel format** for every 8-bit type
/// (`Luma8`, `LumaA8`, `Rgb8`, `Rgba8`); anything else is converted to `Rgb8`.
/// Preserving rather than normalizing matters: capture hands us `Rgba8` and
/// `rec_preprocess` reads it natively, so converting here would allocate a
/// second image per line for nothing.
///
/// # Errors
/// Returns [`EngineError::Image`] if the quad degenerates to less than one
/// pixel.
pub fn extract(src: &DynamicImage, quad: &Quad) -> EngineResult<DynamicImage> {
    let [tl, tr, br, bl] = quad.points;
    let width = length(tl, tr).max(length(bl, br));
    let height = length(tl, bl).max(length(tr, br));
    let out_w = width.round().max(1.0) as u32;
    let out_h = height.round().max(1.0) as u32;
    if out_w == 0 || out_h == 0 {
        return Err(EngineError::Image(format!(
            "degenerate crop {out_w}x{out_h}"
        )));
    }

    let angle = (tr.1 - tl.1).atan2(tr.0 - tl.0);
    if angle.abs() < AXIS_ALIGNED_EPSILON {
        return Ok(axis_aligned(src, quad, out_w, out_h));
    }

    // u runs along the top edge, v down the left edge; both normalized to one
    // output pixel.
    let u = ((tr.0 - tl.0) / width, (tr.1 - tl.1) / width);
    let v = ((bl.0 - tl.0) / height, (bl.1 - tl.1) / height);

    Ok(match src {
        DynamicImage::ImageLuma8(img) => {
            DynamicImage::ImageLuma8(resample(img, tl, u, v, out_w, out_h))
        }
        DynamicImage::ImageLumaA8(img) => {
            DynamicImage::ImageLumaA8(resample(img, tl, u, v, out_w, out_h))
        }
        DynamicImage::ImageRgb8(img) => {
            DynamicImage::ImageRgb8(resample(img, tl, u, v, out_w, out_h))
        }
        DynamicImage::ImageRgba8(img) => {
            DynamicImage::ImageRgba8(resample(img, tl, u, v, out_w, out_h))
        }
        other => DynamicImage::ImageRgb8(resample(&other.to_rgb8(), tl, u, v, out_w, out_h)),
    })
}

/// Bilinear inverse-mapped resample, generic over any 8-bit pixel format so all
/// four `DynamicImage` variants share one implementation.
fn resample<P>(
    src: &ImageBuffer<P, Vec<u8>>,
    origin: (f32, f32),
    u: (f32, f32),
    v: (f32, f32),
    out_w: u32,
    out_h: u32,
) -> ImageBuffer<P, Vec<u8>>
where
    P: Pixel<Subpixel = u8> + 'static,
{
    let (src_w, src_h) = src.dimensions();
    let channels = P::CHANNEL_COUNT as usize;
    let mut out = ImageBuffer::new(out_w, out_h);

    for y in 0..out_h {
        for x in 0..out_w {
            let (sx, sy) = map(origin, u, v, x, y);
            let (points, weights) = bilinear(src_w, src_h, sx, sy);

            let mut acc = [0.0_f32; 4];
            for (point, weight) in points.iter().zip(weights.iter()) {
                let px = src.get_pixel(point.0, point.1).channels();
                for (c, slot) in acc.iter_mut().enumerate().take(channels) {
                    *slot += f32::from(px[c]) * weight;
                }
            }

            let mut sample = [0_u8; 4];
            for c in 0..channels {
                sample[c] = acc[c].round().clamp(0.0, 255.0) as u8;
            }
            out.put_pixel(x, y, *P::from_slice(&sample[..channels]));
        }
    }
    out
}

fn axis_aligned(src: &DynamicImage, quad: &Quad, out_w: u32, out_h: u32) -> DynamicImage {
    let (src_w, src_h) = src.dimensions();
    let [left, top, _, _] = quad.bounds();
    let x = (left.round().max(0.0) as u32).min(src_w.saturating_sub(1));
    let y = (top.round().max(0.0) as u32).min(src_h.saturating_sub(1));
    let w = out_w.min(src_w - x).max(1);
    let h = out_h.min(src_h - y).max(1);

    // Deliberately not `DynamicImage::crop_imm`. That goes through
    // `SubImage::to_image`, which is a nested `get_pixel`/`put_pixel` loop —
    // two bounds checks and a pixel copy per sample, ~19k of them for a typical
    // subtitle line, on every frame. The rows are contiguous in both buffers, so
    // this is a memcpy per row instead.
    match src {
        DynamicImage::ImageLuma8(img) => DynamicImage::ImageLuma8(copy_rect(img, x, y, w, h)),
        DynamicImage::ImageLumaA8(img) => DynamicImage::ImageLumaA8(copy_rect(img, x, y, w, h)),
        DynamicImage::ImageRgb8(img) => DynamicImage::ImageRgb8(copy_rect(img, x, y, w, h)),
        DynamicImage::ImageRgba8(img) => DynamicImage::ImageRgba8(copy_rect(img, x, y, w, h)),
        // Not an 8-bit format, so `extract` would have rejected it upstream;
        // fall back rather than duplicate the conversion here.
        other => other.crop_imm(x, y, w, h),
    }
}

/// Copies an axis-aligned rectangle out of a packed 8-bit image, one row at a
/// time. `x + w` and `y + h` must be within the source.
fn copy_rect<P>(
    src: &ImageBuffer<P, Vec<u8>>,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
) -> ImageBuffer<P, Vec<u8>>
where
    P: Pixel<Subpixel = u8> + 'static,
{
    let channels = P::CHANNEL_COUNT as usize;
    let src_stride = src.width() as usize * channels;
    let row = w as usize * channels;
    let source = src.as_raw();

    let mut out = vec![0_u8; row * h as usize];
    for (line, dst_row) in out.chunks_exact_mut(row).enumerate() {
        let start = (y as usize + line) * src_stride + x as usize * channels;
        dst_row.copy_from_slice(&source[start..start + row]);
    }
    ImageBuffer::from_raw(w, h, out).expect("buffer is exactly w * h * channels bytes")
}

fn map(origin: (f32, f32), u: (f32, f32), v: (f32, f32), x: u32, y: u32) -> (f32, f32) {
    // Sample at pixel centres so the crop is not biased half a pixel up-left.
    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
    (
        origin.0 + u.0 * fx + v.0 * fy,
        origin.1 + u.1 * fx + v.1 * fy,
    )
}

fn length(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// Bilinear weights and the four clamped neighbour coordinates.
fn bilinear(w: u32, h: u32, sx: f32, sy: f32) -> ([(u32, u32); 4], [f32; 4]) {
    let x = (sx - 0.5).clamp(0.0, (w - 1) as f32);
    let y = (sy - 0.5).clamp(0.0, (h - 1) as f32);
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;
    (
        [(x0, y0), (x1, y0), (x0, y1), (x1, y1)],
        [
            (1.0 - tx) * (1.0 - ty),
            tx * (1.0 - ty),
            (1.0 - tx) * ty,
            tx * ty,
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma};

    /// A gradient so a wrong crop offset is visible in the pixel values.
    fn gradient(w: u32, h: u32) -> DynamicImage {
        let mut img = GrayImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                img.put_pixel(x, y, Luma([((x + y * w) % 251) as u8]));
            }
        }
        DynamicImage::ImageLuma8(img)
    }

    #[test]
    fn an_axis_aligned_quad_copies_the_exact_region() {
        let src = gradient(40, 20);
        let quad = Quad::new([(5.0, 4.0), (15.0, 4.0), (15.0, 10.0), (5.0, 10.0)]);
        let out = extract(&src, &quad).expect("crops");
        assert_eq!(out.dimensions(), (10, 6));
        // Top-left of the crop must be the source pixel at (5, 4).
        let expected = src.to_luma8().get_pixel(5, 4).0[0];
        assert_eq!(out.to_luma8().get_pixel(0, 0).0[0], expected);
    }

    #[test]
    fn the_row_copy_matches_what_crop_imm_would_have_produced() {
        // `copy_rect` replaced `DynamicImage::crop_imm` for speed, so pin it
        // against the thing it replaced rather than against hand-written
        // expectations.
        let colour = DynamicImage::ImageRgba8(image::RgbaImage::from_fn(37, 23, |x, y| {
            image::Rgba([x as u8, y as u8, (x * y) as u8, 255])
        }));
        for src in [gradient(37, 23), colour] {
            for (x, y, w, h) in [
                (0, 0, 37, 23),
                (5, 4, 10, 6),
                (30, 20, 7, 3),
                (36, 22, 1, 1),
            ] {
                let quad = Quad::new([
                    (x as f32, y as f32),
                    ((x + w) as f32, y as f32),
                    ((x + w) as f32, (y + h) as f32),
                    (x as f32, (y + h) as f32),
                ]);
                let fast = extract(&src, &quad).expect("crops");
                let (fw, fh) = fast.dimensions();
                let reference = src.crop_imm(x, y, fw, fh);
                assert_eq!(fast.dimensions(), reference.dimensions(), "{x},{y} {w}x{h}");
                assert_eq!(
                    fast.as_bytes(),
                    reference.as_bytes(),
                    "pixels differ at {x},{y} {w}x{h}"
                );
            }
        }
    }

    #[test]
    fn crops_are_clamped_to_the_source_bounds() {
        let src = gradient(20, 10);
        let quad = Quad::new([(15.0, 5.0), (30.0, 5.0), (30.0, 20.0), (15.0, 20.0)]);
        let out = extract(&src, &quad).expect("crops");
        let (w, h) = out.dimensions();
        assert!(w <= 5 && h <= 5, "got {w}x{h}");
        assert!(w >= 1 && h >= 1);
    }

    #[test]
    fn a_grayscale_source_stays_grayscale() {
        let src = gradient(32, 16);
        let quad = Quad::new([(0.0, 0.0), (10.0, 0.0), (10.0, 8.0), (0.0, 8.0)]);
        let out = extract(&src, &quad).expect("crops");
        assert!(matches!(out, DynamicImage::ImageLuma8(_)));
    }

    #[test]
    fn a_colour_source_keeps_its_pixel_format() {
        // Capture hands us Rgba8; converting here would allocate per line for
        // nothing, since rec_preprocess reads four channels natively.
        let src = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            32,
            16,
            image::Rgba([10, 20, 30, 255]),
        ));
        let quad = Quad::new([(0.0, 0.0), (10.0, 0.0), (10.0, 8.0), (0.0, 8.0)]);
        let out = extract(&src, &quad).expect("crops");
        assert!(matches!(out, DynamicImage::ImageRgba8(_)));
        assert_eq!(out.to_rgb8().get_pixel(0, 0).0, [10, 20, 30]);
    }

    #[test]
    fn a_rotated_colour_crop_also_keeps_its_pixel_format() {
        let src = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            64,
            64,
            image::Rgba([10, 20, 30, 255]),
        ));
        // Deliberately off-axis so the resample path runs.
        let quad = Quad::new([(5.0, 5.0), (45.0, 9.0), (44.0, 21.0), (4.0, 17.0)]);
        let out = extract(&src, &quad).expect("crops");
        assert!(matches!(out, DynamicImage::ImageRgba8(_)));
    }

    #[test]
    fn a_rotated_quad_is_de_rotated_to_its_own_extent() {
        // A 20x8 rectangle rotated 30 degrees about (30, 20).
        let src = DynamicImage::ImageLuma8(GrayImage::from_pixel(64, 48, Luma([200])));
        let (cx, cy) = (30.0_f32, 20.0_f32);
        let angle = std::f32::consts::FRAC_PI_6;
        let (sin, cos) = angle.sin_cos();
        let corner = |dx: f32, dy: f32| (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
        let quad = Quad::new([
            corner(-10.0, -4.0),
            corner(10.0, -4.0),
            corner(10.0, 4.0),
            corner(-10.0, 4.0),
        ]);
        let out = extract(&src, &quad).expect("crops");
        let (w, h) = out.dimensions();
        assert!((w as i32 - 20).abs() <= 1, "width {w}");
        assert!((h as i32 - 8).abs() <= 1, "height {h}");
        // A uniform source must stay uniform through the resample.
        assert_eq!(out.to_luma8().get_pixel(w / 2, h / 2).0[0], 200);
    }

    #[test]
    fn a_rotated_crop_recovers_the_content_it_was_cut_from() {
        // Paint a bright band, rotate a quad onto it, and check the crop is bright.
        let mut img = GrayImage::from_pixel(64, 64, Luma([0]));
        for y in 28..36 {
            for x in 10..54 {
                img.put_pixel(x, y, Luma([255]));
            }
        }
        let src = DynamicImage::ImageLuma8(img);
        // Slightly rotated so the resample path runs, but still over the band.
        let quad = Quad::new([(12.0, 29.5), (52.0, 30.5), (52.0, 34.5), (12.0, 33.5)]);
        let out = extract(&src, &quad).expect("crops");
        let gray = out.to_luma8();
        let (w, h) = gray.dimensions();
        assert_eq!(gray.get_pixel(w / 2, h / 2).0[0], 255);
    }
}
