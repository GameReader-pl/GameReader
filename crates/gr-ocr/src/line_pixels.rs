//! Pixel helpers shared by the pre-recognition line rules
//! ([`crate::speaker_color`], [`crate::line_appearance`]).
//!
//! Detection boxes come back in the *preprocessed* image's coordinates; these
//! helpers map them onto the raw capture, where colours survive.

use std::borrow::Cow;

use gr_core::SubtitleSignal;
use image::{DynamicImage, RgbaImage};

/// A channel difference above this from the estimated background is ink.
pub(crate) const INK_CHANNEL_DIFF: u8 = 64;

/// The raw capture as RGBA, borrowed when it already is.
pub(crate) fn as_rgba(raw: &DynamicImage) -> Cow<'_, RgbaImage> {
    match raw.as_rgba8() {
        Some(rgba) => Cow::Borrowed(rgba),
        None => Cow::Owned(raw.to_rgba8()),
    }
}

/// Factors mapping preprocessed coordinates onto `raw`, or `None` when either
/// image is empty.
pub(crate) fn raw_scale(raw: &RgbaImage, prepared_w: u32, prepared_h: u32) -> Option<(f64, f64)> {
    if prepared_w == 0 || prepared_h == 0 || raw.width() == 0 || raw.height() == 0 {
        return None;
    }
    Some((
        f64::from(raw.width()) / f64::from(prepared_w),
        f64::from(raw.height()) / f64::from(prepared_h),
    ))
}

/// A crop's box on the raw image, in whole pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Region {
    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) x1: u32,
    pub(crate) y1: u32,
}

impl Region {
    pub(crate) fn of(bbox: [f64; 4], (sx, sy): (f64, f64), img: &RgbaImage) -> Option<Self> {
        let clamp = |v: f64, max: u32| v.max(0.0).min(f64::from(max)) as u32;
        let region = Self {
            x0: clamp((bbox[0] * sx).floor(), img.width()),
            y0: clamp((bbox[1] * sy).floor(), img.height()),
            x1: clamp((bbox[2] * sx).ceil(), img.width()),
            y1: clamp((bbox[3] * sy).ceil(), img.height()),
        };
        (region.x1 > region.x0 && region.y1 > region.y0).then_some(region)
    }

    pub(crate) fn width(self) -> u32 {
        self.x1 - self.x0
    }

    pub(crate) fn height(self) -> u32 {
        self.y1 - self.y0
    }

    pub(crate) fn area(self) -> u64 {
        u64::from(self.width()) * u64::from(self.height())
    }
}

pub(crate) fn matches_any(signals: &[SubtitleSignal], r: u8, g: u8, b: u8) -> bool {
    // The shared matcher, so R/G/B and HSV tolerances apply here too.
    signals.iter().any(|s| s.matches(r, g, b))
}

pub(crate) fn is_ink(px: [u8; 3], background: [u8; 3]) -> bool {
    px.iter()
        .zip(background)
        .any(|(&c, bg)| c.abs_diff(bg) > INK_CHANNEL_DIFF)
}

/// Per-channel median of the box's outer ring — a detector box pads its text,
/// so the ring is mostly background even on a textured scene.
pub(crate) fn border_median(img: &RgbaImage, region: Region) -> [u8; 3] {
    let mut hist = [[0u32; 256]; 3];
    let mut count = 0u32;
    let mut add = |x: u32, y: u32| {
        let px = img.get_pixel(x, y).0;
        for (channel, value) in hist.iter_mut().zip(px) {
            channel[usize::from(value)] += 1;
        }
        count += 1;
    };
    for x in region.x0..region.x1 {
        add(x, region.y0);
        if region.y1 - 1 > region.y0 {
            add(x, region.y1 - 1);
        }
    }
    for y in region.y0 + 1..region.y1.saturating_sub(1) {
        add(region.x0, y);
        if region.x1 - 1 > region.x0 {
            add(region.x1 - 1, y);
        }
    }
    let half = count / 2;
    hist.map(|channel| {
        let mut seen = 0;
        channel
            .iter()
            .position(|&n| {
                seen += n;
                seen > half
            })
            .unwrap_or(0) as u8
    })
}
