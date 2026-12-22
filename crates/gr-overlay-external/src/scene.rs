use std::collections::HashMap;
use std::sync::LazyLock;

use egui::{
    Color32, Context, CornerRadius, Id, LayerId, Order, Rect as EguiRect, RichText, Sense, Shape,
    Stroke, StrokeKind,
};

use gr_core::{OverlayScene, RoiRect, SoundSettings};

use crate::roi_edit::RoiEditCommitted;

const ACCENT: Color32 = Color32::from_rgb(129, 106, 254);
const ROI_STROKE: Stroke = Stroke {
    width: 2.0,
    color: ACCENT,
};
/// Tint filling a center-line band, mirroring the preset editor's
/// `bg-primary/15` band strips so the in-game guides read the same as the ones
/// the ROI was authored against. `ACCENT` at alpha 38, premultiplied by hand
/// because `Color32::from_rgba_unmultiplied` is not `const`.
const BAND_FILL: Color32 = Color32::from_rgba_premultiplied(19, 16, 38, 38);
/// The band's two vertical edges, dashed to distinguish them from the solid
/// ROI border they sit inside.
const BAND_STROKE: Stroke = Stroke {
    width: 1.5,
    color: ACCENT,
};
const BAND_DASH: f32 = 6.0;
const BAND_GAP: f32 = 4.0;

// `Id::new` hashes its source; the draw path runs per frame, so hash once.
static ROI_LAYER: LazyLock<LayerId> =
    LazyLock::new(|| LayerId::new(Order::Middle, Id::new("gamereader-overlay-rois")));
// Above the ROI boxes: a band edge that lands on the ROI border must stay
// visible.
static BAND_LAYER: LazyLock<LayerId> =
    LazyLock::new(|| LayerId::new(Order::Foreground, Id::new("gamereader-overlay-bands")));
static BRANDING_ID: LazyLock<Id> = LazyLock::new(|| Id::new("gamereader-overlay-branding"));
static VOLUME_ID: LazyLock<Id> = LazyLock::new(|| Id::new("gamereader-overlay-volume"));
static ROI_EDIT_AREA_ID: LazyLock<Id> = LazyLock::new(|| Id::new("gamereader-overlay-roi-edit"));

const HANDLE_RADIUS: f32 = 6.0;
const HANDLE_FILL: Color32 = ACCENT;
const HANDLE_STROKE: Stroke = Stroke {
    width: 1.5,
    color: Color32::WHITE,
};
/// Floor on a dragged ROI's on-screen size, in pixels — stops a corner
/// collapsing the box to nothing (or past its opposite corner) mid-drag.
const MIN_ROI_SIZE_PX: f32 = 12.0;

/// Live-dragged ROI rectangles, keyed by ROI name. Owned by the render
/// thread's [`crate::window`] loop state and persisted across frames while
/// interactive edit mode is on, so a dragged box keeps showing its new
/// position immediately rather than waiting for the edit to round-trip
/// through the running session and back into the next [`OverlayScene`].
/// Cleared when edit mode turns off.
#[derive(Debug, Default)]
pub(crate) struct RoiEditState {
    live: HashMap<String, EguiRect>,
}

impl RoiEditState {
    pub(crate) fn clear(&mut self) {
        self.live.clear();
    }
}

#[derive(Clone, Copy)]
enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    const ALL: [Corner; 4] = [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ];

    fn pos(self, rect: EguiRect) -> egui::Pos2 {
        match self {
            Corner::TopLeft => rect.left_top(),
            Corner::TopRight => rect.right_top(),
            Corner::BottomLeft => rect.left_bottom(),
            Corner::BottomRight => rect.right_bottom(),
        }
    }

    /// The corner diagonally opposite this one — held fixed while this
    /// corner is dragged, so `Rect::from_two_pos(new_pos, opposite)` always
    /// produces the intended resize regardless of drag direction.
    fn opposite(self, rect: EguiRect) -> egui::Pos2 {
        match self {
            Corner::TopLeft => rect.right_bottom(),
            Corner::TopRight => rect.left_bottom(),
            Corner::BottomLeft => rect.right_top(),
            Corner::BottomRight => rect.left_top(),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Corner::TopLeft => "tl",
            Corner::TopRight => "tr",
            Corner::BottomLeft => "bl",
            Corner::BottomRight => "br",
        }
    }
}

fn pixel_rect_to_egui(x: f64, y: f64, width: f64, height: f64) -> EguiRect {
    EguiRect::from_min_size(
        egui::pos2(x as f32, y as f32),
        egui::vec2(width as f32, height as f32),
    )
}

fn egui_to_normalized(rect: EguiRect, target_width: u32, target_height: u32) -> RoiRect {
    let w = f64::from(target_width.max(1));
    let h = f64::from(target_height.max(1));
    RoiRect {
        x: f64::from(rect.min.x) / w,
        y: f64::from(rect.min.y) / h,
        width: f64::from(rect.width()) / w,
        height: f64::from(rect.height()) / h,
    }
    .clamp_to_unit()
}

