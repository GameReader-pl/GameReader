//! HDR → SDR conversion for captured FP16 (scRGB) frames.
//!
//! With Windows HDR on, the desktop is composed in linear scRGB where `1.0` is
//! 80 nits. Asking WGC/DXGI for BGRA8 makes the OS *clamp* at 1.0 rather than
//! tone-map, so subtitles drawn at a game's paper white — and any bright scene
//! behind them — collapse into the same flat 255 and OCR loses the glyph
//! edges. Capturing FP16 and mapping it here keeps highlights graded.
//!
//! The mapping is per channel through a 65 536-entry table indexed by the raw
//! half-float bit pattern, so a pixel costs three table reads. Hue shifts from
//! per-channel mapping are irrelevant to OCR.
//!
//! Preset colour rules are not: they expect SDR white at 255, which this curve
//! deliberately does not give them. They read the capture through
//! [`super::sdr_color_map`] instead.

use std::fmt;

use gr_ocr::SdrColors;
use image::RgbaImage;

use super::readback::ReadbackError;
use super::sdr_color_map;

/// scRGB reference: `1.0` in the composition surface is 80 nits.
const SCRGB_UNIT_NITS: f32 = 80.0;
/// Below this sRGB-encoded level (code 204) the curve is the identity, so
/// ordinary SDR content and dark scenes come out exactly as an SDR capture.
const KNEE: f32 = 0.8;
/// Bounds on the white point, relative to SDR white. The floor keeps the
/// shoulder from degenerating on displays that report a peak barely above SDR
/// white. The ceiling spends the few codes above the knee on the range where
/// text is drawn: beyond ~8x SDR white sits sun and specular glare, never a
/// subtitle, and grading it would squeeze paper white against its background.
const MIN_WHITE: f32 = 1.5;
const MAX_WHITE: f32 = 8.0;
/// Used when the display reports no usable peak luminance.
const FALLBACK_PEAK_NITS: f32 = 1_000.0;

/// HDR state of one display, as needed to map its scRGB frames to SDR.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HdrInfo {
    /// The "SDR content brightness" the user picked in Windows display settings.
    pub(crate) sdr_white_nits: f32,
    /// Display peak luminance (`DXGI_OUTPUT_DESC1::MaxLuminance`).
    pub(crate) peak_nits: f32,
}

/// FP16-bits → sRGB `u8` lookup table for one [`HdrInfo`].
#[derive(Clone)]
pub(crate) struct HdrToSdrLut {
    info: HdrInfo,
    table: Box<[u8]>,
    sdr_colors: SdrColors,
}

// Not derived: the derived impl would print all 65 536 table entries.
impl fmt::Debug for HdrToSdrLut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HdrToSdrLut")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

impl HdrToSdrLut {
    pub(crate) fn new(info: HdrInfo) -> Self {
        let sdr_white = if info.sdr_white_nits.is_finite() && info.sdr_white_nits > 0.0 {
            info.sdr_white_nits
        } else {
            SCRGB_UNIT_NITS
        };
        let peak = if info.peak_nits.is_finite() && info.peak_nits > 0.0 {
            info.peak_nits
        } else {
            FALLBACK_PEAK_NITS
        };
        let exposure = SCRGB_UNIT_NITS / sdr_white;
        let shoulder = Shoulder::for_display(sdr_white, peak);
        let table: Box<[u8]> = (0..=u16::MAX)
            .map(|bits| encode(f16_to_f32(bits) * exposure, shoulder))
            .collect();
        Self {
            info,
            table,
            sdr_colors: sdr_color_map::build(sdr_white, shoulder),
        }
    }

    /// How the colour rules read images converted with this table.
    pub(super) fn sdr_colors(&self) -> SdrColors {
        self.sdr_colors.clone()
    }

    /// The display state this table was built for.
    pub(crate) fn info(&self) -> HdrInfo {
        self.info
    }

    #[inline]
    fn map(&self, bits: u16) -> u8 {
        self.table[usize::from(bits)]
    }
}

/// Converts a mapped `R16G16B16A16_FLOAT` region to an opaque [`RgbaImage`].
pub(crate) fn rgba16f_to_rgba_image(
    src: &[u8],
    row_pitch: usize,
    width: u32,
    height: u32,
    lut: &HdrToSdrLut,
) -> Result<RgbaImage, ReadbackError> {
    if width == 0 || height == 0 {
        return Err(ReadbackError::ZeroExtent);
    }
    let width_usize = width as usize;
    let height_usize = height as usize;
    let src_row_len = width_usize
        .checked_mul(8)
        .ok_or(ReadbackError::ImageAllocation)?;
    if row_pitch < src_row_len {
        return Err(ReadbackError::PitchTooSmall { row_pitch, width });
    }
    let needed = row_pitch
        .checked_mul(height_usize - 1)
        .and_then(|bytes| bytes.checked_add(src_row_len))
        .ok_or(ReadbackError::ImageAllocation)?;
    if src.len() < needed {
        return Err(ReadbackError::SourceTooSmall {
            needed,
            actual: src.len(),
        });
    }
    let output_len = width_usize
        .checked_mul(4)
        .and_then(|row| row.checked_mul(height_usize))
        .ok_or(ReadbackError::ImageAllocation)?;
    let mut dst = Vec::with_capacity(output_len);
    for y in 0..height_usize {
        let row = &src[y * row_pitch..y * row_pitch + src_row_len];
        for pixel in row.as_chunks::<8>().0 {
            let channel = |i: usize| lut.map(u16::from_le_bytes([pixel[i], pixel[i + 1]]));
            dst.extend_from_slice(&[channel(0), channel(2), channel(4), u8::MAX]);
        }
    }
    RgbaImage::from_raw(width, height, dst).ok_or(ReadbackError::ImageAllocation)
}

