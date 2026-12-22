//! Turning a source frame into the detector's input tensor.
//!
//! One SIMD resize, then a single pass that normalizes, reorders channels, and
//! transposes HWC→NCHW **straight into the backend's tensor buffer**. There is
//! no intermediate `ndarray` and no per-call allocation: the resize target is
//! cached and reused whenever the geometry is unchanged, which for a fixed ROI
//! is always.

use fast_image_resize::images::Image as FirImage;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::DynamicImage;

use crate::error::{EngineError, EngineResult};
use crate::manifest::{DetSpec, LimitType};
use crate::normalize::{channels_of, source_pixel_type, Normalizer};

/// Hard ceiling on a single detector input extent. `LimitType::Min` upscales
/// to reach `limit_side_len` on the *shorter* side, so a degenerate source
/// (e.g. a one-pixel-tall ROI) can otherwise plan a multi-gigabyte input
/// tensor and abort the process on allocation. Real detector inputs stay
/// far below this; it only ever fires on a malformed source or spec.
const MAX_DET_EXTENT: u32 = 8192;

/// The resize decision for one source size: what the detector runs at, and how
/// to map its pixels back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetGeometry {
    /// Detector input width, always a multiple of `DetSpec::align`.
    pub input_w: u32,
    /// Detector input height, always a multiple of `DetSpec::align`.
    pub input_h: u32,
    /// Source width, kept so boxes can be scaled back.
    pub src_w: u32,
    /// Source height.
    pub src_h: u32,
}

impl DetGeometry {
    /// Multiply a detector-space x coordinate by this to get source space.
    #[must_use]
    pub fn scale_x(&self) -> f32 {
        self.src_w as f32 / self.input_w as f32
    }

    /// Multiply a detector-space y coordinate by this to get source space.
    #[must_use]
    pub fn scale_y(&self) -> f32 {
        self.src_h as f32 / self.input_h as f32
    }
}

/// Chooses the detector input size for a source frame.
///
/// Mirrors PaddleOCR's `DetResizeForTest`: apply the side-length budget, then
/// round each extent to a multiple of `align` with a floor of `align`.
///
/// # Errors
/// Returns [`EngineError::Image`] if the source has a zero extent.
pub fn plan(spec: &DetSpec, src_w: u32, src_h: u32) -> EngineResult<DetGeometry> {
    if src_w == 0 || src_h == 0 {
        return Err(EngineError::Image(format!(
            "source is {src_w}x{src_h}; both extents must be positive"
        )));
    }
    let limit = spec.limit_side_len as f32;
    let (w, h) = (src_w as f32, src_h as f32);
    let ratio = match spec.limit_type {
        LimitType::Max => {
            let longest = w.max(h);
            if longest > limit {
                limit / longest
            } else {
                1.0
            }
        }
        LimitType::Min => {
            let shortest = w.min(h);
            if shortest < limit {
                limit / shortest
            } else {
                1.0
            }
        }
    };

    let align = spec.align.max(1) as f32;
    let snap = |value: f32| -> u32 {
        let snapped = (value / align).round() * align;
        (snapped.max(align)) as u32
    };

    let (input_w, input_h) = (snap(w * ratio), snap(h * ratio));
    if input_w > MAX_DET_EXTENT || input_h > MAX_DET_EXTENT {
        return Err(EngineError::Image(format!(
            "planned detector input {input_w}x{input_h} from {src_w}x{src_h} under {:?} \
             exceeds the {MAX_DET_EXTENT}px cap",
            spec.limit_type
        )));
    }

    Ok(DetGeometry {
        input_w,
        input_h,
        src_w,
        src_h,
    })
}

/// Reusable scratch for detection preprocessing.
#[derive(Debug)]
pub struct DetPreprocess {
    resizer: Resizer,
    /// Cached resize target, rebuilt only when the geometry or pixel type
    /// changes. For a fixed ROI that means once.
    dst: Option<FirImage<'static>>,
    dst_key: Option<(u32, u32, PixelType)>,
    norm: Normalizer,
}

impl Default for DetPreprocess {
    fn default() -> Self {
        Self::new()
    }
}

