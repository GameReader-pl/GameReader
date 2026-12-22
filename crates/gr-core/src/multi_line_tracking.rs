use serde::{Deserialize, Serialize};
use specta::Type;

use crate::settings::SettingsError;

/// Upper bound on [`MultiLineTracking::coalesce_frames`]. Coalescing costs one
/// capture interval of latency per frame, so a large value is always a
/// misconfiguration rather than a tuning choice.
pub const COALESCE_FRAMES_MAX: u8 = 10;
/// Inclusive bounds on [`MultiLineTracking::forget_frames`]. Zero would forget
/// a line the instant OCR missed it once, replaying it on the next frame.
pub const FORGET_FRAMES_MIN: u8 = 1;
/// Upper bound on [`MultiLineTracking::forget_frames`].
pub const FORGET_FRAMES_MAX: u8 = 60;

fn default_coalesce_frames() -> u8 {
    0
}

fn default_forget_frames() -> u8 {
    5
}

/// Per-ROI opt-in to tracking each visual subtitle line separately instead of
/// joining every line of the region into one subtitle.
///
/// A region that shows two speakers' lines at once (or a line that stays while
/// the line under it changes) is one subtitle to the joined pipeline and
/// therefore matches nothing in the pack. With tracking on, lines are followed
/// across frames **by text similarity rather than by position**, so a line that
/// shifts up or down as the on-screen set changes is recognised as the same
/// line and never plays twice.
///
/// Both knobs are counted in **capture frames**, not milliseconds, so they stay
/// meaningful when `OcrSettings::capture_interval` or adaptive backoff changes
/// the tick rate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MultiLineTracking {
    /// Extra frames a newly-appeared line waits before it is emitted.
    ///
    /// Defaults to `0`, skipping configurable grouping delay. Each frame costs
    /// a full `capture_interval` before the clip starts. The live OCR adapter
    /// still confirms short boxed readings for one extra capture so a weak
    /// first reading cannot select the wrong clip. Pending one-capture captions
    /// are released when they disappear or a different candidate replaces them.
    ///
    /// Raising it groups lines that appear within that many frames of each
    /// other into one emission. That only matters when OCR sees the halves of
    /// a **word-wrapped** line in *different* capture frames — a game draws the
    /// whole subtitle block at once, so both boxes normally land in the same
    /// frame and group anyway. Set it to `1` if a fade-in
    /// or a marginal detection is splitting wrapped lines, which shows up as a
    /// pair of `subtitle not in pack` lines for the two halves.
    #[serde(default = "default_coalesce_frames")]
    pub coalesce_frames: u8,
    /// Frames a tracked line may be absent from the OCR output before it is
    /// forgotten.
    ///
    /// Absorbs OCR flicker: a line the recogniser misses for a frame or two is
    /// still the same line when it comes back, so it does not replay. Once
    /// forgotten, the same text is a genuinely new line and may play again.
    /// Defaults to `5`, matching the FSM's disappear grace.
    #[serde(default = "default_forget_frames")]
    pub forget_frames: u8,
}

impl Default for MultiLineTracking {
    fn default() -> Self {
        Self {
            coalesce_frames: default_coalesce_frames(),
            forget_frames: default_forget_frames(),
        }
    }
}

impl MultiLineTracking {
    /// Validates both frame counts against their documented bounds. Returns the
    /// first violation as a [`SettingsError::RoiMultiLineInvalid`] naming the
    /// offending field.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if self.coalesce_frames > COALESCE_FRAMES_MAX {
            return Err(SettingsError::RoiMultiLineInvalid {
                field: "coalesce_frames",
            });
        }
        if !(FORGET_FRAMES_MIN..=FORGET_FRAMES_MAX).contains(&self.forget_frames) {
            return Err(SettingsError::RoiMultiLineInvalid {
                field: "forget_frames",
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_emits_without_waiting() {
        // Latency-first: no coalescing by default, so a multi-line ROI is never
        // slower than the joined FSM at its own `stable_frames: 0` default.
        let d = MultiLineTracking::default();
        assert_eq!(d.coalesce_frames, 0);
        assert_eq!(d.forget_frames, 5);
        assert!(d.validate().is_ok());
    }

    #[test]
    fn missing_fields_deserialize_to_the_defaults() {
        // A hand-written `preset.json` may enable tracking without tuning it.
        let t: MultiLineTracking = serde_json::from_str("{}").unwrap();
        assert_eq!(t, MultiLineTracking::default());
    }

    #[test]
    fn round_trips_through_json() {
        let t = MultiLineTracking {
            coalesce_frames: 3,
            forget_frames: 12,
        };
        let back: MultiLineTracking =
            serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(t, back);
    }

    #[test]
    fn coalescing_can_be_opted_into() {
        // The opt-in direction: buy wrap safety for one capture interval of
        // latency, for a game whose fade-in staggers the halves of a wrapped
        // line across frames.
        let t = MultiLineTracking {
            coalesce_frames: 1,
            ..MultiLineTracking::default()
        };
        assert!(t.validate().is_ok());
    }

    #[test]
    fn coalesce_frames_above_max_fails() {
        let t = MultiLineTracking {
            coalesce_frames: COALESCE_FRAMES_MAX + 1,
            ..MultiLineTracking::default()
        };
        assert!(matches!(
            t.validate(),
            Err(SettingsError::RoiMultiLineInvalid { field }) if field == "coalesce_frames"
        ));
    }

    #[test]
    fn zero_forget_frames_fails() {
        let t = MultiLineTracking {
            forget_frames: 0,
            ..MultiLineTracking::default()
        };
        assert!(matches!(
            t.validate(),
            Err(SettingsError::RoiMultiLineInvalid { field }) if field == "forget_frames"
        ));
    }

    #[test]
    fn forget_frames_above_max_fails() {
        let t = MultiLineTracking {
            forget_frames: FORGET_FRAMES_MAX + 1,
            ..MultiLineTracking::default()
        };
        assert!(t.validate().is_err());
    }

    #[test]
    fn bounds_are_inclusive() {
        for t in [
            MultiLineTracking {
                coalesce_frames: COALESCE_FRAMES_MAX,
                forget_frames: FORGET_FRAMES_MIN,
            },
            MultiLineTracking {
                coalesce_frames: 0,
                forget_frames: FORGET_FRAMES_MAX,
            },
        ] {
            assert!(t.validate().is_ok(), "expected {t:?} to validate");
        }
    }
}
