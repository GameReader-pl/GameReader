//! Per-frame compute against the live capture cadence, on the real game frames.
//!
//! `gr-ocr`'s base capture interval is 250 ms (`Cadence`, backing off to 500 ms
//! when quiet), and `gr-ocr-mnn`'s `run_lock` serializes detection against
//! recognition, so a frame's budget is `detect + recognize < interval`. Exceed
//! it and the bounded channels back up; because the session pump measures
//! `detect_ms`/`recognize_ms` *around* `spawn_blocking` and a mutex acquire,
//! that queue wait is folded into those numbers and they inflate far past the
//! actual compute.
//!
//! Run with:
//! `cargo test -p gr-ocr-engine --features mnn --test throughput_budget -- --nocapture --ignored`
#![cfg(feature = "mnn")]

use std::path::{Path, PathBuf};

use gr_ocr_engine::{ModelManifest, OcrEngine};
use image::DynamicImage;

/// The base capture interval a frame's compute has to fit inside.
const CAPTURE_INTERVAL_MS: f64 = 250.0;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `(game, frames, roi as x/y/w/h fractions)` straight out of each preset.json.
const GAMES: &[(&str, &[&str], [f32; 4])] = &[
    (
        "gta3de",
        &["1", "2"],
        [0.212_224_1, 0.793_518_8, 0.575_551_8, 0.206_481_2],
    ),
    (
        "call-of-duty-2",
        &["1", "2"],
        [0.124_474_79, 0.751_634, 0.513_130_25, 0.123_249_3],
    ),
    (
        "broken-sword-shadow-of-the-templars-reforged",
        &["1", "2", "3"],
        [0.15, 0.741_854_64, 0.7, 0.258_145_36],
    ),
];

fn roi(path: &Path, rect: [f32; 4]) -> DynamicImage {
    let img = image::open(path).expect("frame decodes");
    let (w, h) = (img.width() as f32, img.height() as f32);
    let crop = img.crop_imm(
        (rect[0] * w) as u32,
        (rect[1] * h) as u32,
        (rect[2] * w) as u32,
        (rect[3] * h) as u32,
    );
    DynamicImage::ImageLuma8(crop.to_luma8())
}

#[test]
#[ignore = "diagnostic: run manually with --nocapture"]
fn report_throughput_against_the_capture_interval() {
    let dir = repo_root().join("resources/ocr-models");
    if !dir.join("det.mnn").is_file() {
        eprintln!("skipping: no resources/ocr-models");
        return;
    }
    let manifest = ModelManifest::for_dir(&dir).expect("built-in config is valid");
    let factory = gr_ocr_engine::MnnBackendFactory::cpu(4).expect("CPU runtime is available");
    let mut engine = OcrEngine::load(manifest, &factory).expect("PP-OCRv6 loads");

    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!("\n=== per-frame compute vs {CAPTURE_INTERVAL_MS:.0} ms capture interval ({profile}, idle machine) ===");
    println!(
        "{:<46} {:>11} {:>8} {:>10} {:>8} {:>8}",
        "game / frame", "roi", "crops", "detect ms", "rec ms", "total"
    );

    for (game, frames, rect) in GAMES {
        for name in *frames {
            let path = repo_root().join(format!("tweaks/{game}/{name}.png"));
            if !path.is_file() {
                continue;
            }
            let frame = roi(&path, *rect);
            let dims = format!("{}x{}", frame.width(), frame.height());

            // Warm, so session creation isn't charged to the first frame.
            let _ = engine.detector().detect_and_crop(&frame).expect("detects");

            const N: u32 = 5;
            let (mut det_ms, mut rec_ms, mut crops_n) = (0.0, 0.0, 0);
            for _ in 0..N {
                let start = std::time::Instant::now();
                let detected = engine.detector().detect_and_crop(&frame).expect("detects");
                det_ms += start.elapsed().as_secs_f64() * 1000.0;
                crops_n = detected.len();

                let crops: Vec<&DynamicImage> = detected.iter().map(|(_, i)| i).collect();
                let start = std::time::Instant::now();
                let _ = engine.recognizer().recognize(&crops).expect("recognizes");
                rec_ms += start.elapsed().as_secs_f64() * 1000.0;
            }
            let (det_ms, rec_ms) = (det_ms / f64::from(N), rec_ms / f64::from(N));
            let total = det_ms + rec_ms;
            let verdict = if total > CAPTURE_INTERVAL_MS {
                " OVER BUDGET"
            } else {
                ""
            };
            println!(
                "{:<46} {dims:>11} {crops_n:>8} {det_ms:>10.1} {rec_ms:>8.1} {total:>8.1}{verdict}",
                format!("{game}/{name}")
            );
        }
    }
    println!(
        "\nNote: an idle machine. A running game competes for the same cores, so\n\
         live compute is a multiple of this — and the run_lock serializes det+rec."
    );
    println!("=== end ===\n");
}
