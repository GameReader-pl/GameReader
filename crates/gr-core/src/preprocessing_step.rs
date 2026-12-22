use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;

/// Interpolation filter for resize/rotate steps. Typed (no stringly-typed
/// values) so the frontend and the pipeline agree on the exact set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    /// Nearest-neighbour sampling — fastest, lowest quality.
    Nearest,
    /// Bilinear sampling. Default.
    #[default]
    Bilinear,
    /// Bicubic sampling.
    Bicubic,
    /// Lanczos-3 sampling — slowest, highest quality.
    Lanczos,
}

/// How a [`PreprocessingStep::Resize`] chooses its target dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ResizeMode {
    /// Upscale only when the crop is smaller than the given minimums,
    /// preserving aspect ratio (the OCR "auto-upscale" behaviour).
    Auto {
        /// Minimum target width (must be > 0).
        min_width: u32,
        /// Minimum target height (must be > 0).
        min_height: u32,
    },
    /// Resize to an exact pixel box.
    Exact {
        /// Target width in pixels (must be > 0).
        width: u32,
        /// Target height in pixels (must be > 0).
        height: u32,
    },
    /// Multiply both dimensions by `factor`.
    Scale {
        /// Scale factor; must be finite and > 0.
        factor: f32,
    },
}

/// Thresholding strategy for [`PreprocessingStep::Threshold`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum ThresholdMethod {
    /// Global fixed cutoff.
    Fixed {
        /// Cutoff in `[0, 255]`. Pixels ≥ this become foreground.
        value: u8,
    },
    /// Otsu's method picks the cutoff automatically from the histogram.
    Otsu,
    /// Local mean threshold over a `block_radius` window, offset by `c`.
    Adaptive {
        /// Local-mean window radius in pixels (must be > 0).
        block_radius: u32,
        /// Constant subtracted from the local mean.
        c: i32,
    },
}

/// Morphological operator kind for [`PreprocessingStep::Morphology`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum MorphOp {
    /// Erode (shrink foreground).
    Erode,
    /// Dilate (grow foreground).
    Dilate,
    /// Open = erode then dilate (removes small bright noise).
    Open,
    /// Close = dilate then erode (fills small dark holes).
    Close,
}

/// Distance norm used to build the morphology structuring element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum MorphNorm {
    /// Diamond-shaped element (Manhattan distance).
    L1,
    /// Square element (Chebyshev distance).
    LInf,
}

/// Preprocessing step applied to a captured ROI before OCR. The pipeline runs
/// each step in order; the result feeds the OCR engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PreprocessingStep {
    // --- Tone / color ---
    /// Convert the crop to grayscale.
    Grayscale,
    /// Invert pixel values (useful for white-on-black subtitles).
    Invert,
    /// Add `value` to every pixel (positive = brighter).
    Brightness {
        /// Per-pixel offset. Negative values darken.
        value: i32,
    },
    /// Multiply pixel values around the midpoint by `value`.
    Contrast {
        /// Contrast multiplier; 1.0 is identity, > 1.0 = more contrast.
        value: f32,
    },
    /// Apply gamma correction.
    Gamma {
        /// Gamma exponent; must be finite and > 0.
        value: f32,
    },

    // --- Blur / sharpen / denoise ---
    /// Gaussian blur.
    GaussianBlur {
        /// Standard deviation in pixels; must be finite and > 0.
        sigma: f32,
    },
    /// Unsharp-mask sharpening.
    Sharpen {
        /// Gaussian sigma for the mask; must be finite and > 0.
        sigma: f32,
        /// Minimum pixel delta before the sharpening kernel applies.
        threshold: i32,
    },
    /// Median filter for salt-and-pepper noise.
    MedianDenoise {
        /// Filter radius in pixels; must be > 0.
        radius: u32,
    },

    // --- Threshold ---
    /// Threshold the crop to a binary image.
    Threshold {
        /// Thresholding strategy (fixed, Otsu, adaptive).
        method: ThresholdMethod,
        /// When `true`, the binary output is inverted after thresholding.
        invert: bool,
    },

    // --- Morphology ---
    /// Morphological operation (erode / dilate / open / close).
    Morphology {
        /// Operator kind.
        op: MorphOp,
        /// Distance norm for the structuring element.
        norm: MorphNorm,
        /// Structuring-element radius in pixels; must be > 0.
        radius: u8,
    },

    // --- Geometry ---
    /// Resize the crop.
    Resize {
        /// How the target dimensions are chosen (auto / exact / scale).
        mode: ResizeMode,
        /// Interpolation filter.
        interpolation: Interpolation,
    },
    /// Rotate the crop.
    Rotate {
        /// Rotation angle in degrees.
        degrees: f32,
    },

    // --- Edges ---
    /// Canny-style edge detector producing an edge map.
    EdgeDetect {
        /// Low threshold (pixels with gradient magnitude below this are
        /// discarded). Must satisfy `0 ≤ low ≤ high`.
        low: f32,
        /// High threshold (pixels with gradient magnitude above this are
        /// kept as strong edges). Must satisfy `0 ≤ low ≤ high`.
        high: f32,
    },
}