/// Renders an [`OverlayScene`] — ROI rectangles with their center-line band
/// guides, branding pill, and the transient volume OSD carried by
/// `scene.volume` — into the egui [`Context`]. The window is sized to match the
/// capture target's pixel dimensions, so all coordinates are in raw pixels.
pub(crate) fn draw(ctx: &Context, scene: &OverlayScene) {
    draw_rois(ctx, scene);
    draw_center_bands(ctx, scene);
    draw_branding(ctx, scene);
    draw_volume(ctx, scene.volume);
}

/// Like [`draw`], but replaces the plain ROI boxes with draggable ones (drag
/// the body to move, drag a corner to resize) and skips the center-line
/// bands — editing position isn't about the band gate. Returns every edit
/// the user released a drag on this frame, already normalized against
/// `scene.target_width`/`scene.target_height` and ready to persist as
/// `RoiGeometry::Stretch`.
pub(crate) fn draw_interactive(
    ctx: &Context,
    scene: &OverlayScene,
    edit: &mut RoiEditState,
) -> Vec<RoiEditCommitted> {
    let mut committed = Vec::new();
    if scene.rois.is_empty() {
        draw_branding(ctx, scene);
        return committed;
    }
    egui::Area::new(*ROI_EDIT_AREA_ID)
        .fixed_pos(egui::pos2(0.0, 0.0))
        .order(Order::Foreground)
        .show(ctx, |ui| {
            for roi in &scene.rois {
                let base = pixel_rect_to_egui(
                    roi.rect.x as f64,
                    roi.rect.y as f64,
                    roi.rect.width as f64,
                    roi.rect.height as f64,
                );
                let mut rect = edit.live.get(&roi.name).copied().unwrap_or(base);

                let body_id = Id::new(("gamereader-roi-body", roi.name.as_str()));
                let body_response = ui.interact(rect, body_id, Sense::drag());
                if body_response.dragged() {
                    rect = rect.translate(body_response.drag_delta());
                }
                let mut should_commit = body_response.drag_stopped();

                for corner in Corner::ALL {
                    let handle_center = corner.pos(rect);
                    let handle_rect = EguiRect::from_center_size(
                        handle_center,
                        egui::Vec2::splat(HANDLE_RADIUS * 2.0),
                    );
                    let handle_id =
                        Id::new(("gamereader-roi-corner", roi.name.as_str(), corner.label()));
                    let handle_response = ui.interact(handle_rect, handle_id, Sense::drag());
                    if handle_response.dragged() {
                        let new_pos = handle_center + handle_response.drag_delta();
                        rect = EguiRect::from_two_pos(new_pos, corner.opposite(rect));
                    }
                    if handle_response.drag_stopped() {
                        should_commit = true;
                    }
                }

                if rect.width() < MIN_ROI_SIZE_PX || rect.height() < MIN_ROI_SIZE_PX {
                    rect = EguiRect::from_center_size(
                        rect.center(),
                        egui::vec2(
                            rect.width().max(MIN_ROI_SIZE_PX),
                            rect.height().max(MIN_ROI_SIZE_PX),
                        ),
                    );
                }

                let painter = ui.painter();
                painter.rect_stroke(rect, 4.0, ROI_STROKE, StrokeKind::Middle);
                painter.text(
                    rect.left_bottom() + egui::vec2(2.0, -2.0),
                    egui::Align2::LEFT_BOTTOM,
                    &roi.name,
                    egui::FontId::monospace(11.0),
                    Color32::WHITE,
                );
                for corner in Corner::ALL {
                    painter.circle(corner.pos(rect), HANDLE_RADIUS, HANDLE_FILL, HANDLE_STROKE);
                }

                if (rect.min - base.min).length_sq() > f32::EPSILON
                    || (rect.max - base.max).length_sq() > f32::EPSILON
                {
                    edit.live.insert(roi.name.clone(), rect);
                }
                if should_commit {
                    committed.push(RoiEditCommitted {
                        roi_name: roi.name.clone(),
                        rect: egui_to_normalized(rect, scene.target_width, scene.target_height),
                    });
                }
            }
        });
    draw_branding(ctx, scene);
    committed
}

fn draw_branding(ctx: &Context, scene: &OverlayScene) {
    let Some(label) = scene.branding.as_ref() else {
        return;
    };
    egui::Area::new(*BRANDING_ID)
        .fixed_pos(egui::pos2(16.0, 16.0))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                // Accent, not `visuals().selection.bg_fill` — that is egui's
                // default blue and does not match the rest of the overlay.
                ui.painter().circle_filled(rect.center(), 5.0, ACCENT);
                ui.add_space(6.0);
                ui.label(
                    RichText::new(label.as_str())
                        .strong()
                        .size(13.0)
                        .color(Color32::from_rgb(230, 230, 235))
                        .monospace(),
                );
            });
        });
}