/// Maps SDR-white-relative linear light to an sRGB-encoded byte.
pub(super) fn encode(linear: f32, shoulder: Shoulder) -> u8 {
    if linear.is_nan() || linear <= 0.0 {
        return 0;
    }
    (shoulder.apply(srgb_oetf(linear)) * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8
}

/// Highlight compression in sRGB-encoded space: identity up to [`KNEE`], then
/// `KNEE + (1 - KNEE) * ln(1 + a·(e - KNEE)) / ln(1 + a·(white - KNEE))`,
/// reaching exactly `1.0` at `white`. `a` is solved so the slope at the knee
/// is 1, keeping the curve C¹ and free of a visible band.
///
/// Encoded rather than linear space, because in linear light everything above
/// a high knee lands in the top couple dozen codes and is clipped again.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shoulder {
    white: f32,
    a: f32,
    norm: f32,
}

impl Shoulder {
    pub(super) fn for_display(sdr_white_nits: f32, peak_nits: f32) -> Self {
        let white = (peak_nits / sdr_white_nits).clamp(MIN_WHITE, MAX_WHITE);
        Self::new(srgb_oetf(white))
    }

    fn new(white: f32) -> Self {
        let span = 1.0 - KNEE;
        let range = white - KNEE;
        // h(a) = span·a − ln(1 + a·range): negative just above 0 (range > span),
        // positive for large a — one root, found by bisection in log space.
        let h = |a: f32| span * a - (a * range).ln_1p();
        let (mut low, mut high) = (1e-6_f32, 1e6_f32);
        for _ in 0..100 {
            let mid = (low * high).sqrt();
            if h(mid) < 0.0 {
                low = mid;
            } else {
                high = mid;
            }
        }
        let a = (low * high).sqrt();
        Self {
            white,
            a,
            norm: (a * range).ln_1p(),
        }
    }

    fn apply(self, encoded: f32) -> f32 {
        if encoded <= KNEE {
            encoded
        } else if encoded >= self.white {
            1.0
        } else {
            KNEE + (1.0 - KNEE) * (self.a * (encoded - KNEE)).ln_1p() / self.norm
        }
    }

    /// Inverse of [`Self::apply`]; `1.0` gives the white point.
    pub(super) fn invert(self, mapped: f32) -> f32 {
        if mapped <= KNEE {
            mapped
        } else {
            KNEE + ((mapped - KNEE) / (1.0 - KNEE) * self.norm).exp_m1() / self.a
        }
    }
}

