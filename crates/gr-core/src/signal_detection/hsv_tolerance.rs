use serde::{Deserialize, Serialize};
use specta::Type;

use super::SignalDetectionError;

/// Largest meaningful hue tolerance: half the colour wheel.
pub const MAX_HUE_TOLERANCE: u16 = 180;

/// Matches by hue with its own slack on saturation and brightness, for
/// saturated subtitle colours (red, yellow) whose RGB values swing with
/// anti-aliasing, translucent boxes and HDR tone-mapping while their hue holds.
///
/// Hue is undefined for greys, so it is compared only when both the signal
/// colour and the pixel carry some saturation; white or grey text should keep
/// the RGB tolerance instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct HsvTolerance {
    /// Hue distance in degrees on the colour wheel, `0..=180`.
    pub hue: u16,
    /// Saturation distance on the `0..=255` scale.
    pub saturation: u8,
    /// Brightness (`max(r, g, b)`) distance on the `0..=255` scale.
    pub value: u8,
}

/// An integer HSV triplet: hue in degrees `0..360`, saturation and value on
/// `0..=255`. Integer-only so every consumer (the gate, the preset editor's
/// TypeScript mirror) gets the same answer bit for bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hsv {
    /// Hue in degrees, `0..360`; `0` for greys.
    pub hue: u16,
    /// `255 · (max − min) / max`, truncated; `0` for black.
    pub saturation: u8,
    /// `max(r, g, b)`.
    pub value: u8,
}

impl Hsv {
    /// Converts an RGB triplet with integer arithmetic (divisions truncate).
    #[must_use]
    pub fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = i32::from(max - min);
        let saturation = if max == 0 {
            0
        } else {
            // `delta <= max`, so the quotient fits in a u8.
            (255 * delta / i32::from(max)) as u8
        };
        let hue = if delta == 0 {
            0
        } else {
            let (ri, gi, bi) = (i32::from(r), i32::from(g), i32::from(b));
            let raw = if max == r {
                60 * (gi - bi) / delta
            } else if max == g {
                120 + 60 * (bi - ri) / delta
            } else {
                240 + 60 * (ri - gi) / delta
            };
            raw.rem_euclid(360) as u16
        };
        Self {
            hue,
            saturation,
            value: max,
        }
    }
}

impl HsvTolerance {
    /// `true` when `pixel` is within this tolerance of `target`.
    #[must_use]
    #[inline]
    pub fn matches(&self, target: Hsv, pixel: Hsv) -> bool {
        if pixel.value.abs_diff(target.value) > self.value
            || pixel.saturation.abs_diff(target.saturation) > self.saturation
        {
            return false;
        }
        if target.saturation == 0 || pixel.saturation == 0 {
            return true;
        }
        let gap = pixel.hue.abs_diff(target.hue);
        gap.min(360 - gap) <= self.hue
    }

    pub(super) fn validate(&self) -> Result<(), SignalDetectionError> {
        if self.hue > MAX_HUE_TOLERANCE {
            return Err(SignalDetectionError::HueToleranceOutOfRange { hue: self.hue });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_uses_truncating_integer_arithmetic() {
        assert_eq!(
            Hsv::from_rgb(204, 73, 47),
            Hsv {
                hue: 9,
                saturation: 196,
                value: 204
            }
        );
        assert_eq!(Hsv::from_rgb(255, 255, 255).saturation, 0);
        assert_eq!(Hsv::from_rgb(0, 0, 0), Hsv::from_rgb(0, 0, 0));
        assert_eq!(Hsv::from_rgb(255, 0, 128).hue, 330);
        assert_eq!(Hsv::from_rgb(0, 255, 0).hue, 120);
        assert_eq!(Hsv::from_rgb(0, 0, 255).hue, 240);
    }

    #[test]
    fn hue_wraps_around_red() {
        let tolerance = HsvTolerance {
            hue: 15,
            saturation: 255,
            value: 255,
        };
        let red = Hsv::from_rgb(255, 0, 0);
        assert!(tolerance.matches(red, Hsv::from_rgb(255, 0, 40)));
        assert!(tolerance.matches(red, Hsv::from_rgb(255, 40, 0)));
        assert!(!tolerance.matches(red, Hsv::from_rgb(255, 200, 0)));
    }

    #[test]
    fn greys_skip_the_hue() {
        let tolerance = HsvTolerance {
            hue: 0,
            saturation: 10,
            value: 10,
        };
        let white = Hsv::from_rgb(250, 250, 250);
        assert!(tolerance.matches(white, Hsv::from_rgb(255, 252, 250)));
        assert!(!tolerance.matches(white, Hsv::from_rgb(255, 200, 200)));
    }

    #[test]
    fn hue_above_half_the_wheel_is_rejected() {
        let bad = HsvTolerance {
            hue: 181,
            saturation: 0,
            value: 0,
        };
        assert!(bad.validate().is_err());
    }
}
