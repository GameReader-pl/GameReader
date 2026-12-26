//! Colours of an HDR capture as the same picture would have in SDR.
//!
//! Preset authors sample subtitle colours from SDR screenshots, where the
//! game's white text is code 255. An HDR capture is tone-mapped so highlights
//! stay apart from the text, which recognition needs, and that puts the same
//! white well below 255. The colour rules (signal gate, hold fingerprint,
//! speaker colour, line appearance) therefore read a second image, with the
//! tone map undone; detection and recognition keep the tone-mapped one.
//!
//! How bright a game draws its text in HDR is the game's own setting and is
//! not reported anywhere, so a capture carries one map per plausible paper
//! white and the ROI's own signal colours pick the one that fits.

use std::fmt;
use std::sync::Arc;

use gr_core::{RoiPreset, SubtitleDetectionConfig};
use image::{DynamicImage, RgbaImage};

/// Tone-mapped code → SDR code, for text drawn at one paper white.
#[derive(Clone, PartialEq, Eq)]
pub struct SdrColorMap {
    paper_white_nits: u16,
    codes: [u8; 256],
}

impl SdrColorMap {
    /// `codes[c]` is the SDR code of tone-mapped code `c` when
    /// `paper_white_nits` is what SDR shows as 255.
    #[must_use]
    pub fn new(paper_white_nits: u16, codes: [u8; 256]) -> Self {
        Self {
            paper_white_nits,
            codes,
        }
    }

    /// The luminance this map treats as SDR white.
    #[must_use]
    pub fn paper_white_nits(&self) -> u16 {
        self.paper_white_nits
    }

    /// The SDR code of tone-mapped `code`.
    #[must_use]
    pub fn map(&self, code: u8) -> u8 {
        self.codes[usize::from(code)]
    }

    fn apply(&self, source: &RgbaImage, target: &mut RgbaImage) {
        let source = source.as_raw().as_chunks::<4>().0;
        let target = target.as_chunks_mut::<4>().0;
        for (&[r, g, b, a], out) in source.iter().zip(target) {
            *out = [self.map(r), self.map(g), self.map(b), a];
        }
    }
}

// Not derived: the derived impl would print all 256 codes.
impl fmt::Debug for SdrColorMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SdrColorMap")
            .field("paper_white_nits", &self.paper_white_nits)
            .finish_non_exhaustive()
    }
}

/// The colour maps of one HDR capture. Cheap to clone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdrColors {
    /// Map for the display's own SDR white: exact for SDR content.
    reference: Arc<SdrColorMap>,
    /// Maps for other paper whites, most common first.
    alternatives: Arc<[SdrColorMap]>,
}

impl SdrColors {
    /// `reference` is the display's SDR white; `alternatives` are tried in
    /// order when the ROI's signal colours are not found under it.
    #[must_use]
    pub fn new(reference: SdrColorMap, alternatives: Vec<SdrColorMap>) -> Self {
        Self {
            reference: Arc::new(reference),
            alternatives: alternatives.into(),
        }
    }

    /// `image` as an SDR capture of the desktop would show it.
    #[must_use]
    pub fn to_sdr(&self, image: &DynamicImage) -> DynamicImage {
        let source = crate::line_pixels::as_rgba(image);
        let mut target = source.as_ref().clone();
        self.reference.apply(&source, &mut target);
        DynamicImage::ImageRgba8(target)
    }

    /// The image `roi`'s colour rules must read instead of `crop`, or `None`
    /// when the ROI has no such rule.
    #[must_use]
    pub fn rule_colors(&self, crop: &DynamicImage, roi: &RoiPreset) -> Option<RuleColors> {
        let signal = roi
            .signal_detection
            .as_ref()
            .filter(|cfg| !cfg.signals.is_empty());
        if signal.is_none() && !roi.needs_raw_colors() {
            return None;
        }
        let reference = self.to_sdr(crop);
        let fitted = match signal {
            Some(cfg) if !crate::signal_mask::passes_fast(&reference, cfg) => {
                self.fit_alternative(crop, cfg)
            }
            _ => None,
        };
        Some(fitted.unwrap_or(RuleColors {
            image: reference,
            paper_white_nits: self.reference.paper_white_nits,
        }))
    }

    fn fit_alternative(
        &self,
        crop: &DynamicImage,
        cfg: &SubtitleDetectionConfig,
    ) -> Option<RuleColors> {
        let source = crate::line_pixels::as_rgba(crop);
        let mut target = DynamicImage::ImageRgba8(source.as_ref().clone());
        for map in self.alternatives.iter() {
            map.apply(&source, target.as_mut_rgba8()?);
            if crate::signal_mask::passes_fast(&target, cfg) {
                return Some(RuleColors {
                    image: target,
                    paper_white_nits: map.paper_white_nits,
                });
            }
        }
        None
    }
}

/// What the colour rules read for one HDR frame.
#[derive(Debug, Clone)]
pub struct RuleColors {
    /// The crop in SDR colours, same size as the capture.
    pub image: DynamicImage,
    /// The paper white the image was mapped for.
    pub paper_white_nits: u16,
}

#[cfg(test)]
mod tests;
