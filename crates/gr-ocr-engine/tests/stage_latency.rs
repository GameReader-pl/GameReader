//! What one real frame costs per stage, end to end.
//!
//! `detect_ms` / `recognize_ms` in the live session pump wrap `spawn_blocking`
//! and a mutex acquire around these calls, so when they read far higher than
//! what this reports the extra is queueing/contention, not compute.
//!
//! Run with:
//! `cargo test -p gr-ocr-engine --features mnn --test stage_latency -- --nocapture --ignored`
#![cfg(feature = "mnn")]

use std::path::{Path, PathBuf};

use gr_ocr_engine::{ModelManifest, OcrEngine};
use image::DynamicImage;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn subtitle_roi(path: &Path) -> DynamicImage {
    let img = image::open(path).expect("benchmark frame decodes");
    let (w, h) = (img.width() as f32, img.height() as f32);
    let crop = img.crop_imm(
        (0.212_224_1 * w) as u32,
        (0.793_518_8 * h) as u32,
        (0.575_551_8 * w) as u32,
        (0.206_481_2 * h) as u32,
    );
    DynamicImage::ImageLuma8(crop.to_luma8())
}

#[test]
#[ignore = "diagnostic: run manually with --nocapture"]
fn report_per_stage_latency_on_a_real_frame() {
    let dir = repo_root().join("resources/ocr-models");
    if !dir.join("det.mnn").is_file() {
        eprintln!("skipping: no resources/ocr-models");
        return;
    }
    let manifest = ModelManifest::for_dir(&dir).expect("built-in config is valid");
    let factory = gr_ocr_engine::MnnBackendFactory::cpu(4).expect("CPU runtime is available");
    let mut engine = OcrEngine::load(manifest, &factory).expect("PP-OCRv6 loads");

    let frame = subtitle_roi(&repo_root().join("tweaks/gta3de/1.png"));
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!("\n=== per-stage latency on a real subtitle frame ({profile} build) ===");
    println!("frame: {}x{}", frame.width(), frame.height());

    // Warm: first call pays session creation, which the live pipeline pays once.
    let _ = engine.detector().detect_and_crop(&frame).expect("detects");

    const N: u32 = 10;
    let mut detect_ms = 0.0;
    let mut recognize_ms = 0.0;
    let mut crops_seen = 0;
    for _ in 0..N {
        let start = std::time::Instant::now();
        let detected = engine.detector().detect_and_crop(&frame).expect("detects");
        detect_ms += start.elapsed().as_secs_f64() * 1000.0;
        crops_seen = detected.len();

        let crops: Vec<&DynamicImage> = detected.iter().map(|(_, image)| image).collect();
        let start = std::time::Instant::now();
        let _ = engine.recognizer().recognize(&crops).expect("recognizes");
        recognize_ms += start.elapsed().as_secs_f64() * 1000.0;
    }

    println!("crops per frame: {crops_seen}");
    println!(
        "detect    (preprocess + MNN + postprocess): {:7.1} ms",
        detect_ms / f64::from(N)
    );
    println!(
        "recognize (preprocess + MNN + CTC decode) : {:7.1} ms",
        recognize_ms / f64::from(N)
    );
    println!(
        "total per frame                           : {:7.1} ms",
        (detect_ms + recognize_ms) / f64::from(N)
    );
    println!("=== end ===\n");
}
