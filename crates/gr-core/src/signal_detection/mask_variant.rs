use serde::{Deserialize, Serialize};
use specta::Type;

use super::config::{ratio_of, Rounding};
use super::SignalDetectionError;

/// Most variants a configuration may hold.
pub const MAX_MASK_VARIANTS: usize = 8;
/// Most terms one variant may hold.
pub const MAX_MASK_TERMS: usize = 8;
/// Most signals a configuration with variants may declare: the evaluator
/// keeps one bit per signal per pixel.
pub const MAX_VARIANT_SIGNALS: usize = 64;

/// One way a subtitle can look in the ROI, e.g. "a dark box with white
/// text". The variant holds when every one of its [`MaskTerm`]s holds; the
/// gate passes when any variant holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct MaskVariant {
    /// Conditions that must all hold.
    pub terms: Vec<MaskTerm>,
}

/// "Pixels matching any of these signals cover between `min_ratio` and
/// `max_ratio` of the ROI." A term with several signals counts their union,
/// so "white or yellow text" is one term.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct MaskTerm {
    /// Indices into [`super::SubtitleDetectionConfig::signals`].
    pub signals: Vec<u8>,
    /// Floor as a share of the ROI in `[0, 1]`.
    pub min_ratio: f32,
    /// Optional ceiling as a share of the ROI in `(0, 1]`, at least
    /// `min_ratio`: above it the term fails (the colour floods the ROI, so it
    /// is a scene rather than this subtitle style).
    #[serde(default)]
    pub max_ratio: Option<f32>,
}

impl MaskTerm {
    /// The floor in pixels for a ROI of `total_pixels`, rounded up.
    #[must_use]
    pub fn floor_pixels(&self, total_pixels: u32) -> u32 {
        ratio_of(self.min_ratio, total_pixels, Rounding::Up)
    }

    /// The ceiling in pixels for a ROI of `total_pixels`, rounded down;
    /// `None` without `max_ratio`.
    #[must_use]
    pub fn ceiling_pixels(&self, total_pixels: u32) -> Option<u32> {
        self.max_ratio
            .map(|ratio| ratio_of(ratio, total_pixels, Rounding::Down))
    }

    /// Bit `i` set for every signal index `i` in the term.
    #[must_use]
    pub fn signal_mask(&self) -> u64 {
        self.signals
            .iter()
            .filter(|i| usize::from(**i) < MAX_VARIANT_SIGNALS)
            .fold(0, |mask, i| mask | (1_u64 << i))
    }

    /// `true` when `count` pixels satisfy the term in a ROI of `total_pixels`.
    #[must_use]
    pub fn holds(&self, count: u32, total_pixels: u32) -> bool {
        count >= self.floor_pixels(total_pixels)
            && self
                .ceiling_pixels(total_pixels)
                .is_none_or(|ceiling| count <= ceiling)
    }
}

/// Checks the variant list against `signal_count` declared signals.
pub(super) fn validate_variants(
    variants: &[MaskVariant],
    signal_count: usize,
) -> Result<(), SignalDetectionError> {
    if variants.is_empty() {
        return Ok(());
    }
    if variants.len() > MAX_MASK_VARIANTS {
        return Err(SignalDetectionError::TooManyVariants);
    }
    if signal_count > MAX_VARIANT_SIGNALS {
        return Err(SignalDetectionError::TooManyVariantSignals);
    }
    for (variant, v) in variants.iter().enumerate() {
        if v.terms.is_empty() || v.terms.len() > MAX_MASK_TERMS {
            return Err(SignalDetectionError::VariantTermCount { variant });
        }
        for (term, t) in v.terms.iter().enumerate() {
            let at = |problem| SignalDetectionError::TermInvalid {
                variant,
                term,
                problem,
            };
            if t.signals.is_empty() {
                return Err(at(TermProblem::NoSignals));
            }
            if t.signals.iter().any(|i| usize::from(*i) >= signal_count) {
                return Err(at(TermProblem::UnknownSignal));
            }
            if !t.min_ratio.is_finite() || !(0.0..=1.0).contains(&t.min_ratio) {
                return Err(at(TermProblem::FloorOutOfRange));
            }
            if let Some(ceiling) = t.max_ratio {
                if !ceiling.is_finite() || ceiling <= 0.0 || ceiling > 1.0 {
                    return Err(at(TermProblem::CeilingOutOfRange));
                }
                if ceiling < t.min_ratio {
                    return Err(at(TermProblem::CeilingBelowFloor));
                }
            }
        }
    }
    Ok(())
}

