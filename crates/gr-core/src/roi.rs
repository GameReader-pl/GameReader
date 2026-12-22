use serde::{Deserialize, Serialize};
use specta::Type;

/// A rectangle in normalized `[0, 1]` coordinates relative to its authoring frame.
///
/// `width` and `height` may be negative — a reversed box is treated as a
/// selection-from-the-other-corner by `clamp_to_unit`, which takes min/max.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct RoiRect {
    /// Left edge in normalized authoring-frame coordinates.
    pub x: f64,
    /// Top edge in normalized authoring-frame coordinates.
    pub y: f64,
    /// Box width; may be negative (see type docs).
    pub width: f64,
    /// Box height; may be negative (see type docs).
    pub height: f64,
}

/// A rectangle in actual pixel coordinates for the chosen capture target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PixelRect {
    /// Left edge in physical pixels of the capture target.
    pub x: i32,
    /// Top edge in physical pixels of the capture target.
    pub y: i32,
    /// Width in physical pixels (always ≥ 1 after clamping).
    pub width: u32,
    /// Height in physical pixels (always ≥ 1 after clamping).
    pub height: u32,
}

impl RoiRect {
    /// Normalises a (possibly negative-extent) box into `[0, 1]` coordinates,
    /// clamping out-of-range values. Returns a rect with non-negative
    /// `width`/`height`.
    pub fn clamp_to_unit(&self) -> Self {
        let x_min = self.x.min(self.x + self.width).clamp(0.0, 1.0);
        let x_max = self.x.max(self.x + self.width).clamp(0.0, 1.0);
        let y_min = self.y.min(self.y + self.height).clamp(0.0, 1.0);
        let y_max = self.y.max(self.y + self.height).clamp(0.0, 1.0);
        Self {
            x: x_min,
            y: y_min,
            width: x_max - x_min,
            height: y_max - y_min,
        }
    }

    /// Projects the normalized box into physical pixel coordinates for a
    /// target frame of `actual_w × actual_h`. Result is always contained
    /// within the target frame and ≥ 1 px wide/tall.
    pub fn scale_to(&self, actual_w: u32, actual_h: u32) -> PixelRect {
        let clamped = self.clamp_to_unit();
        clamp_into_target(
            clamped.x * actual_w as f64,
            clamped.y * actual_h as f64,
            clamped.width * actual_w as f64,
            clamped.height * actual_h as f64,
            actual_w,
            actual_h,
        )
    }
}

pub(crate) fn clamp_into_target(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    target_w: u32,
    target_h: u32,
) -> PixelRect {
    let (x, width) = clamp_axis(x, width, target_w);
    let (y, height) = clamp_axis(y, height, target_h);
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

fn clamp_axis(origin: f64, extent: f64, target: u32) -> (i32, u32) {
    if target == 0 {
        return (0, 0);
    }
    let origin = origin.round().clamp(0.0, target.saturating_sub(1) as f64) as i32;
    let remaining = target.saturating_sub(origin.max(0) as u32);
    let extent = extent.round().max(1.0).min(remaining as f64) as u32;
    (origin, extent)
}

#[cfg(test)]
mod tests {
    use super::RoiRect;

    #[test]
    fn clamp_to_unit_normalizes_positive_box() {
        let r = RoiRect {
            x: 0.1,
            y: 0.2,
            width: 0.3,
            height: 0.4,
        };
        let c = r.clamp_to_unit();
        assert!((c.x - 0.1).abs() < 1e-9);
        assert!((c.y - 0.2).abs() < 1e-9);
        assert!((c.width - 0.3).abs() < 1e-9);
        assert!((c.height - 0.4).abs() < 1e-9);
    }

    #[test]
    fn clamp_to_unit_normalizes_negative_box() {
        let r = RoiRect {
            x: 0.5,
            y: 0.5,
            width: -0.2,
            height: -0.1,
        };
        let c = r.clamp_to_unit();
        assert_eq!(c.x, 0.3);
        assert_eq!(c.y, 0.4);
        assert!((c.width - 0.2).abs() < 1e-9);
        assert!((c.height - 0.1).abs() < 1e-9);
    }

    #[test]
    fn clamp_to_unit_caps_out_of_range() {
        let r = RoiRect {
            x: -0.5,
            y: 0.5,
            width: 2.0,
            height: 0.2,
        };
        let c = r.clamp_to_unit();
        assert_eq!(c.x, 0.0);
        assert_eq!(c.y, 0.5);
        // The box starts at -0.5 and extends to +1.5; clamping to [0, 1] gives
        // a fully-spanning width of 1.0.
        assert!((c.width - 1.0).abs() < 1e-9);
        assert!((c.height - 0.2).abs() < 1e-9);
    }

    #[test]
    fn scale_to_pixel_rect_rounds() {
        let r = RoiRect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        };
        let p = r.scale_to(1920, 1080);
        assert_eq!(p.x, 0);
        assert_eq!(p.y, 0);
        assert_eq!(p.width, 1920);
        assert_eq!(p.height, 1080);
    }
}
