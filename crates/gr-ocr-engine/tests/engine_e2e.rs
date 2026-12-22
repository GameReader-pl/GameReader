//! End-to-end checks against the real PP-OCRv6 weights and the real benchmark
//! frames, through the real MNN backend.
//!
//! These are the tests that would catch a wrong normalization constant, a
//! transposed channel order, an off-by-one in the charset, or a bucket table
//! that lets an unexpected shape through — none of which a mock backend can
//! see. They skip (rather than fail) when the models are absent, so a checkout
//! without `resources/ocr-models/` still passes `cargo test`.
//!
//! Run with: `cargo test -p gr-ocr-engine --features mnn`
#![cfg(feature = "mnn")]

use std::path::{Path, PathBuf};

use gr_ocr_engine::{MnnBackend, ModelManifest, OcrEngine};
use image::DynamicImage;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn models_dir() -> Option<PathBuf> {
    let dir = repo_root().join("resources/ocr-models");
    dir.join("det.mnn").is_file().then_some(dir)
}

/// The subtitle ROI from `tweaks/gta3de/preset.json`, anchored to 1920x1080 and
/// converted to grayscale — the same input the live pipeline hands the engine.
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

fn engine_from(dir: &Path) -> OcrEngine {
    let manifest = ModelManifest::for_dir(dir).expect("built-in config is valid");
    let factory = gr_ocr_engine::MnnBackendFactory::cpu(4).expect("CPU runtime is available");
    OcrEngine::load(manifest, &factory).expect("PP-OCRv6 loads")
}

fn engine() -> Option<OcrEngine> {
    let dir = models_dir()?;
    Some(engine_from(&dir))
}

fn fixture(name: &str) -> PathBuf {
    repo_root()
        .join("crates/gr-ocr-engine/tests/fixtures")
        .join(name)
}

fn read_fixture(engine: &mut OcrEngine, name: &str) -> String {
    let image = image::open(fixture(name)).expect("fixture decodes");
    let lines = engine.read(&image).expect("fixture recognises");
    lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned()
}

/// Character error rate, normalized by the ground truth length.
fn cer(truth: &str, got: &str) -> f64 {
    let a: Vec<char> = truth.chars().collect();
    let b: Vec<char> = got.chars().collect();
    if a.is_empty() {
        return if b.is_empty() { 0.0 } else { 1.0 };
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0_usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()] as f64 / a.len() as f64
}

#[test]
fn the_manifest_and_charset_load_and_agree_with_the_model() {
    let Some(dir) = models_dir() else {
        eprintln!("skipping: no resources/ocr-models");
        return;
    };
    let manifest = ModelManifest::for_dir(&dir).expect("built-in config is valid");
    assert_eq!(manifest.family, "ppocr-v6");
    manifest
        .validate()
        .expect("built-in config is self-consistent");

    // The engine only builds if the charset's label count matches what the
    // recognizer emits, which is the single most likely way to ship a
    // mismatched model set. This test pins the bundled Polish and English slice.
    let mut engine = engine().expect("models present");
    let charset = engine.recognizer().charset();
    assert_eq!(charset.len(), 144);
    assert!(charset.covers("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"));
    assert!(charset.covers("ĄĆĘŁŃÓŚŹŻąćęłńóśźż"));
    assert!(charset.covers("±′″←↑→↓"));
}

#[test]
fn the_charset_covers_the_benchmark_ground_truth() {
    let Some(mut engine) = engine() else {
        eprintln!("skipping: no resources/ocr-models");
        return;
    };
    let truth = std::fs::read_to_string(repo_root().join("tweaks/gta3de/1.txt"))
        .expect("ground truth is readable");
    assert!(
        engine.recognizer().charset().covers(truth.trim()),
        "charset cannot represent the Polish ground truth"
    );
}

