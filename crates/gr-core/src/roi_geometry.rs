use serde::{Deserialize, Serialize};
use specta::Type;

use crate::roi::clamp_into_target;
use crate::{PixelRect, RoiRect, UiScale};

/// Authoring-frame pixel dimensions a normalized ROI was authored against.
/// Required for [`RoiGeometry::Anchored`] so the runtime can scale the ROI
/// uniformly across aspect-ratio-changing target resolutions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ReferenceFrame {
    /// Authoring-frame width in pixels.
    pub width: u32,
    /// Authoring-frame height in pixels.
    pub height: u32,
}

/// Anchor point of an [`RoiGeometry::Anchored`] box on the target frame.
/// Used to keep the box pinned to a specific edge / corner across aspect
/// ratios.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RoiAnchor {
    /// Top-left corner of the frame.
    TopLeft,
    /// Top edge, horizontally centred.
    TopCenter,
    /// Top-right corner of the frame.
    TopRight,
    /// Left edge, vertically centred.
    CenterLeft,
    /// Geometric centre of the frame.
    Center,
    /// Right edge, vertically centred.
    CenterRight,
    /// Bottom-left corner of the frame.
    BottomLeft,
    /// Bottom edge, horizontally centred.
    BottomCenter,
    /// Bottom-right corner of the frame.
    BottomRight,
}

impl RoiAnchor {
    /// Returns the normalized `(x, y)` of this anchor in `[0, 1] × [0, 1]`.
    #[must_use]
    pub const fn unit(self) -> (f64, f64) {
        match self {
            Self::TopLeft => (0.0, 0.0),
            Self::TopCenter => (0.5, 0.0),
            Self::TopRight => (1.0, 0.0),
            Self::CenterLeft => (0.0, 0.5),
            Self::Center => (0.5, 0.5),
            Self::CenterRight => (1.0, 0.5),
            Self::BottomLeft => (0.0, 1.0),
            Self::BottomCenter => (0.5, 1.0),
            Self::BottomRight => (1.0, 1.0),
        }
    }

