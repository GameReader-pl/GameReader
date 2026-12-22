//! Real-model check that a preset reads the same subtitle at every resolution
//! when the game's interface grows with the screen.
//!
//! The synthetic `resolution_invariance` test proves the geometry and the
//! thresholds; this one proves it on real screenshots and the shipped models.
//! Each `tweaks/` frame is resampled with Lanczos to 720p, 1440p and 4K, which
//! is how a game whose UI scales with resolution would render it. The same
//! `preset.json` must then make the same decision (subtitle read, or frame
//! dropped) and read text matching the ground truth as well as at the native
//! resolution.
#![cfg(feature = "mnn")]

use std::path::{Path, PathBuf};

use gr_core::{Preset, RoiPreset, SubtitleEntry, SubtitleId, SubtitlesFile};
use gr_ocr::{GrDetector, GrRecognizer, OcrPipeline, PipelineSettings};
use image::imageops::FilterType;
use image::{DynamicImage, Rgba, RgbaImage};

const TARGETS: [(u32, u32); 3] = [(1280, 720), (2560, 1440), (3840, 2160)];
/// Ground-truth similarity a resampled frame may lose against the native read.
const SCORE_TOLERANCE: f64 = 0.05;
/// Below this the text no longer identifies its pack entry.
const MATCH_THRESHOLD: f64 = 0.85;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn pipeline() -> OcrPipeline {
    let models = root().join("resources/ocr-models");
    OcrPipeline::new(
        Box::new(GrDetector::load(&models).expect("OCR detector model loads")),
        Box::new(GrRecognizer::load(&models).expect("OCR recognizer model loads")),
        PipelineSettings::default(),
    )
}

fn load_roi(dataset: &Path) -> RoiPreset {
    let bytes = std::fs::read(dataset.join("preset.json")).expect("dataset has preset.json");
    let mut preset: Preset = serde_json::from_slice(&bytes).expect("preset.json parses");
    preset.rois.swap_remove(0)
}

/// Every emitted line, joined, after the production gates; empty when the
/// frame was dropped.
fn read(pipeline: &mut OcrPipeline, roi: &RoiPreset, frame: &DynamicImage) -> String {
    let rect = roi.spec().to_pixels(frame.width(), frame.height());
    let crop = frame.crop_imm(rect.x as u32, rect.y as u32, rect.width, rect.height);
    pipeline.reset_state();
    let lines = pipeline
        .recognize_one(roi, &crop)
        .expect("recognition runs");
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    texts.join(" ")
}

fn score(truth: &SubtitlesFile, text: &str) -> f64 {
    truth
        .find_by_text_fuzzy_with_score(text, 0.0)
        .map_or(0.0, |(score, _)| score)
}

fn check_dataset(name: &str, frames: &[&str]) {
    let dataset = root().join("tweaks").join(name);
    let roi = load_roi(&dataset);
    let mut pipeline = pipeline();
    for frame_name in frames {
        let truth_text = std::fs::read_to_string(dataset.join(format!("{frame_name}.txt")))
            .expect("frame has a ground-truth .txt");
        let truth = SubtitlesFile::from_entries(vec![SubtitleEntry {
            id: SubtitleId::new(frame_name.to_string()),
            text: truth_text.trim().to_owned(),
            texts: Default::default(),
        }]);
        let native = image::open(dataset.join(format!("{frame_name}.png"))).expect("frame opens");
        let native_text = read(&mut pipeline, &roi, &native);
        let native_score = score(&truth, &native_text);
        assert!(
            native_score >= MATCH_THRESHOLD,
            "{name}/{frame_name}: the native read must match its ground truth before resampling \
             proves anything; got {native_score:.3} for {native_text:?}"
        );

        for (width, height) in TARGETS {
            let resized = native.resize_exact(width, height, FilterType::Lanczos3);
            let text = read(&mut pipeline, &roi, &resized);
            let resized_score = score(&truth, &text);
            assert!(
                resized_score >= MATCH_THRESHOLD
                    && resized_score >= native_score - SCORE_TOLERANCE,
                "{name}/{frame_name} at {width}x{height}: read {text:?} (score {resized_score:.3}) \
                 against {native_text:?} at native (score {native_score:.3})"
            );
        }

        // The same frame with the subtitle painted out is dropped at every
        // resolution, so a pass above is not the preset passing everything.
        let blank = blank_roi(&native, &roi);
        for (width, height) in TARGETS {
            let resized = blank.resize_exact(width, height, FilterType::Lanczos3);
            let text = read(&mut pipeline, &roi, &resized);
            assert!(
                text.is_empty(),
                "{name}/{frame_name} without its subtitle at {width}x{height} read {text:?}"
            );
        }
    }
}

/// The frame with its subtitle area filled with the area's darkest colour.
fn blank_roi(frame: &DynamicImage, roi: &RoiPreset) -> DynamicImage {
    let rect = roi.spec().to_pixels(frame.width(), frame.height());
    let mut pixels: RgbaImage = frame.to_rgba8();
    for y in rect.y as u32..rect.y as u32 + rect.height {
        for x in rect.x as u32..rect.x as u32 + rect.width {
            pixels.put_pixel(x, y, Rgba([8, 8, 8, 255]));
        }
    }
    DynamicImage::ImageRgba8(pixels)
}

#[test]
fn metro_exodus_reads_the_same_subtitles_at_every_resolution() {
    check_dataset("metro-exodus", &["1", "2"]);
}

#[test]
fn mafia_2_reads_the_same_subtitle_at_every_resolution() {
    check_dataset("mafia-2", &["1"]);
}