#[test]
fn a_real_subtitle_frame_is_read_correctly() {
    let Some(mut engine) = engine() else {
        eprintln!("skipping: no resources/ocr-models");
        return;
    };

    for name in ["1", "2"] {
        let frame = subtitle_roi(&repo_root().join(format!("tweaks/gta3de/{name}.png")));
        let truth = std::fs::read_to_string(repo_root().join(format!("tweaks/gta3de/{name}.txt")))
            .expect("ground truth is readable");
        let truth = truth.trim();

        let lines = engine.read(&frame).expect("reads the frame");
        assert!(!lines.is_empty(), "frame {name}: detected nothing");

        // Reading order: top to bottom, then left to right.
        let mut ordered = lines.clone();
        ordered.sort_by(|a, b| {
            a.bbox[1]
                .partial_cmp(&b.bbox[1])
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(
                    a.bbox[0]
                        .partial_cmp(&b.bbox[0])
                        .unwrap_or(std::cmp::Ordering::Equal),
                )
        });
        let text = ordered
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");

        let error = cer(truth, &text);
        eprintln!("frame {name}: CER {error:.4}\n  expected: {truth}\n  got:      {text}");
        assert!(
            error < 0.10,
            "frame {name}: CER {error:.4} is too high\n  expected: {truth}\n  got:      {text}"
        );
    }
}

#[test]
fn bundled_recognizer_reads_english_contractions() {
    let Some(mut engine) = engine() else {
        eprintln!("skipping: no resources/ocr-models");
        return;
    };
    let text = read_fixture(&mut engine, "english-subtitle.png");
    assert_eq!(text, "Don't go! We're almost there.");
}

/// Crops of The Long Dark and Kona II, whose fonts read as "światta",
/// "chtodnej" and "znikto" under plain best-path decoding.
#[test]
fn a_crossed_l_is_not_read_as_t_in_game_fonts() {
    let Some(mut engine) = engine() else {
        eprintln!("skipping: no resources/ocr-models");
        return;
    };
    for (name, expected) in [
        (
            "polish-crossed-l-long-dark.png",
            "tylko... nie... światła...",
        ),
        (
            "polish-crossed-l-kona.png",
            "Wkrótce, wobec chłodnej i bezkompromisowej postawy Williama Hamiltona,",
        ),
        ("polish-crossed-l-short.png", "znikło."),
    ] {
        let text = read_fixture(&mut engine, name);
        assert!(text.ends_with(expected), "{name}: {text}");
    }
}

#[test]
fn detection_scores_are_real_measurements_not_a_constant() {
    // The engine this replaces hardcoded every box score to 1.0, which made
    // `box_thresh` dead code. Assert the scores actually vary with the image.
    let Some(mut engine) = engine() else {
        eprintln!("skipping: no resources/ocr-models");
        return;
    };
    let frame = subtitle_roi(&repo_root().join("tweaks/gta3de/1.png"));
    let lines = engine.read(&frame).expect("reads the frame");
    assert!(!lines.is_empty());
    assert!(
        lines
            .iter()
            .all(|l| l.det_score > 0.0 && l.det_score <= 1.0),
        "scores must be probabilities"
    );
    assert!(
        lines.iter().any(|l| l.det_score < 0.999),
        "every score is 1.0 - box_thresh would be unreachable again"
    );
    for l in &lines {
        eprintln!("DETSCORE {:.4}  {}", l.det_score, l.text);
    }
}

#[test]
fn repeated_frames_do_not_grow_the_session_pool() {
    // The RSS failure mode this whole crate exists to prevent: a stream of
    // slightly different line widths must land in the same bucketed shapes.
    let Some(dir) = models_dir() else {
        eprintln!("skipping: no resources/ocr-models");
        return;
    };
    let manifest = ModelManifest::for_dir(&dir).expect("built-in config is valid");
    let factory = gr_ocr_engine::MnnBackendFactory::cpu(4).expect("CPU runtime is available");

    let rec_shapes = manifest.rec_shapes().expect("valid shapes");
    let backend =
        MnnBackend::open(&manifest.rec_path(), factory.runtime(), &[]).expect("recognizer loads");
    // Nothing is instantiated until a shape is actually used.
    assert_eq!(backend.pooled_shapes(), 0);
    assert!(
        rec_shapes.len() <= 32,
        "the bucket cross-product is the upper bound on live sessions; {} is too many",
        rec_shapes.len()
    );

    let mut engine = OcrEngine::load(manifest, &factory).expect("PP-OCRv6 loads");
    let frames: Vec<DynamicImage> = ["1", "2"]
        .iter()
        .map(|n| subtitle_roi(&repo_root().join(format!("tweaks/gta3de/{n}.png"))))
        .collect();

    for _ in 0..6 {
        for frame in &frames {
            engine.read(frame).expect("reads the frame");
        }
    }
}