impl PreprocessingStep {
    /// Validates this step's parameters (finite values, positive sizes,
    /// sensible edge-threshold ordering, etc.). Returns the first
    /// violation as a [`PreprocessingStepError`].
    pub fn validate(&self) -> Result<(), PreprocessingStepError> {
        match self {
            PreprocessingStep::Grayscale
            | PreprocessingStep::Invert
            | PreprocessingStep::Brightness { .. } => Ok(()),

            PreprocessingStep::Contrast { value } => finite(*value, "Contrast.value"),
            PreprocessingStep::Gamma { value } => {
                finite(*value, "Gamma.value")?;
                if *value <= 0.0 {
                    return Err(PreprocessingStepError::NonPositive {
                        field: "Gamma.value",
                    });
                }
                Ok(())
            }
            PreprocessingStep::GaussianBlur { sigma } => {
                finite(*sigma, "GaussianBlur.sigma")?;
                if *sigma <= 0.0 {
                    return Err(PreprocessingStepError::NonPositive {
                        field: "GaussianBlur.sigma",
                    });
                }
                Ok(())
            }
            PreprocessingStep::Sharpen { sigma, .. } => {
                finite(*sigma, "Sharpen.sigma")?;
                if *sigma <= 0.0 {
                    return Err(PreprocessingStepError::NonPositive {
                        field: "Sharpen.sigma",
                    });
                }
                Ok(())
            }
            PreprocessingStep::MedianDenoise { radius } => {
                if *radius == 0 {
                    return Err(PreprocessingStepError::Zero {
                        field: "MedianDenoise.radius",
                    });
                }
                Ok(())
            }
            PreprocessingStep::Threshold { method, .. } => match method {
                ThresholdMethod::Fixed { .. } | ThresholdMethod::Otsu => Ok(()),
                ThresholdMethod::Adaptive { block_radius, .. } => {
                    if *block_radius == 0 {
                        return Err(PreprocessingStepError::Zero {
                            field: "Threshold.adaptive.block_radius",
                        });
                    }
                    Ok(())
                }
            },
            PreprocessingStep::Morphology { radius, .. } => {
                if *radius == 0 {
                    return Err(PreprocessingStepError::Zero {
                        field: "Morphology.radius",
                    });
                }
                Ok(())
            }
            PreprocessingStep::Resize { mode, .. } => match mode {
                ResizeMode::Auto {
                    min_width,
                    min_height,
                } => {
                    if *min_width == 0 || *min_height == 0 {
                        return Err(PreprocessingStepError::Zero {
                            field: "Resize.auto.min_width/min_height",
                        });
                    }
                    Ok(())
                }
                ResizeMode::Exact { width, height } => {
                    if *width == 0 || *height == 0 {
                        return Err(PreprocessingStepError::Zero {
                            field: "Resize.exact.width/height",
                        });
                    }
                    Ok(())
                }
                ResizeMode::Scale { factor } => {
                    finite(*factor, "Resize.scale.factor")?;
                    if *factor <= 0.0 {
                        return Err(PreprocessingStepError::NonPositive {
                            field: "Resize.scale.factor",
                        });
                    }
                    Ok(())
                }
            },
            PreprocessingStep::Rotate { degrees } => finite(*degrees, "Rotate.degrees"),
            PreprocessingStep::EdgeDetect { low, high } => {
                finite(*low, "EdgeDetect.low")?;
                finite(*high, "EdgeDetect.high")?;
                if *low < 0.0 || *high < 0.0 || *high < *low {
                    return Err(PreprocessingStepError::EdgeThresholds);
                }
                Ok(())
            }
        }
    }
}

