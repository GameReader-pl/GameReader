//! The crop-signature (recognition-skip) gate against **real detected crops**.
//!
//! This is the half of the saving that every preset gets, including the two
//! shipped ones with no subtitle colour configured, which the whole-ROI hold gate
//! cannot help. It is also the half where Otsu is the right tool: a detected crop
//! is a line of glyphs plus a sliver of background, so a luma split really does
//! describe the text — unlike a whole ROI full of live scene.
//!
//! # Why the tolerances here are tight, and stay tight
//!
//! Measured over these crops (`examples/crop_probe.rs`), the profile shift caused
//! by pixel noise **overlaps the shift caused by a word actually changing**. On
//! `call-of-duty-2/1#0`, +/-10 luma of noise moves the ink total by 448 while
//! blanking a tenth of the line moves it by 418 — the noise is the *larger*
//! signal. Subtitle glyphs are heavily anti-aliased, so a large share of a crop's
//! pixels sit near the threshold and cross it under the slightest perturbation.
//!
//! There is therefore no tolerance that both absorbs noise and still catches a
//! changed word. Given that missing a subtitle is unacceptable, the gate is tuned
//! to the safe end: it fires only when a crop is essentially unchanged, and pays
//! for recognition whenever it is not. The whole-ROI hold gate, which keys on the
//! subtitle *colour* rather than a luma split, is where the large saving comes
//! from — and it has an enormous margin on the same corpus.
//!
//! Requires the real weights in `resources/ocr-models`; skips when absent.

#![cfg(feature = "mnn")]

use std::path::{Path, PathBuf};

use gr_core::{Preset, RoiPreset};
use gr_ocr::testing::anchor_of;
use gr_ocr::{GrDetector, PreprocessPipeline, TextDetector};
use image::DynamicImage;

fn models_dir() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/ocr-models");
    dir.join("det.mnn").is_file().then_some(dir)
}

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
    dirs
}

fn first_roi(dir: &Path) -> RoiPreset {
    let raw = std::fs::read_to_string(dir.join("preset.json")).expect("preset.json readable");
    let preset: Preset = serde_json::from_str(&raw).expect("preset.json parses");
    preset.rois.into_iter().next().expect("preset has an ROI")
}

/// The prepared ROI — exactly what the detector is handed on the live path.
fn prepared_roi(dir: &Path, frame: u32, roi: &RoiPreset) -> Option<DynamicImage> {
    let path = dir.join(format!("{frame}.png"));
    if !path.is_file() {
        return None;
    }
    let img = image::open(&path).expect("frame decodes");
    let (w, h) = (img.width() as f32, img.height() as f32);
    let crop = img.crop_imm(
        (roi.rect.x as f32 * w) as u32,
        (roi.rect.y as f32 * h) as u32,
        (roi.rect.width as f32 * w) as u32,
        (roi.rect.height as f32 * h) as u32,
    );
    PreprocessPipeline::from_steps(&roi.preprocessing)
        .process(crop)
        .ok()
}

/// Jitter every pixel by up to `+/-amount` luma.
fn jitter(img: &DynamicImage, amount: i16, seed: u64) -> DynamicImage {
    let mut luma = img.to_luma8();
    let mut state = seed | 1;
    for px in luma.pixels_mut() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let delta = ((state >> 33) as i16 % (2 * amount + 1)) - amount;
        px.0[0] = (i16::from(px.0[0]) + delta).clamp(0, 255) as u8;
    }
    DynamicImage::ImageLuma8(luma)
}

/// Every game's real detected crops, as `(game, frame, crops)`.
fn detected() -> Vec<(String, u32, Vec<DynamicImage>)> {
    let Some(dir) = models_dir() else {
        return Vec::new();
    };
    let detector = GrDetector::load(&dir).expect("detector loads");
    let mut out = Vec::new();
    for game in corpus() {
        let roi = first_roi(&game);
        for frame in 1..=3 {
            let Some(prepared) = prepared_roi(&game, frame, &roi) else {
                continue;
            };
            let crops = detector.detect(&prepared).expect("detection runs");
            if crops.is_empty() {
                continue;
            }
            out.push((
                game.file_name().unwrap().to_string_lossy().to_string(),
                frame,
                crops.into_iter().map(|c| c.image).collect(),
            ));
        }
    }
    out
}

