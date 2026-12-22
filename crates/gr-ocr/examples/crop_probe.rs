//! Diagnostic: how much a real detected crop's ink profile moves under frame
//! noise, versus how much it moves when the text actually changes. The gap
//! between those two numbers is where the crop-signature tolerances belong.
//!
//! `cargo run -p gr-ocr --features mnn --example crop_probe`

#![cfg(feature = "mnn")]

use std::path::{Path, PathBuf};

use gr_core::{Preset, RoiPreset};
use gr_ocr::testing::profile_stats;
use gr_ocr::{GrDetector, PreprocessPipeline, TextDetector};
use image::DynamicImage;

fn first_roi(dir: &Path) -> RoiPreset {
    let raw = std::fs::read_to_string(dir.join("preset.json")).unwrap();
    let preset: Preset = serde_json::from_str(&raw).unwrap();
    preset.rois.into_iter().next().unwrap()
}

fn prepared_roi(dir: &Path, frame: u32, roi: &RoiPreset) -> Option<DynamicImage> {
    let path = dir.join(format!("{frame}.png"));
    if !path.is_file() {
        return None;
    }
    let img = image::open(&path).ok()?;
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

/// Blank the right-hand `frac` of the crop to its median-ish background: a word
/// vanishing from the end of the line, at identical dimensions.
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

fn main() {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/ocr-models");
    let detector = GrDetector::load(&models).expect("detector loads");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tweaks");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("preset.json").is_file())
        .collect();
    dirs.sort();

    println!("crop                              ink   noise:d_total d_cols d_rows   blank10%:d_total d_cols d_rows");
    for dir in dirs {
        let roi = first_roi(&dir);
        let game = dir.file_name().unwrap().to_string_lossy().to_string();
        for frame in 1..=3 {
            let Some(prepared) = prepared_roi(&dir, frame, &roi) else {
                continue;
            };
            for (i, c) in detector.detect(&prepared).unwrap().iter().enumerate() {
                let Some(base) = profile_stats(&c.image) else {
                    println!("{game}/{frame}#{i}: no ink split");
                    continue;
                };
                // Worst case over several noise seeds.
                let mut worst = (0u32, 0u32, 0u32);
                for seed in 1..6_u64 {
                    let n = profile_stats_vs(&c.image, &jitter(&c.image, 10, seed * 6151));
                    worst.0 = worst.0.max(n.0);
                    worst.1 = worst.1.max(n.1);
                    worst.2 = worst.2.max(n.2);
                }
                let blanked = profile_stats_vs(&c.image, &blank_tail(&c.image, 0.10));
                println!(
                    "{:<32} {:>6}   {:>6} {:>6} {:>6}   {:>8} {:>6} {:>6}",
                    format!(
                        "{game}/{frame}#{i} {}x{}",
                        c.image.width(),
                        c.image.height()
                    ),
                    base.0,
                    worst.0,
                    worst.1,
                    worst.2,
                    blanked.0,
                    blanked.1,
                    blanked.2
                );
            }
        }
    }
}

/// `(|d_total|, d_columns, d_rows)` of `other` measured against `base`'s rule.
fn profile_stats_vs(base: &DynamicImage, other: &DynamicImage) -> (u32, u32, u32) {
    gr_ocr::testing::profile_delta(base, other).unwrap_or((u32::MAX, u32::MAX, u32::MAX))
}