impl DetPreprocess {
    /// Creates the scratch. Allocates nothing until the first `fill`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            resizer: Resizer::new(),
            dst: None,
            dst_key: None,
            norm: Normalizer::new(),
        }
    }

    /// Resizes `img` to `geom` and writes the normalized NCHW tensor into `out`.
    ///
    /// `out` must be exactly `3 * input_h * input_w` long — the backend hands us
    /// its own buffer, so this is the zero-copy path.
    ///
    /// # Errors
    /// Returns [`EngineError::Image`] if the source pixel type is unsupported or
    /// the resize fails, or [`EngineError::UnsupportedShape`] if `out` is the
    /// wrong length.
    pub fn fill(
        &mut self,
        img: &DynamicImage,
        geom: DetGeometry,
        spec: &DetSpec,
        out: &mut [f32],
    ) -> EngineResult<()> {
        let (w, h) = (geom.input_w as usize, geom.input_h as usize);
        let expected = 3 * w * h;
        if out.len() != expected {
            return Err(EngineError::UnsupportedShape(format!(
                "detector buffer is {} floats, expected {expected} for {}x{}",
                out.len(),
                geom.input_w,
                geom.input_h
            )));
        }

        let pixel_type = source_pixel_type(img)?;
        let key = (geom.input_w, geom.input_h, pixel_type);
        if self.dst_key != Some(key) {
            self.dst = Some(FirImage::new(geom.input_w, geom.input_h, pixel_type));
            self.dst_key = Some(key);
        }
        let dst = self.dst.as_mut().expect("just populated");

        // Bilinear rather than Lanczos3: the detector runs on a downscaled copy
        // whose fine detail the DB backbone discards anyway, and bilinear is
        // several times cheaper on the hot path.
        let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
        self.resizer
            .resize(img, dst, &options)
            .map_err(|e| EngineError::Image(format!("detector resize failed: {e}")))?;

        self.norm.write_planes(
            dst.buffer(),
            channels_of(pixel_type),
            w,
            h,
            spec.channel_order,
            spec.scale,
            spec.mean,
            spec.std,
            out,
            w,
            w * h,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::ChannelOrder;
    use image::{GrayImage, RgbImage};

    fn spec() -> DetSpec {
        DetSpec::default()
    }

    /// The rule under test is the side-length budget, so the budget is set
    /// explicitly rather than inherited from whatever the tuned default is.
    fn spec_at(limit: u32) -> DetSpec {
        let mut s = spec();
        s.limit_side_len = limit;
        s
    }

    #[test]
    fn max_limit_downscales_a_wide_strip_and_aligns_to_32() {
        // The real subtitle case: 1104x223.
        let g = plan(&spec_at(960), 1104, 223).expect("valid");
        assert_eq!(g.input_w, 960);
        // 223 * (960/1104) = 193.9 -> rounds to 192 at align 32.
        assert_eq!(g.input_h, 192);

        // And at the shipped default budget.
        let g = plan(&spec_at(640), 1104, 223).expect("valid");
        assert_eq!(g.input_w, 640);
        // 223 * (640/1104) = 129.3 -> rounds to 128.
        assert_eq!(g.input_h, 128);
    }

    #[test]
    fn max_limit_leaves_a_small_image_alone_apart_from_alignment() {
        let g = plan(&spec(), 320, 64).expect("valid");
        assert_eq!((g.input_w, g.input_h), (320, 64));
    }

    #[test]
    fn min_limit_would_upscale_the_same_strip_enormously() {
        // Documents exactly why `max` is the default; see LimitType.
        let mut s = spec();
        s.limit_type = LimitType::Min;
        s.limit_side_len = 736;
        let g = plan(&s, 1104, 223).expect("valid");
        assert_eq!(g.input_h, 736);
        assert!(
            g.input_w >= 3616,
            "min-limit blows the width up to {}",
            g.input_w
        );
    }

    #[test]
    fn geometry_never_falls_below_the_alignment_floor() {
        let g = plan(&spec(), 4, 4).expect("valid");
        assert_eq!((g.input_w, g.input_h), (32, 32));
    }

    #[test]
    fn scale_factors_map_detector_pixels_back_to_source() {
        let g = plan(&spec_at(960), 1104, 223).expect("valid");
        assert!((g.scale_x() - 1104.0 / 960.0).abs() < 1e-6);
        assert!((g.scale_y() - 223.0 / 192.0).abs() < 1e-6);
    }

    #[test]
    fn zero_sized_sources_are_rejected() {
        assert!(plan(&spec(), 0, 10).is_err());
        assert!(plan(&spec(), 10, 0).is_err());
    }

    #[test]
    fn min_limit_on_a_degenerate_roi_is_rejected_rather_than_blowing_up_memory() {
        // A 1-px-tall strip under `Min` would otherwise upscale to billions of
        // input floats and abort the process on allocation.
        let mut s = spec();
        s.limit_type = LimitType::Min;
        s.limit_side_len = 736;
        assert!(matches!(plan(&s, 7680, 1), Err(EngineError::Image(_))));
    }

    #[test]
    fn fill_produces_a_planar_tensor_with_paddle_normalization() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 64, image::Rgb([255, 0, 0])));
        let geom = plan(&spec(), 64, 64).expect("valid");
        let mut out = vec![0.0_f32; 3 * 64 * 64];
        DetPreprocess::new()
            .fill(&img, geom, &spec(), &mut out)
            .expect("fills");

        // BGR order: model channel 0 reads source blue (0), channel 2 reads red (255).
        let plane = 64 * 64;
        let expect = |raw: f32, c: usize| (raw / 255.0 - spec().mean[c]) / spec().std[c];
        assert!((out[0] - expect(0.0, 0)).abs() < 1e-5, "b {}", out[0]);
        assert!((out[plane] - expect(0.0, 1)).abs() < 1e-5);
        assert!(
            (out[2 * plane] - expect(255.0, 2)).abs() < 1e-5,
            "r {}",
            out[2 * plane]
        );
    }

    #[test]
    fn rgb_order_is_honoured_when_the_manifest_asks_for_it() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(32, 32, image::Rgb([255, 0, 0])));
        let mut s = spec();
        s.channel_order = ChannelOrder::Rgb;
        let geom = plan(&s, 32, 32).expect("valid");
        let mut out = vec![0.0_f32; 3 * 32 * 32];
        DetPreprocess::new()
            .fill(&img, geom, &s, &mut out)
            .expect("fills");
        let expect = (255.0_f32 / 255.0 - s.mean[0]) / s.std[0];
        assert!((out[0] - expect).abs() < 1e-5, "first plane should be red");
    }

    #[test]
    fn grayscale_sources_feed_all_three_model_channels() {
        let img = DynamicImage::ImageLuma8(GrayImage::from_pixel(32, 32, image::Luma([128])));
        let geom = plan(&spec(), 32, 32).expect("valid");
        let mut out = vec![0.0_f32; 3 * 32 * 32];
        DetPreprocess::new()
            .fill(&img, geom, &spec(), &mut out)
            .expect("fills");
        let plane = 32 * 32;
        for c in 0..3 {
            let expect = (128.0 / 255.0 - spec().mean[c]) / spec().std[c];
            assert!(
                (out[c * plane] - expect).abs() < 1e-5,
                "channel {c}: {}",
                out[c * plane]
            );
        }
    }

    #[test]
    fn a_wrongly_sized_buffer_is_rejected_rather_than_written_past() {
        let img = DynamicImage::ImageLuma8(GrayImage::new(32, 32));
        let geom = plan(&spec(), 32, 32).expect("valid");
        let mut out = vec![0.0_f32; 10];
        assert!(matches!(
            DetPreprocess::new().fill(&img, geom, &spec(), &mut out),
            Err(EngineError::UnsupportedShape(_))
        ));
    }

    #[test]
    fn the_resize_target_is_reused_across_calls_with_stable_geometry() {
        let img = DynamicImage::ImageLuma8(GrayImage::new(64, 64));
        let geom = plan(&spec(), 64, 64).expect("valid");
        let mut pre = DetPreprocess::new();
        let mut out = vec![0.0_f32; 3 * 64 * 64];
        pre.fill(&img, geom, &spec(), &mut out).expect("fills");
        let first = pre.dst_key;
        pre.fill(&img, geom, &spec(), &mut out).expect("fills");
        assert_eq!(pre.dst_key, first, "geometry unchanged, cache should hold");
    }
}
