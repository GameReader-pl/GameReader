use std::fmt;

use super::{TermProblem, MAX_MASK_TERMS, MAX_MASK_VARIANTS, MAX_VARIANT_SIGNALS};

/// A [`super::SubtitleDetectionConfig`] that can never behave as intended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SignalDetectionError {
    /// `min_ratio` is not a finite share in `[0, 1]`.
    MinRatioOutOfRange {
        /// The offending value.
        ratio: f32,
    },
    /// A signal's `max_ratio` is not a finite share in `(0, 1]`.
    MaxRatioOutOfRange {
        /// The offending value.
        ratio: f32,
    },
    /// Under `All`, every signal must clear `min_ratio`, so a signal capped
    /// below it can never pass and the gate would reject every frame.
    CeilingBelowFloor {
        /// Index of the capped signal in `signals`.
        signal: usize,
    },
    /// An HSV hue tolerance above half the colour wheel.
    HueToleranceOutOfRange {
        /// The offending value, in degrees.
        hue: u16,
    },
    /// An outline radius outside `1..=3`.
    OutlineRadiusOutOfRange {
        /// The offending value.
        radius: u8,
    },
    /// A signal sets both `tolerance_rgb` and `hsv`; only one model applies.
    TwoColorModels,
    /// More than [`super::MAX_MASK_VARIANTS`] variants.
    TooManyVariants,
    /// Variants are used with more than [`super::MAX_VARIANT_SIGNALS`] signals.
    TooManyVariantSignals,
    /// A variant with no terms, or more than [`super::MAX_MASK_TERMS`].
    VariantTermCount {
        /// Index into `variants`.
        variant: usize,
    },
    /// One term of a variant is invalid.
    TermInvalid {
        /// Index into `variants`.
        variant: usize,
        /// Index into that variant's `terms`.
        term: usize,
        /// What is wrong with it.
        problem: TermProblem,
    },
}

impl fmt::Display for SignalDetectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MinRatioOutOfRange { ratio } => {
                write!(f, "min_ratio must be within [0, 1], got {ratio}")
            }
            Self::MaxRatioOutOfRange { ratio } => {
                write!(f, "max_ratio must be within (0, 1], got {ratio}")
            }
            Self::CeilingBelowFloor { signal } => write!(
                f,
                "signal {signal} has max_ratio below min_ratio; with the `all` combinator no frame could pass"
            ),
            Self::HueToleranceOutOfRange { hue } => {
                write!(f, "hsv hue tolerance must be within 0..=180 degrees, got {hue}")
            }
            Self::OutlineRadiusOutOfRange { radius } => {
                write!(f, "outline radius must be within 1..=3, got {radius}")
            }
            Self::TwoColorModels => {
                write!(f, "a signal can set tolerance_rgb or hsv, not both")
            }
            Self::TooManyVariants => {
                write!(f, "at most {MAX_MASK_VARIANTS} variants are allowed")
            }
            Self::TooManyVariantSignals => {
                write!(f, "variants support at most {MAX_VARIANT_SIGNALS} signals")
            }
            Self::VariantTermCount { variant } => {
                write!(f, "variant {variant} must have 1..={MAX_MASK_TERMS} terms")
            }
            Self::TermInvalid {
                variant,
                term,
                problem,
            } => {
                let what = match problem {
                    TermProblem::NoSignals => "names no signal",
                    TermProblem::UnknownSignal => "names a signal that does not exist",
                    TermProblem::FloorOutOfRange => "has min_ratio outside [0, 1]",
                    TermProblem::CeilingOutOfRange => "has max_ratio outside (0, 1]",
                    TermProblem::CeilingBelowFloor => "has max_ratio below min_ratio",
                };
                write!(f, "variant {variant} term {term} {what}")
            }
        }
    }
}

impl std::error::Error for SignalDetectionError {}
