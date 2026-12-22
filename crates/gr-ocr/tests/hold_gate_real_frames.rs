//! The hold gate against **real game frames**, not synthetic bars.
//!
//! The unit tests in `frame_diff` pin the shape of the algorithm; this pins that
//! it behaves on the three games under `tweaks/`, each with its own font,
//! subtitle colour, and ROI configuration. Writing it is what showed that a
//! whole-ROI *luma* fingerprint tracks the game scene rather than the subtitle —
//! see the `frame_diff` module docs.
//!
//! Two properties matter, and they pull in opposite directions:
//!
//! - **It must hold.** A subtitle that has not changed must keep matching even
//!   when the scene behind it is replaced outright, or the gate never fires and
//!   the CPU saving is imaginary.
//! - **It must never miss.** Two *different* real subtitles must read as changed,
//!   and so must new text appearing anywhere in the ROI. A gate that skips a real
//!   change costs a spoken line, which is the one outcome this is not allowed to
//!   have.
//!
//! Tolerances tuned for the first property alone would quietly break the second,
//! so both are asserted over the same corpus.

use std::path::{Path, PathBuf};

use gr_core::{Preset, RoiPreset, SubtitleDetectionConfig};
use gr_ocr::testing::{hold_anchor, InkAnchor};
use image::DynamicImage;

fn corpus() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tweaks");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("preset.json").is_file() && p.join("1.png").is_file())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty(), "no tweaks/ corpus found");
    dirs
}

fn first_roi(dir: &Path) -> RoiPreset {
    let raw = std::fs::read_to_string(dir.join("preset.json")).expect("preset.json readable");
    let preset: Preset = serde_json::from_str(&raw).expect("preset.json parses");
    preset.rois.into_iter().next().expect("preset has an ROI")
}

/// The **raw** ROI crop. No preprocessing: the hold fingerprint keys on the
/// subtitle's colour, and grayscale would destroy exactly that.
fn raw_roi(dir: &Path, frame: u32, roi: &RoiPreset) -> Option<DynamicImage> {
    let path = dir.join(format!("{frame}.png"));
    if !path.is_file() {
        return None;
    }
    let img = image::open(&path).expect("frame decodes");
    let (w, h) = (img.width() as f32, img.height() as f32);
    Some(img.crop_imm(
        (roi.rect.x as f32 * w) as u32,
        (roi.rect.y as f32 * h) as u32,
        (roi.rect.width as f32 * w) as u32,
        (roi.rect.height as f32 * h) as u32,
    ))
}

fn signal_match(px: &[u8], cfg: &SubtitleDetectionConfig) -> bool {
    cfg.signals.iter().any(|s| {
        px[0].abs_diff(s.color[0]) <= s.tolerance
            && px[1].abs_diff(s.color[1]) <= s.tolerance
            && px[2].abs_diff(s.color[2]) <= s.tolerance
    })
}

/// Replace every pixel that is *not* subtitle-coloured with deterministic noise:
/// the harshest possible moving background, a scene that changed completely
/// while the subtitle did not.
fn replace_background(
    img: &DynamicImage,
    cfg: &SubtitleDetectionConfig,
    seed: u64,
) -> DynamicImage {
    let mut rgba = img.to_rgba8();
    let mut state = seed | 1;
    for px in rgba.pixels_mut() {
        if signal_match(&px.0, cfg) {
            continue;
        }
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let b = state.to_le_bytes();
        // Halved so the noise cannot accidentally land on the signal colour.
        px.0 = [b[0] / 2, b[1] / 2, b[2] / 2, 255];
    }
    DynamicImage::ImageRgba8(rgba)
}

/// One corpus game that configures a subtitle colour: its directory, that
/// colour, and its `(frame number, raw ROI)` pairs.
type SignalGame = (PathBuf, SubtitleDetectionConfig, Vec<(u32, DynamicImage)>);

/// Every corpus game a hold is possible for — the rest have no subtitle colour.
fn signal_games() -> Vec<SignalGame> {
    corpus()
        .into_iter()
        .filter_map(|dir| {
            let roi = first_roi(&dir);
            let cfg = roi
                .signal_detection
                .clone()
                .filter(|c| !c.signals.is_empty())?;
            let frames: Vec<(u32, DynamicImage)> = (1..=3)
                .filter_map(|n| raw_roi(&dir, n, &roi).map(|img| (n, img)))
                .collect();
            Some((dir, cfg, frames))
        })
        .collect()
}

