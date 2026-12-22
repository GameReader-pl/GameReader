//! Image preprocessing pipelines for the OCR hot path. Each ROI compiles its
//! declarative `Vec<PreprocessingStep>` into a [`Pipeline`] once at
//! activate-time; the pipeline is then reused on every captured frame.
//!
//! Steps take the image **by value** so a no-op (or a step whose input is
//! already in the right form) can hand the buffer straight back with no
//! allocation. Grayscale/threshold/morphology/edge steps operate on luma, so
//! the pipeline converts to `ImageLuma8` once and threads that buffer through.

use gr_core::{Interpolation, MorphNorm, MorphOp, PreprocessingStep, ResizeMode, ThresholdMethod};
use image::{imageops::FilterType, DynamicImage, GrayImage, Rgba};
use imageproc::contrast::{adaptive_threshold, otsu_level, threshold, ThresholdType};
use imageproc::distance_transform::Norm;
use imageproc::geometric_transformations::{
    rotate_about_center, Border, Interpolation as GeomInterpolation,
};
use imageproc::morphology::{close, dilate, erode, open};

use crate::types::OcrError;

/// Ordered chain of preprocessing steps. Built once per ROI at activate-time
/// and reused on every captured frame. Holds the declarative steps directly and
/// dispatches through the file-private `apply_step` — no per-step heap
/// allocation.
pub struct Pipeline {
    steps: Vec<PreprocessingStep>,
    // When raw colours must survive, convert from the borrowed crop directly.
    first_is_grayscale: bool,
    /// Precomputed gamma LUT for any `PreprocessingStep::Gamma { value }` in
    /// `steps`. `gamma` is fixed at activate-time, so building the LUT once
    /// here replaces ~256 `powf` calls per surviving frame with a single table
    /// lookup per pixel — see [`apply_gamma_with_lut`].
    gamma_lut: Option<Box<[u8; 256]>>,
}

impl std::fmt::Debug for Pipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipeline")
            .field("step_count", &self.steps.len())
            .finish()
    }
}

impl Pipeline {
    #[must_use]
    pub fn from_steps(steps: &[PreprocessingStep]) -> Self {
        let first_is_grayscale = matches!(steps.first(), Some(PreprocessingStep::Grayscale));
        let gamma_lut = steps
            .iter()
            .find_map(|s| match s {
                PreprocessingStep::Gamma { value } => Some(build_gamma_lut(*value)),
                _ => None,
            })
            .map(Box::new);
        Self {
            steps: steps.to_vec(),
            first_is_grayscale,
            gamma_lut,
        }
    }

    /// `true` when the first step is `Grayscale`; see [`Pipeline::first_is_grayscale`].
    #[must_use]
    pub fn first_is_grayscale(&self) -> bool {
        self.first_is_grayscale
    }

    pub(crate) fn input_from(&self, crop: &DynamicImage) -> DynamicImage {
        if self.first_is_grayscale {
            DynamicImage::ImageLuma8(crop.to_luma8())
        } else {
            crop.clone()
        }
    }

    /// Run every step in order, threading the owned buffer through. An empty
    /// pipeline returns the input unchanged (no allocation).
    pub fn process(&self, img: DynamicImage) -> Result<DynamicImage, OcrError> {
        let mut cur = img;
        let lut = self.gamma_lut.as_deref();
        for step in &self.steps {
            cur = apply_step(step, cur, lut)?;
        }
        Ok(cur)
    }
}

/// Take ownership of a luma buffer, reusing it when the input is already
/// `ImageLuma8` (no second allocation).
fn into_luma(img: DynamicImage) -> GrayImage {
    match img {
        DynamicImage::ImageLuma8(luma) => luma,
        other => other.to_luma8(),
    }
}

fn resize_filter(interp: Interpolation) -> FilterType {
    match interp {
        Interpolation::Nearest => FilterType::Nearest,
        Interpolation::Bilinear => FilterType::Triangle,
        Interpolation::Bicubic => FilterType::CatmullRom,
        Interpolation::Lanczos => FilterType::Lanczos3,
    }
}

fn morph_norm(norm: MorphNorm) -> Norm {
    match norm {
        MorphNorm::L1 => Norm::L1,
        MorphNorm::LInf => Norm::LInf,
    }
}