fn draw_rois(ctx: &Context, scene: &OverlayScene) {
    if scene.rois.is_empty() {
        return;
    }
    let painter = ctx.layer_painter(*ROI_LAYER);
    for roi in &scene.rois {
        let rect = egui::Rect::from_min_size(
            egui::pos2(roi.rect.x as f32, roi.rect.y as f32),
            egui::vec2(roi.rect.width as f32, roi.rect.height as f32),
        );
        painter.rect_stroke(rect, 4.0, ROI_STROKE, StrokeKind::Middle);
        painter.text(
            rect.left_bottom() + egui::vec2(2.0, -2.0),
            egui::Align2::LEFT_BOTTOM,
            &roi.name,
            egui::FontId::monospace(11.0),
            Color32::WHITE,
        );
    }
}

/// Draws each ROI's enabled center-line bands as tinted, dash-edged vertical
/// strips inside its rectangle — the in-game counterpart of the preset editor's
/// band overlay, so an author can see which horizontal span of the ROI actually
/// survives the center-line gate.
///
/// Band ratios are fractions of the ROI's width (see `OverlayRoi::bands` for
/// why projecting them straight onto the box is exact for the pipelines we
/// support), so all the geometry is a lerp along `rect`.
fn draw_center_bands(ctx: &Context, scene: &OverlayScene) {
    if scene.rois.iter().all(|roi| roi.bands.is_empty()) {
        return;
    }
    let painter = ctx.layer_painter(*BAND_LAYER);
    // One buffer for the whole scene: `dashed_line_many` appends, and a band
    // yields a handful of segments per edge.
    let mut dashes: Vec<Shape> = Vec::new();
    for roi in &scene.rois {
        if roi.bands.is_empty() {
            continue;
        }
        // Inset by the ROI stroke so the band fill does not sit on top of the
        // box border and blur it.
        let rect = egui::Rect::from_min_size(
            egui::pos2(roi.rect.x as f32, roi.rect.y as f32),
            egui::vec2(roi.rect.width as f32, roi.rect.height as f32),
        )
        .shrink(ROI_STROKE.width);
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            continue;
        }
        for band in &roi.bands {
            // `CenterLineFilter::validate` keeps ratios inside [0,1], but the
            // preset is author-supplied data arriving over a port — clamp so a
            // bad band can never paint outside its ROI.
            let left = rect.left() + rect.width() * band.start_ratio.clamp(0.0, 1.0);
            let right = (left + rect.width() * band.width_ratio.clamp(0.0, 1.0)).min(rect.right());
            if right <= left {
                continue;
            }
            let band_rect = egui::Rect::from_min_max(
                egui::pos2(left, rect.top()),
                egui::pos2(right, rect.bottom()),
            );
            painter.rect_filled(band_rect, 0.0, BAND_FILL);
            for x in [left, right] {
                Shape::dashed_line_many(
                    &[egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                    BAND_STROKE,
                    BAND_DASH,
                    BAND_GAP,
                    &mut dashes,
                );
            }
        }
    }
    painter.extend(dashes);
}

fn draw_volume(ctx: &Context, volume: Option<u8>) {
    let Some(percent) = volume else {
        return;
    };
    // Upper-right corner, mirroring the branding pill's inset on the left.
    // `Area` anchoring keeps it pinned without having to know the pill's own
    // width, which depends on the rendered text.
    egui::Area::new(*VOLUME_ID)
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, 16.0))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_rgba_unmultiplied(8, 8, 14, 230))
                .stroke(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                ))
                .corner_radius(CornerRadius::same(28))
                .inner_margin(egui::Margin::symmetric(20, 12))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                        ui.painter().circle_filled(rect.center(), 5.0, ACCENT);
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new(format!("{percent}%"))
                                .strong()
                                .monospace()
                                .size(20.0)
                                .color(Color32::from_rgb(240, 240, 245)),
                        );
                        ui.add_space(12.0);
                        let (bar_rect, _) =
                            ui.allocate_exact_size(egui::vec2(96.0, 6.0), egui::Sense::hover());
                        ui.painter().rect_filled(
                            bar_rect,
                            CornerRadius::same(3),
                            Color32::from_rgba_unmultiplied(255, 255, 255, 38),
                        );
                        // `volume` is the raw setting (`0..=VOLUME_MAX`); the
                        // bar shows it as a fraction of the maximum.
                        let fill = f32::from(percent) / f32::from(SoundSettings::VOLUME_MAX);
                        let filled = egui::Rect::from_min_size(
                            bar_rect.left_top(),
                            egui::vec2(bar_rect.width() * fill.clamp(0.0, 1.0), bar_rect.height()),
                        );
                        ui.painter()
                            .rect_filled(filled, CornerRadius::same(3), ACCENT);
                    });
                });
        });
}
