use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::SettingsError;

fn default_true() -> bool {
    true
}

/// One vertical band a recognised line may overlap to survive the gate.
///
/// Both fields are **fractions of the OCR image width**, never pixels. Pixels
/// are derived once at filter time (`image_w * ratio`), which makes a band
/// invariant to capture resolution and to any preprocessing rescale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct CenterLineBand {
    /// Left edge as a fraction of the image width, in `[0.0, 1.0]`.
    pub start_ratio: f32,
    /// Band width as a fraction of the image width, in `(0.0, 1.0]`.
    pub width_ratio: f32,
    /// Whether this band participates in the gate. Defaults to `true` so a
    /// hand-written `preset.json` can omit it. A disabled band is skipped by
    /// the predicate but preserved in the file, so an author can toggle it
    /// without re-typing the geometry.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl CenterLineBand {
    /// A band of `width_ratio` centred on the image — the common case for
    /// screen-centred subtitles.
    #[must_use]
    pub fn centered(width_ratio: f32) -> Self {
        Self {
            start_ratio: (1.0 - width_ratio) / 2.0,
            width_ratio,
            enabled: true,
        }
    }
}

/// The width of a new band: 45–55% of the area, a narrow start around the
/// centre that the author widens to the subtitles. The preset editor's new band
/// mirrors it.
const DEFAULT_BAND_WIDTH_RATIO: f32 = 0.1;

impl Default for CenterLineBand {
    fn default() -> Self {
        Self::centered(DEFAULT_BAND_WIDTH_RATIO)
    }
}

/// A ROI can declare vertical bands that a recognised line must horizontally
/// overlap to be kept. Text-shaped gates (length, confidence) cannot separate
/// subtitles from HUD text rendered in the same region, but horizontal
/// position can. With no enabled bands the gate is inactive and every line
/// passes through untouched.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct CenterLineFilter {
    /// Bands contributing to the gate, in authoring order. Unbounded.
    #[serde(default)]
    pub bands: Vec<CenterLineBand>,
}

impl CenterLineFilter {
    /// `true` when at least one band is enabled. An inactive filter is a no-op
    /// — the predicate keeps every line.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.bands.iter().any(|b| b.enabled)
    }

    /// Validates every band's geometry, enabled or not, so a disabled band
    /// cannot carry values that would misbehave once re-enabled. Returns the
    /// first violation as a [`SettingsError`].
    pub fn validate(&self) -> Result<(), SettingsError> {
        for (index, band) in self.bands.iter().enumerate() {
            let finite = band.start_ratio.is_finite() && band.width_ratio.is_finite();
            let in_range = (0.0..=1.0).contains(&band.start_ratio)
                && band.width_ratio > 0.0
                && band.width_ratio <= 1.0;
            let inside = band.start_ratio + band.width_ratio <= 1.0;
            if !(finite && in_range && inside) {
                return Err(SettingsError::RoiCenterLineBandInvalid { index });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band(start_ratio: f32, width_ratio: f32) -> CenterLineBand {
        CenterLineBand {
            start_ratio,
            width_ratio,
            enabled: true,
        }
    }

    fn filter(bands: Vec<CenterLineBand>) -> CenterLineFilter {
        CenterLineFilter { bands }
    }

    #[test]
    fn centered_computes_symmetric_start() {
        let b = CenterLineBand::centered(0.5);
        assert_eq!(b.start_ratio, 0.25);
        assert_eq!(b.width_ratio, 0.5);
        assert!(b.enabled);
    }

    #[test]
    fn default_band_covers_45_to_55_percent() {
        let b = CenterLineBand::default();
        assert!(b.enabled);
        assert!(
            (b.start_ratio - 0.45).abs() < 1e-6,
            "start {}",
            b.start_ratio
        );
        assert!(
            (b.start_ratio + b.width_ratio - 0.55).abs() < 1e-6,
            "end {}",
            b.start_ratio + b.width_ratio
        );
    }

    #[test]
    fn default_filter_is_inactive() {
        assert!(CenterLineFilter::default().bands.is_empty());
        assert!(!CenterLineFilter::default().is_active());
    }

    #[test]
    fn is_active_tracks_enabled_bands() {
        assert!(!filter(vec![]).is_active());
        let mut disabled = band(0.0, 0.5);
        disabled.enabled = false;
        assert!(!filter(vec![disabled.clone()]).is_active());
        assert!(filter(vec![disabled, band(0.5, 0.5)]).is_active());
    }

    #[test]
    fn round_trips_zero_one_and_four_bands() {
        for bands in [
            vec![],
            vec![band(0.25, 0.5)],
            vec![
                band(0.0, 0.2),
                band(0.25, 0.2),
                band(0.5, 0.2),
                band(0.75, 0.25),
            ],
        ] {
            let f = filter(bands);
            let json = serde_json::to_string(&f).unwrap();
            let back: CenterLineFilter = serde_json::from_str(&json).unwrap();
            assert_eq!(f, back);
        }
    }

    #[test]
    fn round_trips_mixed_enabled_flags() {
        let mut off = band(0.0, 0.3);
        off.enabled = false;
        let f = filter(vec![off, band(0.5, 0.3)]);
        let back: CenterLineFilter = serde_json::from_str(&serde_json::to_string(&f).unwrap())
            .expect("mixed enabled round-trips");
        assert_eq!(f, back);
        assert!(back.is_active());
    }

    #[test]
    fn missing_enabled_deserializes_as_true() {
        let json = r#"{"bands":[{"start_ratio":0.25,"width_ratio":0.5}]}"#;
        let f: CenterLineFilter = serde_json::from_str(json).unwrap();
        assert!(f.bands[0].enabled);
        assert!(f.is_active());
    }

    #[test]
    fn missing_bands_deserializes_as_empty() {
        let f: CenterLineFilter = serde_json::from_str("{}").unwrap();
        assert!(f.bands.is_empty());
    }

    #[test]
    fn validate_accepts_valid_geometry() {
        assert!(filter(vec![band(0.0, 1.0)]).validate().is_ok());
        // start + width == 1.0 exactly is in bounds.
        assert!(filter(vec![band(0.5, 0.5)]).validate().is_ok());
        assert!(filter(vec![]).validate().is_ok());
    }

    #[test]
    fn validate_checks_disabled_bands_too() {
        let mut b = band(0.9, 0.5);
        b.enabled = false;
        assert!(filter(vec![b]).validate().is_err());
    }

    #[test]
    fn validate_rejects_out_of_range_geometry() {
        let cases = [
            band(-0.1, 0.5),
            band(1.1, 0.5),
            band(0.0, 0.0),
            band(0.0, -0.5),
            band(0.0, 1.5),
            band(0.8, 0.5),
            band(f32::NAN, 0.5),
            band(0.0, f32::INFINITY),
        ];
        for b in cases {
            assert!(
                filter(vec![b.clone()]).validate().is_err(),
                "expected {b:?} to fail validation"
            );
        }
    }

    #[test]
    fn validate_reports_the_offending_index() {
        let f = filter(vec![band(0.0, 0.2), band(0.9, 0.5)]);
        assert!(matches!(
            f.validate(),
            Err(SettingsError::RoiCenterLineBandInvalid { index: 1 })
        ));
    }
}