fn anchor(img: &DynamicImage, cfg: &SubtitleDetectionConfig, what: &str) -> InkAnchor {
    hold_anchor(img, Some(cfg))
        .unwrap_or_else(|| panic!("{what}: a real subtitle ROI must be measurable"))
}

/// An ROI with no subtitle colour has no scene-independent fingerprint, so it
/// must refuse to anchor rather than guess from luma. Two of the three shipped
/// presets are in this state; they keep paying for detection on every tick,
/// which is correct but not cheap.
#[test]
fn an_roi_without_a_signal_colour_never_anchors() {
    let mut checked = 0;
    for dir in corpus() {
        let roi = first_roi(&dir);
        if roi
            .signal_detection
            .as_ref()
            .is_some_and(|c| !c.signals.is_empty())
        {
            continue;
        }
        let Some(img) = raw_roi(&dir, 1, &roi) else {
            continue;
        };
        assert!(
            hold_anchor(&img, roi.signal_detection.as_ref()).is_none(),
            "{}: anchored without a subtitle colour",
            dir.display()
        );
        checked += 1;
    }
    assert!(checked > 0, "expected at least one signal-less preset");
}

/// The saving, under the harshest moving background there is: every non-subtitle
/// pixel replaced with noise. If this fails the gate never fires in the case it
/// exists for.
#[test]
fn a_real_subtitle_holds_when_the_whole_scene_behind_it_is_replaced() {
    let games = signal_games();
    assert!(!games.is_empty(), "no signal-configured game in the corpus");
    for (dir, cfg, frames) in games {
        for (n, img) in &frames {
            let name = format!("{}/{n}", dir.display());
            let a = anchor(img, &cfg, &name);
            assert!(a.matches(img), "{name}: a frame must match its own anchor");
            for seed in 1..6_u64 {
                let moved = replace_background(img, &cfg, seed * 7919);
                assert!(
                    a.matches(&moved),
                    "{name}: scene replacement {seed} read as a text change; \
                     the gate would never fire for this game"
                );
            }
        }
    }
}

/// The no-miss property on real data: two different subtitles from the same
/// game — same font, same colour, same place — must never read as unchanged.
#[test]
fn two_different_real_subtitles_are_never_confused() {
    let mut compared = 0;
    for (dir, cfg, frames) in signal_games() {
        for (i, (an, a_img)) in frames.iter().enumerate() {
            let a = anchor(a_img, &cfg, &format!("{}/{an}", dir.display()));
            for (bn, b_img) in &frames[i + 1..] {
                assert!(
                    !a.matches(b_img),
                    "{}: frames {an} and {bn} carry different subtitles but read \
                     as unchanged — the gate would swallow a line",
                    dir.display()
                );
                compared += 1;
            }
        }
    }
    assert!(compared > 0, "expected at least one real pair");
}

/// The case a text-box-only check could not see: the held line stays exactly
/// where it was and a *new* line appears elsewhere in the ROI. Simulated by
/// copying another frame's subtitle pixels into an untouched copy of this one.
#[test]
fn a_new_line_elsewhere_in_the_roi_breaks_the_hold() {
    let mut checked = 0;
    for (dir, cfg, frames) in signal_games() {
        if frames.len() < 2 {
            continue;
        }
        let (_, base) = &frames[0];
        let (_, donor) = &frames[1];
        let a = anchor(base, &cfg, &format!("{}/1", dir.display()));

        // Paste the donor's subtitle-coloured pixels from its top half into the
        // base frame's top half: the original line is untouched, plus new text
        // above it.
        let mut grafted = base.to_rgba8();
        let donor_px = donor.to_rgba8();
        let band = grafted.height() / 2;
        let mut added = 0;
        for y in 0..band.min(donor_px.height()) {
            for x in 0..grafted.width().min(donor_px.width()) {
                let d = *donor_px.get_pixel(x, y);
                if signal_match(&d.0, &cfg) && !signal_match(&grafted.get_pixel(x, y).0, &cfg) {
                    grafted.put_pixel(x, y, d);
                    added += 1;
                }
            }
        }
        if added == 0 {
            continue;
        }
        assert!(
            !a.matches(&DynamicImage::ImageRgba8(grafted)),
            "{}: {added} new subtitle pixels in the ROI read as unchanged",
            dir.display()
        );
        checked += 1;
    }
    assert!(checked > 0, "expected at least one graftable game");
}