    /// Infers an anchor from a [`RoiRect`]'s center, bucketing each axis
    /// into thirds. Used when a pack author did not specify an anchor.
    #[must_use]
    pub fn infer(rect: &RoiRect) -> Self {
        let rect = rect.clamp_to_unit();
        let horizontal = axis_position(rect.x + rect.width / 2.0);
        let vertical = axis_position(rect.y + rect.height / 2.0);
        match (vertical, horizontal) {
            (AxisPosition::Start, AxisPosition::Start) => Self::TopLeft,
            (AxisPosition::Start, AxisPosition::Center) => Self::TopCenter,
            (AxisPosition::Start, AxisPosition::End) => Self::TopRight,
            (AxisPosition::Center, AxisPosition::Start) => Self::CenterLeft,
            (AxisPosition::Center, AxisPosition::Center) => Self::Center,
            (AxisPosition::Center, AxisPosition::End) => Self::CenterRight,
            (AxisPosition::End, AxisPosition::Start) => Self::BottomLeft,
            (AxisPosition::End, AxisPosition::Center) => Self::BottomCenter,
            (AxisPosition::End, AxisPosition::End) => Self::BottomRight,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AxisPosition {
    Start,
    Center,
    End,
}

fn axis_position(value: f64) -> AxisPosition {
    if value < 1.0 / 3.0 {
        AxisPosition::Start
    } else if value > 2.0 / 3.0 {
        AxisPosition::End
    } else {
        AxisPosition::Center
    }
}

/// Strategy for projecting a normalized [`RoiRect`] into the target frame's
/// pixel coordinates. `Stretch` (default) preserves aspect ratio per axis —
/// the historical behaviour. `Anchored` scales uniformly around a chosen
/// anchor so the ROI stays pinned to the same screen position across
/// aspect-ratio changes, or keeps its reference pixel size when the game's
/// interface does not scale ([`UiScale::Fixed`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RoiGeometry {
    /// Independent stretch on each axis (legacy behaviour).
    #[default]
    Stretch,
    /// Uniform min-axis scale around an anchor point. `anchor = None`
    /// infers one of the 9 anchors from the rect's center.
    Anchored {
        /// Authoring frame the normalized coordinates were drawn against.
        reference: ReferenceFrame,
        /// Anchor point on the target frame. `None` ⇒ [`RoiAnchor::infer`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<RoiAnchor>,
        /// How the game's interface follows resolution. `None` ⇒
        /// [`UiScale::WithResolution`], so presets without the field keep
        /// their projection byte for byte. Omitted from JSON when unset; an
        /// app predating the field ignores it and scales with resolution.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ui_scale: Option<UiScale>,
    },
}

/// A normalized ROI plus its geometry — the runtime-ready pair consumed by
/// [`Self::to_pixels`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoiSpec {
    /// Normalized authoring-frame rectangle.
    pub rect: RoiRect,
    /// Projection strategy for this ROI.
    pub geometry: RoiGeometry,
}

impl RoiSpec {
    /// Projects the ROI into physical pixel coordinates for a target frame
    /// of `target_w × target_h`. The result is always contained within the
    /// target frame and ≥ 1 px wide/tall.
    #[must_use]
    pub fn to_pixels(&self, target_w: u32, target_h: u32) -> PixelRect {
        let RoiGeometry::Anchored {
            reference,
            anchor,
            ui_scale,
        } = self.geometry
        else {
            return self.rect.scale_to(target_w, target_h);
        };
        if reference.width == 0 || reference.height == 0 || target_w == 0 || target_h == 0 {
            return self.rect.scale_to(target_w, target_h);
        }

        let rect = self.rect.clamp_to_unit();
        let anchor = anchor.unwrap_or_else(|| RoiAnchor::infer(&rect));
        let (anchor_x, anchor_y) = anchor.unit();
        let scale = match ui_scale.unwrap_or_default() {
            UiScale::WithResolution => (target_w as f64 / reference.width as f64)
                .min(target_h as f64 / reference.height as f64),
            UiScale::Fixed => 1.0,
        };
        let reference_anchor_x = anchor_x * reference.width as f64;
        let reference_anchor_y = anchor_y * reference.height as f64;
        let target_anchor_x = anchor_x * target_w as f64;
        let target_anchor_y = anchor_y * target_h as f64;
        let reference_x = rect.x * reference.width as f64;
        let reference_y = rect.y * reference.height as f64;

        clamp_into_target(
            target_anchor_x + (reference_x - reference_anchor_x) * scale,
            target_anchor_y + (reference_y - reference_anchor_y) * scale,
            rect.width * reference.width as f64 * scale,
            rect.height * reference.height as f64 * scale,
            target_w,
            target_h,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_rect() -> RoiRect {
        RoiRect {
            x: 0.25,
            y: 0.85,
            width: 0.5,
            height: 0.1,
        }
    }

    fn anchored(rect: RoiRect, anchor: RoiAnchor) -> RoiSpec {
        RoiSpec {
            rect,
            geometry: RoiGeometry::Anchored {
                reference: ReferenceFrame {
                    width: 1920,
                    height: 1080,
                },
                anchor: Some(anchor),
                ui_scale: None,
            },
        }
    }

    #[test]
    fn bottom_center_maps_across_target_sizes() {
        let spec = anchored(base_rect(), RoiAnchor::BottomCenter);
        let cases = [
            (
                3440,
                1440,
                PixelRect {
                    x: 1080,
                    y: 1224,
                    width: 1280,
                    height: 144,
                },
            ),
            (
                2560,
                1080,
                PixelRect {
                    x: 800,
                    y: 918,
                    width: 960,
                    height: 108,
                },
            ),
            (
                1280,
                720,
                PixelRect {
                    x: 320,
                    y: 612,
                    width: 640,
                    height: 72,
                },
            ),
            (
                3840,
                2160,
                PixelRect {
                    x: 960,
                    y: 1836,
                    width: 1920,
                    height: 216,
                },
            ),
            (
                1920,
                1200,
                PixelRect {
                    x: 480,
                    y: 1038,
                    width: 960,
                    height: 108,
                },
            ),
            (
                1600,
                900,
                PixelRect {
                    x: 400,
                    y: 765,
                    width: 800,
                    height: 90,
                },
            ),
        ];

        for (width, height, expected) in cases {
            assert_eq!(spec.to_pixels(width, height), expected);
        }
    }

    #[test]
    fn anchors_preserve_expected_edges_and_centers() {
        assert_eq!(
            anchored(
                RoiRect {
                    x: 0.05,
                    y: 0.05,
                    width: 0.2,
                    height: 0.05,
                },
                RoiAnchor::TopLeft,
            )
            .to_pixels(3440, 1440),
            PixelRect {
                x: 128,
                y: 72,
                width: 512,
                height: 72,
            }
        );
        assert_eq!(
            anchored(
                RoiRect {
                    x: 0.4,
                    y: 0.45,
                    width: 0.2,
                    height: 0.1,
                },
                RoiAnchor::Center,
            )
            .to_pixels(3440, 1440),
            PixelRect {
                x: 1464,
                y: 648,
                width: 512,
                height: 144,
            }
        );
        assert_eq!(
            anchored(
                RoiRect {
                    x: 0.9,
                    y: 0.9,
                    width: 0.1,
                    height: 0.1,
                },
                RoiAnchor::BottomRight,
            )
            .to_pixels(1280, 720),
            PixelRect {
                x: 1152,
                y: 648,
                width: 128,
                height: 72,
            }
        );
    }

    #[test]
    fn stretch_remains_axis_scaled() {
        let spec = RoiSpec {
            rect: base_rect(),
            geometry: RoiGeometry::Stretch,
        };
        assert_eq!(
            spec.to_pixels(3440, 1440),
            PixelRect {
                x: 860,
                y: 1224,
                width: 1720,
                height: 144,
            }
        );
    }

    #[test]
    fn reversed_rect_maps_like_normalized_rect() {
        let reversed = RoiRect {
            x: 0.75,
            y: 0.95,
            width: -0.5,
            height: -0.1,
        };
        assert_eq!(
            anchored(reversed, RoiAnchor::BottomCenter).to_pixels(3440, 1440),
            anchored(base_rect(), RoiAnchor::BottomCenter).to_pixels(3440, 1440)
        );
    }

    #[test]
    fn near_zero_rect_has_one_pixel_floor() {
        let spec = anchored(
            RoiRect {
                x: 0.5,
                y: 0.5,
                width: 0.0,
                height: 0.0,
            },
            RoiAnchor::Center,
        );
        let pixels = spec.to_pixels(1920, 1080);
        assert_eq!(pixels.width, 1);
        assert_eq!(pixels.height, 1);
    }

    #[test]
    fn zero_reference_falls_back_to_stretch() {
        let spec = RoiSpec {
            rect: base_rect(),
            geometry: RoiGeometry::Anchored {
                reference: ReferenceFrame {
                    width: 0,
                    height: 1080,
                },
                anchor: Some(RoiAnchor::BottomCenter),
                ui_scale: None,
            },
        };
        assert_eq!(spec.to_pixels(3440, 1440), base_rect().scale_to(3440, 1440));
    }

    #[test]
    fn anchored_geometry_round_trips_via_json() {
        let geometry = RoiGeometry::Anchored {
            reference: ReferenceFrame {
                width: 1920,
                height: 1080,
            },
            anchor: Some(RoiAnchor::BottomCenter),
            ui_scale: None,
        };
        let json = serde_json::to_string(&geometry).unwrap();
        assert_eq!(
            serde_json::from_str::<RoiGeometry>(&json).unwrap(),
            geometry
        );
    }

    #[test]
    fn infer_uses_rect_center_thirds() {
        let cases = [
            (0.0, 0.0, RoiAnchor::TopLeft),
            (0.4, 0.0, RoiAnchor::TopCenter),
            (0.8, 0.0, RoiAnchor::TopRight),
            (0.0, 0.4, RoiAnchor::CenterLeft),
            (0.4, 0.4, RoiAnchor::Center),
            (0.8, 0.4, RoiAnchor::CenterRight),
            (0.0, 0.8, RoiAnchor::BottomLeft),
            (0.4, 0.8, RoiAnchor::BottomCenter),
            (0.8, 0.8, RoiAnchor::BottomRight),
        ];
        for (x, y, expected) in cases {
            let rect = RoiRect {
                x,
                y,
                width: 0.1,
                height: 0.1,
            };
            assert_eq!(RoiAnchor::infer(&rect), expected);
        }
    }

    #[test]
    fn anchored_mapping_stays_inside_every_target() {
        let anchors = [
            RoiAnchor::TopLeft,
            RoiAnchor::TopCenter,
            RoiAnchor::TopRight,
            RoiAnchor::CenterLeft,
            RoiAnchor::Center,
            RoiAnchor::CenterRight,
            RoiAnchor::BottomLeft,
            RoiAnchor::BottomCenter,
            RoiAnchor::BottomRight,
        ];
        let targets = [
            (3440, 1440),
            (2560, 1080),
            (1280, 720),
            (3840, 2160),
            (1920, 1200),
            (1600, 900),
        ];
        for anchor in anchors {
            for (width, height) in targets {
                let pixels = anchored(base_rect(), anchor).to_pixels(width, height);
                assert!(pixels.x >= 0);
                assert!(pixels.y >= 0);
                assert!(pixels.x as u32 + pixels.width <= width);
                assert!(pixels.y as u32 + pixels.height <= height);
            }
        }
    }
}
