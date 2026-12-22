use serde::{Deserialize, Serialize};
use specta::Type;

use super::SignalDetectionError;

/// Largest neighbourhood an outline is searched in, in pixels.
pub const MAX_OUTLINE_RADIUS: u8 = 3;

/// "This is text, not a flat patch": a pixel of the signal colour counts only
/// when an outline (or shadow) pixel lies within `radius` of it. Most games
/// draw subtitles with an outline or drop shadow; a bright sky or a white menu
/// of the same colour has none, so requiring one keeps those from passing.
///
/// The outline is the colour `color ± tolerance` when `color` is set, and
/// otherwise any neighbour whose brightness differs by at least
/// `min_contrast`. Read only by the signal mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct OutlineRule {
    /// Outline colour; `None` accepts any contrasting neighbour.
    #[serde(default)]
    pub color: Option<[u8; 3]>,
    /// Per-channel tolerance of `color`.
    #[serde(default)]
    pub tolerance: u8,
    /// Minimum brightness difference (see [`luma`]) when `color` is unset.
    #[serde(default)]
    pub min_contrast: u8,
    /// Search radius, `1..=3` pixels (a square neighbourhood).
    pub radius: u8,
}

/// Integer brightness, `(77 r + 150 g + 29 b) >> 8` (BT.601 weights).
#[must_use]
#[inline]
pub fn luma(r: u8, g: u8, b: u8) -> u8 {
    // The weights sum to 256, so the result never exceeds 255.
    ((77 * u32::from(r) + 150 * u32::from(g) + 29 * u32::from(b)) >> 8) as u8
}

impl OutlineRule {
    /// `true` when `neighbour` is an outline pixel for `centre`.
    #[must_use]
    #[inline]
    pub fn is_outline(&self, centre: [u8; 3], neighbour: [u8; 3]) -> bool {
        match self.color {
            Some([or, og, ob]) => {
                let [r, g, b] = neighbour;
                r.abs_diff(or) <= self.tolerance
                    && g.abs_diff(og) <= self.tolerance
                    && b.abs_diff(ob) <= self.tolerance
            }
            None => {
                let [cr, cg, cb] = centre;
                let [nr, ng, nb] = neighbour;
                luma(cr, cg, cb).abs_diff(luma(nr, ng, nb)) >= self.min_contrast
            }
        }
    }

    pub(super) fn validate(&self) -> Result<(), SignalDetectionError> {
        if !(1..=MAX_OUTLINE_RADIUS).contains(&self.radius) {
            return Err(SignalDetectionError::OutlineRadiusOutOfRange {
                radius: self.radius,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_outline_compares_brightness() {
        let rule = OutlineRule {
            color: None,
            tolerance: 0,
            min_contrast: 100,
            radius: 1,
        };
        assert_eq!(luma(255, 255, 255), 255);
        assert!(rule.is_outline([255, 255, 255], [20, 20, 20]));
        assert!(!rule.is_outline([255, 255, 255], [200, 200, 200]));
    }

    #[test]
    fn colour_outline_uses_its_own_box() {
        let rule = OutlineRule {
            color: Some([0, 0, 0]),
            tolerance: 10,
            min_contrast: 0,
            radius: 2,
        };
        assert!(rule.is_outline([255, 255, 255], [8, 10, 0]));
        assert!(!rule.is_outline([255, 255, 255], [11, 0, 0]));
    }

    #[test]
    fn radius_must_be_one_to_three() {
        for radius in [0, 4] {
            let rule = OutlineRule {
                color: None,
                tolerance: 0,
                min_contrast: 0,
                radius,
            };
            assert!(rule.validate().is_err(), "radius {radius}");
        }
    }
}