/// sRGB transfer function. Above `1.0` the power segment simply continues,
/// which is what lets [`Shoulder`] see HDR highlights in encoded units.
pub(super) fn srgb_oetf(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

/// IEEE 754 binary16 → binary32, including subnormals, infinities and NaN.
fn f16_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1F);
    let mantissa = f32::from(bits & 0x03FF);
    match exponent {
        0 => sign * mantissa * 2f32.powi(-24),
        0x1F if mantissa == 0.0 => sign * f32::INFINITY,
        0x1F => f32::NAN,
        _ => sign * (1.0 + mantissa / 1024.0) * 2f32.powi(exponent - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: u16 = 0x3C00;
    const HALF: u16 = 0x3800;
    const NEG_ONE: u16 = 0xBC00;
    const INF: u16 = 0x7C00;
    const NAN: u16 = 0x7E00;

    fn lut() -> HdrToSdrLut {
        HdrToSdrLut::new(HdrInfo {
            sdr_white_nits: SCRGB_UNIT_NITS,
            peak_nits: 1_000.0,
        })
    }

    fn f32_to_f16_bits(value: f32) -> u16 {
        (0..=u16::MAX)
            .filter(|bits| f16_to_f32(*bits).is_finite())
            .min_by(|a, b| {
                (f16_to_f32(*a) - value)
                    .abs()
                    .total_cmp(&(f16_to_f32(*b) - value).abs())
            })
            .unwrap()
    }

    #[test]
    fn decodes_half_floats() {
        assert_eq!(f16_to_f32(0), 0.0);
        assert_eq!(f16_to_f32(ONE), 1.0);
        assert_eq!(f16_to_f32(HALF), 0.5);
        assert_eq!(f16_to_f32(NEG_ONE), -1.0);
        assert_eq!(f16_to_f32(0x4000), 2.0);
        assert_eq!(f16_to_f32(0x0001), 2f32.powi(-24));
        assert_eq!(f16_to_f32(0x7BFF), 65_504.0);
        assert_eq!(f16_to_f32(INF), f32::INFINITY);
        assert!(f16_to_f32(NAN).is_nan());
    }

    #[test]
    fn black_negative_and_nan_map_to_zero() {
        let lut = lut();
        assert_eq!(lut.map(0), 0);
        assert_eq!(lut.map(0x8000), 0, "negative zero");
        assert_eq!(
            lut.map(NEG_ONE),
            0,
            "scRGB allows negative out-of-gamut values"
        );
        assert_eq!(lut.map(NAN), 0);
        assert_eq!(lut.map(INF), 255);
    }

    #[test]
    fn shadows_and_midtones_match_a_plain_sdr_encode() {
        let lut = lut();
        assert_eq!(lut.map(HALF), (srgb_oetf(0.5) * 255.0).round() as u8);
    }

    #[test]
    fn sdr_white_stays_near_white_and_highlights_stay_graded() {
        let lut = lut();
        let sdr_white = lut.map(ONE);
        assert!(sdr_white >= 220, "SDR white mapped to {sdr_white}");
        // Paper white vs. a bright sky behind it: BGRA8 capture clamps both to
        // one flat 255; here they must stay clearly apart.
        let three = lut.map(f32_to_f16_bits(3.0));
        let six = lut.map(f32_to_f16_bits(6.0));
        assert!(three - sdr_white >= 8, "{sdr_white} vs {three}");
        assert!(six - three >= 5, "{three} vs {six}");
        assert!(six < 255);
        assert_eq!(lut.map(f32_to_f16_bits(MAX_WHITE)), 255);
    }

    #[test]
    fn curve_is_monotonic_over_positive_values() {
        let lut = lut();
        let mut previous = 0;
        for bits in 0..INF {
            let value = lut.map(bits);
            assert!(value >= previous, "non-monotonic at {bits:#06x}");
            previous = value;
        }
    }

    #[test]
    fn exposure_follows_the_sdr_white_level() {
        // At a 240-nit SDR white, desktop white is 3.0 in scRGB and must land
        // where 1.0 lands at the 80-nit reference.
        let bright = HdrToSdrLut::new(HdrInfo {
            sdr_white_nits: 240.0,
            peak_nits: 3_000.0,
        });
        assert_eq!(bright.map(f32_to_f16_bits(3.0)), lut().map(ONE));
        assert_eq!(bright.map(f32_to_f16_bits(1.5)), lut().map(HALF));
    }

    #[test]
    fn invalid_display_metadata_falls_back() {
        let lut = HdrToSdrLut::new(HdrInfo {
            sdr_white_nits: 0.0,
            peak_nits: f32::NAN,
        });
        assert_eq!(
            lut.map(HALF),
            self::lut().map(HALF),
            "a zero SDR white must fall back to the 80-nit reference, not divide by zero"
        );
    }

    #[test]
    fn shoulder_is_continuous_at_the_knee_and_reaches_white() {
        let shoulder = Shoulder::new(srgb_oetf(MAX_WHITE));
        assert_eq!(shoulder.apply(KNEE), KNEE);
        let step = 1e-3;
        assert!((shoulder.apply(KNEE + step) - (KNEE + step)).abs() < 1e-4);
        assert!((shoulder.apply(shoulder.white - 1e-4) - 1.0).abs() < 1e-3);
        assert_eq!(shoulder.apply(shoulder.white + 1.0), 1.0);
    }

    #[test]
    fn converts_rows_with_pitch_padding_and_forces_alpha() {
        let lut = lut();
        let pixel = |r: u16, g: u16, b: u16| {
            [r, g, b, 0]
                .into_iter()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        };
        let mut src = Vec::new();
        for _ in 0..2 {
            src.extend(pixel(0, HALF, ONE));
            src.extend(pixel(ONE, 0, 0));
            src.extend(pixel(HALF, HALF, HALF));
            src.extend([0xAA; 8]);
        }
        let image = rgba16f_to_rgba_image(&src, 32, 3, 2, &lut).unwrap();
        let (h, w) = (lut.map(HALF), lut.map(ONE));
        let row = [0, h, w, 255, w, 0, 0, 255, h, h, h, 255];
        assert_eq!(image.as_raw(), &[row, row].concat());
    }

    #[test]
    fn last_row_needs_no_trailing_pitch() {
        let src = vec![0; 32 + 8];
        assert!(rgba16f_to_rgba_image(&src, 32, 1, 2, &lut()).is_ok());
    }

    #[test]
    fn rejects_short_pitch_and_short_buffers() {
        let lut = lut();
        assert_eq!(
            rgba16f_to_rgba_image(&[0; 16], 15, 2, 1, &lut).unwrap_err(),
            ReadbackError::PitchTooSmall {
                row_pitch: 15,
                width: 2
            }
        );
        assert!(matches!(
            rgba16f_to_rgba_image(&[0; 8], 8, 1, 2, &lut).unwrap_err(),
            ReadbackError::SourceTooSmall { .. }
        ));
        assert_eq!(
            rgba16f_to_rgba_image(&[], 8, 0, 1, &lut).unwrap_err(),
            ReadbackError::ZeroExtent
        );
    }
}
