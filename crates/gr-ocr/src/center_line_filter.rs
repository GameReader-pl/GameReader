//! Spatial per-line gate: keep a recognised line only when it horizontally
//! overlaps one of the ROI's configured vertical bands. Ports gr1's
//! `ocr/filters.py::filter_centered_text` — the overlap rule below is that
//! function's `top_left_x <= center_end && bottom_right_x >= center_start`
//! verbatim, including the inclusive edges.

use gr_core::CenterLineFilter;

use crate::engine::DetectedCrop;

/// Decide whether a line survives the ROI's center-line bands.
///
/// # Coordinate space
///
/// `bbox` is `[left, top, right, bottom]` in **preprocessed-image pixels** —
/// it comes from [`crate::DetectedCrop`], which the detector produces from the
/// image *after* the ROI's `PreprocessingStep`s ran. `image_w` must therefore
/// be the width of that same prepared image, never the ROI's width on screen.
/// Passing a capture-target width here silently mis-scales every band on any
/// ROI carrying a `Resize` / `Scale` step. Bands are stored as ratios exactly
/// so this stays invariant to capture resolution and preprocessing rescale.
///
/// Keeps the line (returns `true`) when the filter is inactive, when the line
/// has no bbox to place, or when `image_w` is not positive — a gate that
/// cannot evaluate must never drop a subtitle.
///
/// Band edges are computed in `f64` from `f32` ratios, so an edge lands
/// exactly on an integer pixel only for ratios `f32` represents exactly
/// (`0.5`, `0.25`, …). At other ratios a bbox touching the edge may fall on
/// either side by a fraction of a pixel. That is sub-pixel noise on a gate
/// whose bands are authored by eye; it is not worth an epsilon.
#[must_use]
pub fn keep(bbox: Option<[f64; 4]>, filter: &CenterLineFilter, image_w: f64) -> bool {
    if !filter.is_active() || image_w <= 0.0 {
        return true;
    }
    let Some(bbox) = bbox else {
        return true;
    };
    let (line_left, line_right) = (bbox[0], bbox[2]);
    filter.bands.iter().filter(|b| b.enabled).any(|band| {
        let band_left = image_w * f64::from(band.start_ratio);
        let band_right = band_left + image_w * f64::from(band.width_ratio);
        line_left <= band_right && line_right >= band_left
    })
}