/// What is wrong with one [`MaskTerm`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermProblem {
    /// The term names no signal.
    NoSignals,
    /// A signal index past the end of `signals`.
    UnknownSignal,
    /// `min_ratio` outside `[0, 1]`.
    FloorOutOfRange,
    /// `max_ratio` outside `(0, 1]`.
    CeilingOutOfRange,
    /// `max_ratio` below `min_ratio`: the term could never hold.
    CeilingBelowFloor,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn term(signals: &[u8], min_ratio: f32, max_ratio: Option<f32>) -> MaskTerm {
        MaskTerm {
            signals: signals.to_vec(),
            min_ratio,
            max_ratio,
        }
    }

    #[test]
    fn a_term_holds_between_its_floor_and_ceiling() {
        // Shares exact in f32, like the f32 the preset stores.
        let t = term(&[0], 0.125, Some(0.5));
        assert_eq!(t.floor_pixels(1000), 125);
        assert_eq!(t.ceiling_pixels(1000), Some(500));
        assert!(!t.holds(124, 1000));
        assert!(t.holds(125, 1000));
        assert!(t.holds(500, 1000));
        assert!(!t.holds(501, 1000));
        assert!(term(&[0], 0.1, None).holds(1000, 1000));
    }

    #[test]
    fn the_signal_mask_has_one_bit_per_index() {
        assert_eq!(
            term(&[0, 2, 63], 0.0, None).signal_mask(),
            1 | 4 | (1 << 63)
        );
    }

    #[test]
    fn validation_names_the_variant_and_term() {
        let ok = [MaskVariant {
            terms: vec![term(&[0], 0.2, None), term(&[1, 2], 0.005, Some(0.1))],
        }];
        assert_eq!(validate_variants(&ok, 3), Ok(()));
        assert_eq!(validate_variants(&[], 0), Ok(()));

        let empty = [MaskVariant { terms: vec![] }];
        assert_eq!(
            validate_variants(&empty, 3),
            Err(SignalDetectionError::VariantTermCount { variant: 0 })
        );
        let cases = [
            (term(&[], 0.1, None), TermProblem::NoSignals),
            (term(&[3], 0.1, None), TermProblem::UnknownSignal),
            (term(&[0], 1.5, None), TermProblem::FloorOutOfRange),
            (term(&[0], 0.1, Some(0.0)), TermProblem::CeilingOutOfRange),
            (term(&[0], 0.3, Some(0.2)), TermProblem::CeilingBelowFloor),
        ];
        for (bad, problem) in cases {
            let variants = [
                MaskVariant {
                    terms: vec![term(&[0], 0.1, None)],
                },
                MaskVariant {
                    terms: vec![term(&[0], 0.1, None), bad],
                },
            ];
            assert_eq!(
                validate_variants(&variants, 3),
                Err(SignalDetectionError::TermInvalid {
                    variant: 1,
                    term: 1,
                    problem
                })
            );
        }
        let many = vec![ok[0].clone(); MAX_MASK_VARIANTS + 1];
        assert_eq!(
            validate_variants(&many, 3),
            Err(SignalDetectionError::TooManyVariants)
        );
        assert_eq!(
            validate_variants(&ok, MAX_VARIANT_SIGNALS + 1),
            Err(SignalDetectionError::TooManyVariantSignals)
        );
    }
}