/// Apply a single declarative step to an owned image. `gamma_lut` is the
/// precomputed 256-entry LUT for any `PreprocessingStep::Gamma` in the
/// pipeline (see [`Pipeline::from_steps`]) — `Some` even when the current step
/// is not Gamma, because every per-frame invocation reuses the same table.
fn apply_step(
    step: &PreprocessingStep,
    img: DynamicImage,
    gamma_lut: Option<&[u8; 256]>,
) -> Result<DynamicImage, OcrError> {
    Ok(match *step {
        PreprocessingStep::Grayscale => {
            // Already luma → no-op (the common hot-path case).
            if matches!(img, DynamicImage::ImageLuma8(_)) {
                img
            } else {
                DynamicImage::ImageLuma8(img.to_luma8())
            }
        }
        PreprocessingStep::Invert => {
            let mut img = img;
            img.invert();
            img
        }
        PreprocessingStep::Brightness { value } => img.brighten(value),
        PreprocessingStep::Contrast { value } => img.adjust_contrast(value),
        PreprocessingStep::Gamma { .. } => {
            // The LUT was built once at pipeline construction; ignore the
            // step's value and use it. If multiple Gamma steps appeared the
            // first wins (the previous `find_map` walked top to bottom).
            apply_gamma(img, gamma_lut.expect("gamma step implies a LUT"))
        }
        PreprocessingStep::GaussianBlur { sigma } => img.blur(sigma),
        PreprocessingStep::Sharpen { sigma, threshold } => img.unsharpen(sigma, threshold),
        PreprocessingStep::MedianDenoise { radius } => {
            let luma = into_luma(img);
            DynamicImage::ImageLuma8(imageproc::filter::median_filter(&luma, radius, radius))
        }
        PreprocessingStep::Threshold { method, invert } => {
            let luma = into_luma(img);
            DynamicImage::ImageLuma8(apply_threshold(luma, method, invert))
        }
        PreprocessingStep::Morphology { op, norm, radius } => {
            let luma = into_luma(img);
            let n = morph_norm(norm);
            let out = match op {
                MorphOp::Erode => erode(&luma, n, radius),
                MorphOp::Dilate => dilate(&luma, n, radius),
                MorphOp::Open => open(&luma, n, radius),
                MorphOp::Close => close(&luma, n, radius),
            };
            DynamicImage::ImageLuma8(out)
        }
        PreprocessingStep::Resize {
            mode,
            interpolation,
        } => apply_resize(img, mode, interpolation),
        PreprocessingStep::Rotate { degrees } => apply_rotate(img, degrees),
        PreprocessingStep::EdgeDetect { low, high } => {
            let luma = into_luma(img);
            DynamicImage::ImageLuma8(imageproc::edges::canny(&luma, low, high))
        }
    })
}

/// Build the 256-entry gamma lookup table once at pipeline-construction
/// time. `gamma` is fixed for the lifetime of the [`Pipeline`], so this runs
/// once per ROI per session, not per frame.
fn build_gamma_lut(gamma: f32) -> [u8; 256] {
    let inv = 1.0 / gamma;
    std::array::from_fn(|i| {
        let v = (i as f32 / 255.0).powf(inv) * 255.0;
        v.round().clamp(0.0, 255.0) as u8
    })
}

/// Gamma correction over a precomputed LUT. The LUT itself was built by
/// [`build_gamma_lut`] once and is reused on every frame; the per-pixel work
/// is a table lookup.
fn apply_gamma(img: DynamicImage, lut: &[u8; 256]) -> DynamicImage {
    match img {
        DynamicImage::ImageLuma8(mut luma) => {
            for px in luma.pixels_mut() {
                px.0[0] = lut[px.0[0] as usize];
            }
            DynamicImage::ImageLuma8(luma)
        }
        other => {
            let mut rgba = other.to_rgba8();
            for px in rgba.pixels_mut() {
                px.0[0] = lut[px.0[0] as usize];
                px.0[1] = lut[px.0[1] as usize];
                px.0[2] = lut[px.0[2] as usize];
            }
            DynamicImage::ImageRgba8(rgba)
        }
    }
}

fn apply_threshold(luma: GrayImage, method: ThresholdMethod, invert: bool) -> GrayImage {
    let ttype = if invert {
        ThresholdType::BinaryInverted
    } else {
        ThresholdType::Binary
    };
    match method {
        ThresholdMethod::Fixed { value } => threshold(&luma, value, ttype),
        ThresholdMethod::Otsu => {
            let level = otsu_level(&luma);
            threshold(&luma, level, ttype)
        }
        ThresholdMethod::Adaptive { block_radius, c } => {
            // imageproc's adaptive_threshold emits white where the pixel is at
            // or above the local mean minus `delta` (i.e. foreground = bright).
            let mut out = adaptive_threshold(&luma, block_radius, c);
            if invert {
                image::imageops::invert(&mut out);
            }
            out
        }
    }
}

