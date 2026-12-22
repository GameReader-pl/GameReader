use gr_core::SubtitleDetectionConfig;
use image::DynamicImage;

use super::{HoldMatch, InkAnchor, InkProfile, InkRule, Region, BUCKETS, MIN_INK};

// Keep sparse readings for miss diagnostics. Only a real detection can turn
// a sufficiently dense reading into an owned anchor for future frames.
pub(crate) struct SignalProfile<'cfg> {
    cfg: &'cfg SubtitleDetectionConfig,
    profile: InkProfile,
    width: u32,
    height: u32,
}

impl<'cfg> SignalProfile<'cfg> {
    pub(crate) fn new(img: &DynamicImage, cfg: &'cfg SubtitleDetectionConfig) -> Option<Self> {
        if cfg.signals.is_empty() || img.width() == 0 || img.height() == 0 {
            return None;
        }
        Some(Self {
            cfg,
            profile: measure(img, cfg),
            width: img.width(),
            height: img.height(),
        })
    }

    pub(crate) fn compare(&self, anchor: &InkAnchor) -> Option<HoldMatch> {
        if !matches!(&anchor.rule, InkRule::Signal(cfg) if cfg == self.cfg) {
            return None;
        }
        if (anchor.w, anchor.h) != (self.width, self.height) {
            return Some(HoldMatch::Resized {
                was: (anchor.w, anchor.h),
                now: (self.width, self.height),
            });
        }
        Some(anchor.compare_profile(&self.profile))
    }

    pub(crate) fn into_anchor(self) -> Option<InkAnchor> {
        (self.profile.total >= MIN_INK).then(|| InkAnchor {
            rule: InkRule::Signal(self.cfg.clone()),
            profile: self.profile,
            w: self.width,
            h: self.height,
        })
    }
}

pub(super) fn measure(img: &DynamicImage, cfg: &SubtitleDetectionConfig) -> InkProfile {
    if let (DynamicImage::ImageRgba8(rgba), [signal]) = (img, cfg.signals.as_slice()) {
        if cfg.is_legacy() {
            let width = rgba.width() as usize;
            let height = rgba.height() as usize;
            let mut profile = InkProfile {
                columns: [0; BUCKETS],
                rows: [0; BUCKETS],
                total: 0,
            };
            // Each scan covers the entire image. Hoist the rule selection and
            // row bucket out of the inner loop, keeping alpha irrelevant.
            for (y, row) in rgba
                .as_raw()
                .chunks_exact(width * 4)
                .take(height)
                .enumerate()
            {
                let cy = y * BUCKETS / height;
                for (x, &[r, g, b, _]) in row.as_chunks::<4>().0.iter().enumerate() {
                    if signal.matches_cube(r, g, b) {
                        profile.columns[x * BUCKETS / width] += 1;
                        profile.rows[cy] += 1;
                        profile.total += 1;
                    }
                }
            }
            return profile;
        }
    }
    super::profile_matching(img, Region::whole(img.width(), img.height()), |r, g, b| {
        crate::signal_mask::is_ink(cfg, r, g, b)
    })
}

#[cfg(test)]
mod tests;