fn finite(v: f32, field: &'static str) -> Result<(), PreprocessingStepError> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(PreprocessingStepError::NotFinite { field })
    }
}

/// Error returned by [`PreprocessingStep::validate`].
#[derive(Debug)]
pub enum PreprocessingStepError {
    /// A size/radius/count field was zero.
    Zero {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A scalar field was ≤ 0 (gamma, sigma, scale factor).
    NonPositive {
        /// Name of the offending field.
        field: &'static str,
    },
    /// A scalar field was NaN or infinity.
    NotFinite {
        /// Name of the offending field.
        field: &'static str,
    },
    /// `EdgeDetect.low > EdgeDetect.high` or one of them is negative.
    EdgeThresholds,
}

impl fmt::Display for PreprocessingStepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PreprocessingStepError::Zero { field } => write!(f, "{field} must be greater than 0"),
            PreprocessingStepError::NonPositive { field } => {
                write!(f, "{field} must be greater than 0")
            }
            PreprocessingStepError::NotFinite { field } => write!(f, "{field} must be finite"),
            PreprocessingStepError::EdgeThresholds => {
                write!(f, "EdgeDetect requires 0 <= low <= high")
            }
        }
    }
}

impl std::error::Error for PreprocessingStepError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_steps_validate() {
        assert!(PreprocessingStep::Grayscale.validate().is_ok());
        assert!(PreprocessingStep::Invert.validate().is_ok());
        assert!(PreprocessingStep::Brightness { value: -40 }
            .validate()
            .is_ok());
    }

    #[test]
    fn gamma_rejects_non_positive() {
        assert!(PreprocessingStep::Gamma { value: 0.0 }.validate().is_err());
        assert!(PreprocessingStep::Gamma { value: 1.8 }.validate().is_ok());
    }

    #[test]
    fn resize_auto_rejects_zero() {
        let step = PreprocessingStep::Resize {
            mode: ResizeMode::Auto {
                min_width: 0,
                min_height: 32,
            },
            interpolation: Interpolation::Bicubic,
        };
        assert!(step.validate().is_err());
    }

    #[test]
    fn threshold_adaptive_rejects_zero_block() {
        let step = PreprocessingStep::Threshold {
            method: ThresholdMethod::Adaptive {
                block_radius: 0,
                c: 5,
            },
            invert: false,
        };
        assert!(step.validate().is_err());
    }

    #[test]
    fn morphology_rejects_zero_radius() {
        let step = PreprocessingStep::Morphology {
            op: MorphOp::Dilate,
            norm: MorphNorm::LInf,
            radius: 0,
        };
        assert!(step.validate().is_err());
    }

    #[test]
    fn edge_detect_rejects_inverted_thresholds() {
        let step = PreprocessingStep::EdgeDetect {
            low: 50.0,
            high: 10.0,
        };
        assert!(step.validate().is_err());
        assert!(PreprocessingStep::EdgeDetect {
            low: 10.0,
            high: 50.0
        }
        .validate()
        .is_ok());
    }

    #[test]
    fn threshold_fixed_and_otsu_validate() {
        assert!(PreprocessingStep::Threshold {
            method: ThresholdMethod::Fixed { value: 180 },
            invert: false,
        }
        .validate()
        .is_ok());
        assert!(PreprocessingStep::Threshold {
            method: ThresholdMethod::Otsu,
            invert: true,
        }
        .validate()
        .is_ok());
    }
}
