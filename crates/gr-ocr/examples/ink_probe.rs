//! Diagnostic: what the whole-ROI hold fingerprint measures on the real frames
//! under `tweaks/`, and whether it survives a moving background.
//!
//! Run with `cargo run -p gr-ocr --example ink_probe`.

use std::path::Path;

use gr_core::{Preset, RoiPreset};
use gr_ocr::testing::hold_anchor;
use image::DynamicImage;

/// The raw ROI crop — no preprocessing, because the hold fingerprint keys on the
/// subtitle's colour and grayscale would destroy it.
fn raw_roi(dir: &Path, frame: u32, roi: &RoiPreset) -> Option<DynamicImage> {
    let path = dir.join(format!("{frame}.png"));
    if !path.is_file() {
        return None;
    }
    let img = image::open(&path).ok()?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    Some(img.crop_imm(
        (roi.rect.x as f32 * w) as u32,
        (roi.rect.y as f32 * h) as u32,
        (roi.rect.width as f32 * w) as u32,
        (roi.rect.height as f32 * h) as u32,
    ))
}

/// Repaint every pixel that is *not* subtitle-coloured with deterministic noise:
/// the scene moving behind a subtitle that has not changed.
fn perturb_background(img: &DynamicImage, cfg: &gr_core::SubtitleDetectionConfig) -> DynamicImage {
    let mut rgba = img.to_rgba8();
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    for px in rgba.pixels_mut() {
        let is_signal = cfg.signals.iter().any(|s| {
            px.0[0].abs_diff(s.color[0]) <= s.tolerance
                && px.0[1].abs_diff(s.color[1]) <= s.tolerance
                && px.0[2].abs_diff(s.color[2]) <= s.tolerance
        });
        if is_signal {
            continue;
        }
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let b = state.to_le_bytes();
        // Anything but the subtitle colour: a scene that changed completely.
        px.0[0] = b[0] / 2;
        px.0[1] = b[1] / 2;
        px.0[2] = b[2] / 2;
    }
    DynamicImage::ImageRgba8(rgba)
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tweaks");
    let mut dirs: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("preset.json").is_file())
        .collect();
    dirs.sort();

    for dir in dirs {
        let raw = std::fs::read_to_string(dir.join("preset.json")).unwrap();
        let preset: Preset = serde_json::from_str(&raw).unwrap();
        let roi = preset.rois.into_iter().next().unwrap();
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let cfg = roi.signal_detection.clone();
        println!(
            "\n=== {name} · signals {:?}",
            cfg.as_ref().map(|c| c.signals.len())
        );
        if cfg.is_none() {
            println!("  no signal_detection → no hold possible; detection runs every tick");
        }

        let frames: Vec<(u32, DynamicImage)> = (1..=3)
            .filter_map(|n| raw_roi(&dir, n, &roi).map(|img| (n, img)))
            .collect();

        for (n, img) in &frames {
            let anchor = hold_anchor(img, cfg.as_ref());
            match (&anchor, &cfg) {
                (Some(a), Some(c)) => {
                    let px = img.width() * img.height();
                    let moved = perturb_background(img, c);
                    println!(
                        "  frame {n}: {}x{} signal_px={} ({:.2}%) holds_over_moving_bg={}",
                        img.width(),
                        img.height(),
                        a.ink_total(),
                        100.0 * f64::from(a.ink_total()) / f64::from(px),
                        a.matches(&moved)
                    );
                    // Must never hold against a different subtitle.
                    for (m, other) in &frames {
                        if m != n {
                            println!("    vs frame {m}: matches={}", a.matches(other));
                        }
                    }
                }
                _ => println!("  frame {n}: no anchor"),
            }
        }
    }
}
