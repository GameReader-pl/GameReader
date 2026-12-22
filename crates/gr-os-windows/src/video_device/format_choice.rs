//! Picks which of a device's advertised modes to open.
//!
//! Capture cards advertise dozens of modes (every resolution × frame rate ×
//! pixel format). OCR wants enough pixels to read subtitles, a frame rate above
//! its own capture cadence, and no decoder if one can be avoided.

use super::frame::PixelFormat;

/// Area beyond which more pixels stop helping OCR. Above it the smallest
/// mode wins, so a 4K-capable card is opened at 1080p instead of decoding 4K.
const ENOUGH_AREA: u64 = 1920 * 1080;

/// A mode slower than this lags behind the OCR capture cadence.
const MIN_FPS_MILLI: u32 = 10_000;

/// One advertised device mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mode {
    /// Index in the device's native media type list.
    pub index: u32,
    pub width: u32,
    pub height: u32,
    /// Frames per second × 1000.
    pub fps_milli: u32,
    /// Set when the frames can be read without a decoder.
    pub native: Option<PixelFormat>,
}

impl Mode {
    fn area(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// Preference order: enough pixels, then a usable frame rate, then no
/// decoder, then the smallest frame above [`ENOUGH_AREA`], then the highest
/// frame rate.
pub(crate) fn choose_mode(modes: &[Mode]) -> Option<Mode> {
    modes
        .iter()
        .filter(|mode| mode.width > 0 && mode.height > 0)
        .max_by_key(|mode| {
            (
                mode.area().min(ENOUGH_AREA),
                mode.fps_milli >= MIN_FPS_MILLI,
                mode.native.is_some(),
                std::cmp::Reverse(mode.area()),
                mode.fps_milli,
            )
        })
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(index: u32, width: u32, height: u32, fps: u32, native: bool) -> Mode {
        Mode {
            index,
            width,
            height,
            fps_milli: fps * 1000,
            native: native.then_some(PixelFormat::Nv12),
        }
    }

    #[test]
    fn prefers_full_hd_over_smaller_modes() {
        let modes = [mode(0, 1280, 720, 60, true), mode(1, 1920, 1080, 30, true)];
        assert_eq!(choose_mode(&modes).unwrap().index, 1);
    }

    #[test]
    fn does_not_open_4k_when_full_hd_is_offered() {
        let modes = [mode(0, 3840, 2160, 30, true), mode(1, 1920, 1080, 30, true)];
        assert_eq!(choose_mode(&modes).unwrap().index, 1);
    }

    #[test]
    fn avoids_a_decoder_at_equal_size_and_usable_rate() {
        let modes = [
            mode(0, 1920, 1080, 60, false),
            mode(1, 1920, 1080, 30, true),
        ];
        assert_eq!(choose_mode(&modes).unwrap().index, 1);
    }

    #[test]
    fn decodes_rather_than_reading_a_slideshow() {
        // Cheap USB grabbers: 1080p YUY2 at 5 fps, MJPG at 60 fps.
        let modes = [mode(0, 1920, 1080, 5, true), mode(1, 1920, 1080, 60, false)];
        assert_eq!(choose_mode(&modes).unwrap().index, 1);
    }

    #[test]
    fn highest_rate_breaks_ties() {
        let modes = [mode(0, 1920, 1080, 30, true), mode(1, 1920, 1080, 60, true)];
        assert_eq!(choose_mode(&modes).unwrap().index, 1);
    }

    #[test]
    fn no_usable_modes_yields_none() {
        assert_eq!(choose_mode(&[]), None);
        assert_eq!(choose_mode(&[mode(0, 0, 0, 30, true)]), None);
    }
}