fn apply_resize(img: DynamicImage, mode: ResizeMode, interp: Interpolation) -> DynamicImage {
    let filter = resize_filter(interp);
    let (w, h) = (img.width(), img.height());
    match mode {
        ResizeMode::Auto {
            min_width,
            min_height,
        } => {
            if w >= min_width && h >= min_height {
                return img;
            }
            let scale_x = min_width as f64 / w.max(1) as f64;
            let scale_y = min_height as f64 / h.max(1) as f64;
            let scale = scale_x.max(scale_y).max(1.0);
            let new_w = ((w as f64 * scale).round() as u32).max(min_width);
            let new_h = ((h as f64 * scale).round() as u32).max(min_height);
            img.resize_exact(new_w, new_h, filter)
        }
        ResizeMode::Exact { width, height } => {
            img.resize_exact(width.max(1), height.max(1), filter)
        }
        ResizeMode::Scale { factor } => {
            let new_w = ((w as f32 * factor).round() as u32).max(1);
            let new_h = ((h as f32 * factor).round() as u32).max(1);
            img.resize_exact(new_w, new_h, filter)
        }
    }
}

fn apply_rotate(img: DynamicImage, degrees: f32) -> DynamicImage {
    let theta = degrees.to_radians();
    let rgba = img.to_rgba8();
    let rotated = rotate_about_center(
        &rgba,
        theta,
        // Bilinear is a good default for the OCR path; matches how resize
        // interpolates and keeps edges smooth.
        GeomInterpolation::Bilinear,
        Border::Constant(Rgba([0, 0, 0, 0])),
    );
    DynamicImage::ImageRgba8(rotated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Luma, Rgba, RgbaImage};

    fn small_white_image() -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, Rgba([255, 255, 255, 255])))
    }

    #[test]
    fn retaining_raw_colours_keeps_preprocessing_identical_and_reuses_luma() {
        let frame =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(19, 17, Rgba([241, 97, 52, 255])));
        for steps in [
            vec![PreprocessingStep::Grayscale, PreprocessingStep::Invert],
            vec![PreprocessingStep::Invert, PreprocessingStep::Grayscale],
            vec![],
        ] {
            let pipeline = Pipeline::from_steps(&steps);
            let input = pipeline.input_from(&frame);
            let input_bytes = input.as_bytes().as_ptr();
            let actual = pipeline.process(input).unwrap();
            if pipeline.first_is_grayscale() {
                assert_eq!(actual.as_bytes().as_ptr(), input_bytes);
            }
            assert_eq!(actual, pipeline.process(frame.clone()).unwrap());
            assert_eq!(&frame.as_bytes()[..4], &[241, 97, 52, 255]);
        }
    }

    #[test]
    fn grayscale_produces_luma() {
        let out = apply_step(&PreprocessingStep::Grayscale, small_white_image(), None).unwrap();
        assert!(matches!(out, DynamicImage::ImageLuma8(_)));
    }

    #[test]
    fn grayscale_passes_through_existing_luma() {
        let luma = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(4, 4, Luma([9])));
        let out = apply_step(&PreprocessingStep::Grayscale, luma, None).unwrap();
        if let DynamicImage::ImageLuma8(l) = out {
            assert_eq!(l.get_pixel(0, 0).0[0], 9);
        } else {
            panic!("expected luma output");
        }
    }

    #[test]
    fn invert_flips_channels() {
        let out = apply_step(&PreprocessingStep::Invert, small_white_image(), None).unwrap();
        assert_eq!(out.to_rgba8().get_pixel(0, 0).0[0], 0);
    }

    #[test]
    fn resize_auto_scales_small_images_up() {
        let step = PreprocessingStep::Resize {
            mode: ResizeMode::Auto {
                min_width: 32,
                min_height: 32,
            },
            interpolation: Interpolation::Nearest,
        };
        let out = apply_step(&step, small_white_image(), None).unwrap();
        assert!(out.width() >= 32 && out.height() >= 32);
    }

    #[test]
    fn resize_auto_skips_when_already_large() {
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(128, 128, Rgba([0, 0, 0, 255])));
        let step = PreprocessingStep::Resize {
            mode: ResizeMode::Auto {
                min_width: 32,
                min_height: 32,
            },
            interpolation: Interpolation::Nearest,
        };
        let out = apply_step(&step, img, None).unwrap();
        assert_eq!(out.width(), 128);
    }

    #[test]
    fn resize_scale_doubles() {
        let step = PreprocessingStep::Resize {
            mode: ResizeMode::Scale { factor: 2.0 },
            interpolation: Interpolation::Bilinear,
        };
        let out = apply_step(&step, small_white_image(), None).unwrap();
        assert_eq!(out.width(), 16);
    }

    #[test]
    fn fixed_threshold_binarizes() {
        let mut img = RgbaImage::from_pixel(2, 2, Rgba([200, 200, 200, 255]));
        img.put_pixel(1, 1, Rgba([50, 50, 50, 255]));
        let step = PreprocessingStep::Threshold {
            method: ThresholdMethod::Fixed { value: 128 },
            invert: false,
        };
        let out = apply_step(&step, DynamicImage::ImageRgba8(img), None).unwrap();
        if let DynamicImage::ImageLuma8(luma) = out {
            assert_eq!(luma.get_pixel(0, 0).0[0], 255);
            assert_eq!(luma.get_pixel(1, 1).0[0], 0);
        } else {
            panic!("expected luma output");
        }
    }

    #[test]
    fn otsu_threshold_produces_binary_luma() {
        let mut img = image::GrayImage::from_pixel(4, 4, Luma([20]));
        for x in 0..4 {
            img.put_pixel(x, 0, Luma([220]));
        }
        let step = PreprocessingStep::Threshold {
            method: ThresholdMethod::Otsu,
            invert: false,
        };
        let out = apply_step(&step, DynamicImage::ImageLuma8(img), None).unwrap();
        let luma = out.to_luma8();
        for px in luma.pixels() {
            assert!(px.0[0] == 0 || px.0[0] == 255);
        }
    }

    #[test]
    fn morphology_runs_on_binary() {
        let img = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(8, 8, Luma([255])));
        let step = PreprocessingStep::Morphology {
            op: MorphOp::Erode,
            norm: MorphNorm::LInf,
            radius: 1,
        };
        let out = apply_step(&step, img, None).unwrap();
        assert!(matches!(out, DynamicImage::ImageLuma8(_)));
    }

    #[test]
    fn gamma_maps_endpoints() {
        // 0 and 255 are fixed points of the gamma curve.
        let img = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(2, 1, Luma([255])));
        let lut = build_gamma_lut(2.2);
        let out = apply_step(&PreprocessingStep::Gamma { value: 2.2 }, img, Some(&lut)).unwrap();
        assert_eq!(out.to_luma8().get_pixel(0, 0).0[0], 255);
    }

    #[test]
    fn edge_detect_returns_luma() {
        let img = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(16, 16, Luma([128])));
        let step = PreprocessingStep::EdgeDetect {
            low: 10.0,
            high: 50.0,
        };
        let out = apply_step(&step, img, None).unwrap();
        assert!(matches!(out, DynamicImage::ImageLuma8(_)));
    }

    #[test]
    fn gamma_lut_is_built_once_per_pipeline() {
        // The whole point of caching: building the LUT in `from_steps` should
        // mean `Pipeline::process` for many frames doesn't rebuild it. We have
        // no public hook to count `powf` calls, so this test pins the contract
        // by asserting the LUT is present when the steps include Gamma and
        // absent otherwise.
        let p = Pipeline::from_steps(&[PreprocessingStep::Gamma { value: 2.2 }]);
        assert!(p.gamma_lut.is_some());
        let p = Pipeline::from_steps(&[PreprocessingStep::Grayscale]);
        assert!(p.gamma_lut.is_none());
    }

    #[test]
    fn pipeline_from_empty_steps_is_identity() {
        let p = Pipeline::from_steps(&[]);
        let out = p.process(small_white_image()).unwrap();
        assert_eq!(out.width(), 8);
    }

    #[test]
    fn pipeline_chains_steps_in_order() {
        let steps = vec![
            PreprocessingStep::Grayscale,
            PreprocessingStep::Threshold {
                method: ThresholdMethod::Fixed { value: 128 },
                invert: false,
            },
        ];
        let p = Pipeline::from_steps(&steps);
        assert!(p.first_is_grayscale());
        let out = p.process(small_white_image()).unwrap();
        assert!(matches!(out, DynamicImage::ImageLuma8(_)));
    }
}