/// Drop detected crops whose box falls outside every enabled band, *before*
/// they reach recognition.
///
/// [`keep`] gates recognised lines, which means a HUD element sharing the ROI
/// pays a full CRNN pass on every frame only to be discarded immediately after.
/// The predicate only ever reads the bounding box, and [`crate::DetectedCrop`]
/// already carries it in the same coordinate space — so the same decision can
/// be made one stage earlier, where it actually saves the inference.
///
/// `image_w` is the prepared image's width, exactly as for [`keep`]. Returns
/// the surviving crops plus how many were dropped.
#[must_use]
pub fn retain_crops(
    crops: Vec<DetectedCrop>,
    filter: &CenterLineFilter,
    image_w: u32,
) -> (Vec<DetectedCrop>, usize) {
    if !filter.is_active() || image_w == 0 {
        return (crops, 0);
    }
    let before = crops.len();
    let kept: Vec<DetectedCrop> = crops
        .into_iter()
        .filter(|crop| keep(Some(crop.bbox), filter, f64::from(image_w)))
        .collect();
    let dropped = before - kept.len();
    (kept, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::CenterLineBand;

    /// `[left, top, right, bottom]`; only the x components matter to the gate.
    fn bbox(left: f64, right: f64) -> Option<[f64; 4]> {
        Some([left, 0.0, right, 10.0])
    }

    fn band(start_ratio: f32, width_ratio: f32) -> CenterLineBand {
        CenterLineBand {
            start_ratio,
            width_ratio,
            enabled: true,
        }
    }

    fn disabled(start_ratio: f32, width_ratio: f32) -> CenterLineBand {
        CenterLineBand {
            enabled: false,
            ..band(start_ratio, width_ratio)
        }
    }

    fn filter(bands: Vec<CenterLineBand>) -> CenterLineFilter {
        CenterLineFilter { bands }
    }

    fn crop(left: f64, right: f64) -> DetectedCrop {
        DetectedCrop {
            image: image::DynamicImage::ImageRgb8(image::RgbImage::new(1, 1)),
            bbox: [left, 0.0, right, 10.0],
        }
    }

    /// The pre-recognition gate must reach the same verdict as the
    /// post-recognition one, or moving it earlier would change what the
    /// pipeline emits rather than just what it costs.
    #[test]
    fn retain_crops_agrees_with_keep_for_every_crop() {
        let f = filter(vec![band(0.4, 0.2)]);
        let crops = vec![
            crop(0.0, 10.0),   // left of the band
            crop(45.0, 55.0),  // inside
            crop(35.0, 45.0),  // overlapping the left edge
            crop(90.0, 100.0), // right of the band
        ];
        let expected: Vec<bool> = crops
            .iter()
            .map(|c| keep(Some(c.bbox), &f, 100.0))
            .collect();

        let (kept, dropped) = retain_crops(crops.clone(), &f, 100);
        assert_eq!(dropped, expected.iter().filter(|k| !**k).count());
        let kept_boxes: Vec<[f64; 4]> = kept.iter().map(|c| c.bbox).collect();
        let expected_boxes: Vec<[f64; 4]> = crops
            .iter()
            .zip(&expected)
            .filter(|(_, k)| **k)
            .map(|(c, _)| c.bbox)
            .collect();
        assert_eq!(kept_boxes, expected_boxes);
    }

    #[test]
    fn retain_crops_is_a_no_op_when_the_gate_cannot_evaluate() {
        // Inactive filter, or a prepared width of zero (the `Prepared::SKIPPED`
        // case) — a gate that cannot evaluate must never drop a subtitle.
        let crops = vec![crop(0.0, 5.0), crop(90.0, 100.0)];
        let (kept, dropped) = retain_crops(crops.clone(), &filter(vec![]), 100);
        assert_eq!(kept.len(), 2);
        assert_eq!(dropped, 0);

        let (kept, dropped) = retain_crops(crops, &filter(vec![band(0.4, 0.2)]), 0);
        assert_eq!(kept.len(), 2);
        assert_eq!(dropped, 0);
    }

    #[test]
    fn retain_crops_can_drop_everything() {
        // All detections sit outside the bands ⇒ the caller treats it as NoText
        // and recognition never runs at all.
        let f = filter(vec![band(0.45, 0.1)]);
        let (kept, dropped) = retain_crops(vec![crop(0.0, 10.0), crop(90.0, 100.0)], &f, 100);
        assert!(kept.is_empty());
        assert_eq!(dropped, 2);
    }

    #[test]
    fn inactive_filter_keeps_every_line() {
        let f = filter(vec![]);
        assert!(keep(bbox(0.0, 1.0), &f, 100.0));
        assert!(keep(bbox(90.0, 100.0), &f, 100.0));
        assert!(keep(None, &f, 100.0));
    }

    #[test]
    fn all_disabled_bands_keep_every_line() {
        // Bands exist and would reject this bbox, but none is enabled.
        let f = filter(vec![disabled(0.4, 0.2), disabled(0.6, 0.2)]);
        assert!(keep(bbox(0.0, 5.0), &f, 100.0));
    }

    #[test]
    fn missing_bbox_keeps_the_line() {
        let f = filter(vec![band(0.4, 0.2)]);
        assert!(keep(None, &f, 100.0));
    }

    #[test]
    fn non_positive_width_keeps_the_line() {
        let f = filter(vec![band(0.4, 0.2)]);
        assert!(keep(bbox(0.0, 5.0), &f, 0.0));
        assert!(keep(bbox(0.0, 5.0), &f, -100.0));
    }

    #[test]
    fn centered_band_keeps_overlapping_and_drops_corner_text() {
        // width 100, centered 0.5 => band [25, 75].
        let f = filter(vec![CenterLineBand::centered(0.5)]);
        assert!(keep(bbox(30.0, 60.0), &f, 100.0), "inside the band");
        assert!(keep(bbox(10.0, 40.0), &f, 100.0), "straddles the left edge");
        assert!(!keep(bbox(0.0, 10.0), &f, 100.0), "left corner");
        assert!(!keep(bbox(80.0, 100.0), &f, 100.0), "right corner");
    }

    #[test]
    fn edge_touch_counts_as_overlap() {
        // band [25, 75]; gr1's rule is inclusive on both edges.
        let f = filter(vec![CenterLineBand::centered(0.5)]);
        assert!(
            keep(bbox(10.0, 25.0), &f, 100.0),
            "right edge meets band left"
        );
        assert!(
            keep(bbox(75.0, 90.0), &f, 100.0),
            "left edge meets band right"
        );
    }

    #[test]
    fn offset_band_uses_start_ratio() {
        // band [30, 75].
        let f = filter(vec![band(0.3, 0.45)]);
        assert!(keep(bbox(20.0, 35.0), &f, 100.0), "straddles start_ratio");
        assert!(
            !keep(bbox(0.0, 25.0), &f, 100.0),
            "entirely before the band"
        );
    }

    #[test]
    fn a_line_missing_one_band_but_crossing_another_is_kept() {
        // bands [0, 20] and [60, 80].
        let f = filter(vec![band(0.0, 0.2), band(0.6, 0.2)]);
        assert!(keep(bbox(65.0, 70.0), &f, 100.0));
        assert!(
            !keep(bbox(30.0, 50.0), &f, 100.0),
            "in the gap between bands"
        );
    }

    #[test]
    fn disabled_bands_are_skipped_even_when_overlapped() {
        // Disabled [0, 20] would match; only the enabled [60, 80] counts.
        let f = filter(vec![disabled(0.0, 0.2), band(0.6, 0.2)]);
        assert!(!keep(bbox(5.0, 15.0), &f, 100.0));
        assert!(keep(bbox(65.0, 70.0), &f, 100.0));
    }

    #[test]
    fn more_than_three_bands_are_supported() {
        // gr1 capped at three; the Vec has no implicit cap.
        let f = filter(vec![
            band(0.0, 0.1),
            band(0.2, 0.1),
            band(0.4, 0.1),
            band(0.8, 0.2),
        ]);
        assert!(keep(bbox(85.0, 95.0), &f, 100.0), "matches the fourth band");
        assert!(!keep(bbox(55.0, 75.0), &f, 100.0), "matches none of them");
    }

    /// The regression guard for the coordinate-space contract: because bands
    /// are ratios, doubling the prepared image (e.g. adding an upscale step)
    /// and the bbox together must not change any verdict.
    #[test]
    fn verdicts_are_invariant_to_uniform_scale() {
        let f = filter(vec![CenterLineBand::centered(0.5)]);
        for (left, right) in [(30.0, 60.0), (0.0, 10.0), (10.0, 25.0), (80.0, 100.0)] {
            assert_eq!(
                keep(bbox(left, right), &f, 100.0),
                keep(bbox(left * 2.0, right * 2.0), &f, 200.0),
                "scaling the image and bbox by 2x changed the verdict for [{left}, {right}]"
            );
        }
    }

    #[test]
    fn gr1_parity_centered_l1() {
        // gr1: CENTER_LINE_MARGIN 45 over a 100px image, L1 auto-centered
        // => [(100/2) - (45/2), (100/2) + (45/2)] = [27.5, 72.5].
        let f = filter(vec![CenterLineBand::centered(0.45)]);
        assert!(keep(bbox(30.0, 60.0), &f, 100.0));
        assert!(!keep(bbox(0.0, 27.0), &f, 100.0));
        assert!(!keep(bbox(73.0, 100.0), &f, 100.0));
    }

    #[test]
    fn gr1_parity_anchored_l2() {
        // gr1: CENTER_LINE_2_START 300 with margin 450 over a 1000px image
        // => [300, 750].
        let f = filter(vec![band(0.3, 0.45)]);
        assert!(keep(bbox(400.0, 500.0), &f, 1000.0));
        assert!(keep(bbox(250.0, 301.0), &f, 1000.0), "straddles band start");
        assert!(!keep(bbox(0.0, 299.0), &f, 1000.0));
        assert!(!keep(bbox(751.0, 1000.0), &f, 1000.0));
    }
}