/// Real crops should be measurable — a crop the gate cannot fingerprint always
/// reads as changed, so recognition re-runs on every tick. A real corpus also
/// contains occasional blank/low-contrast crops (for example a subtitle box
/// that the detector kept after its text faded); those are intentionally safe
/// but unmeasurable, so the test requires the large majority to be measurable
/// rather than every single crop.
#[test]
fn real_detected_crops_are_measurable() {
    let all = detected();
    if all.is_empty() {
        eprintln!("skipping: no resources/ocr-models");
        return;
    }
    let mut measurable = 0;
    let mut unmeasurable = Vec::new();
    for (game, frame, crops) in &all {
        for (i, crop) in crops.iter().enumerate() {
            if anchor_of(crop).is_some() {
                measurable += 1;
            } else {
                unmeasurable.push(format!(
                    "{game}/{frame} crop {i} ({}x{})",
                    crop.width(),
                    crop.height()
                ));
            }
        }
    }
    let total = measurable + unmeasurable.len();
    assert!(measurable > 0, "no real crop was measurable");
    assert!(
        measurable * 10 >= total * 9,
        "more than 10% of real detected crops have no usable ink split: {unmeasurable:?}"
    );
}

/// The saving this gate actually delivers on real crops: an **identical** crop
/// still matches, so a subtitle rendered the same way two ticks running skips
/// recognition.
///
/// That is deliberately all this asserts. Measured here, even +/-2 luma of noise
/// pushes `call-of-duty-2/1#0` past the tolerance — so on real anti-aliased text
/// this gate is close to an exact-match test, and its usefulness depends on how
/// still the crop's own pixels are. Loosening it to absorb that noise would take
/// the tolerance past the point where a blanked word still registers (see the
/// module docs), which is not a trade this feature is allowed to make.
#[test]
fn an_identical_crop_still_matches() {
    let all = detected();
    if all.is_empty() {
        eprintln!("skipping: no resources/ocr-models");
        return;
    }
    for (game, frame, crops) in &all {
        for (i, crop) in crops.iter().enumerate() {
            let Some(a) = anchor_of(crop) else {
                // The gate cannot fingerprint this crop; it safely re-runs
                // recognition and is outside this assertion's scope.
                continue;
            };
            assert!(
                a.matches(crop),
                "{game}/{frame} crop {i}: identical crop read as changed"
            );
        }
    }
}

/// Pins the measurement the tight tolerance rests on: noise on a real crop moves
/// the profile by as much as a changed word does. If a future change makes this
/// pass, the two are separable after all and the tolerance can be revisited.
#[test]
fn noise_and_a_changed_word_are_not_separable_on_real_crops() {
    let all = detected();
    if all.is_empty() {
        eprintln!("skipping: no resources/ocr-models");
        return;
    }
    let mut overlapping = 0;
    for (_, _, crops) in &all {
        for crop in crops {
            let (Some(noise), Some(changed)) = (
                gr_ocr::testing::profile_delta(crop, &jitter(crop, 10, 6151)),
                gr_ocr::testing::profile_delta(crop, &blank_tail(crop, 0.10)),
            ) else {
                continue;
            };
            if noise.0 >= changed.0 {
                overlapping += 1;
            }
        }
    }
    assert!(
        overlapping > 0,
        "noise no longer swamps a changed word on any real crop — the          crop-signature tolerance may now be looseneable; re-run examples/crop_probe.rs"
    );
}

/// The no-miss property, with real teeth: a word vanishing from the end of a
/// real line, at **identical dimensions**, must never read as unchanged.
///
/// Cross-frame crops are not a useful test here — the detector returns different
/// box sizes for different sentences, and a dimension mismatch is already refused
/// up front, so such a comparison passes without exercising the tolerances.
#[test]
fn a_word_vanishing_from_a_real_line_is_never_read_as_unchanged() {
    let all = detected();
    if all.is_empty() {
        eprintln!("skipping: no resources/ocr-models");
        return;
    }
    let mut checked = 0;
    for (game, frame, crops) in &all {
        for (i, crop) in crops.iter().enumerate() {
            let Some(a) = anchor_of(crop) else {
                continue;
            };
            for frac in [0.10_f32, 0.25] {
                let blanked = blank_tail(crop, frac);
                assert!(
                    !a.matches(&blanked),
                    "{game}/{frame} crop {i}: blanking the last {:.0}% of the line \
                     read as unchanged — a dropped word would be swallowed",
                    frac * 100.0
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 0, "expected real crops to test against");
}

/// Blank the trailing `frac` of a crop to its corner background: a word
/// disappearing from the end of the line, at identical dimensions.
fn blank_tail(img: &DynamicImage, frac: f32) -> DynamicImage {
    let mut luma = img.to_luma8();
    let (w, h) = (luma.width(), luma.height());
    let x0 = (w as f32 * (1.0 - frac)) as u32;
    let bg = *luma.get_pixel(0, 0);
    for y in 0..h {
        for x in x0..w {
            luma.put_pixel(x, y, bg);
        }
    }
    DynamicImage::ImageLuma8(luma)
}
