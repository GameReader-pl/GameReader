//! Reordering batches must preserve real-model text and confidence.
#![cfg(feature = "mnn")]

use std::path::{Path, PathBuf};

use gr_ocr_engine::{Detector, MnnBackendFactory, ModelManifest, Recognizer};
use image::DynamicImage;

fn frames(root: &Path) -> Vec<(PathBuf, DynamicImage)> {
    let mut frames = Vec::new();
    for dataset in [
        "gta3de",
        "broken-sword-shadow-of-the-templars-reforged",
        "call-of-duty-2",
        "mafia-2",
    ] {
        let dir = root.join("tweaks").join(dataset);
        let preset: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("preset.json")).expect("preset is readable"),
        )
        .expect("preset is JSON");
        let roi = &preset["rois"][0];
        let field = |name: &str| roi["rect"][name].as_f64().expect("ROI fraction") as f32;
        let invert = roi["preprocessing"]
            .as_array()
            .expect("preprocessing list")
            .iter()
            .any(|step| step["kind"].as_str() == Some("invert"));
        let mut paths: Vec<_> = std::fs::read_dir(&dir)
            .expect("dataset exists")
            .map(|entry| entry.expect("dataset entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
            .collect();
        paths.sort();
        assert!(!paths.is_empty(), "{} has no frames", dir.display());
        for path in paths {
            let image = image::open(&path).expect("frame decodes");
            let (w, h) = (image.width() as f32, image.height() as f32);
            let mut frame = image
                .crop_imm(
                    (field("x") * w) as u32,
                    (field("y") * h) as u32,
                    (field("width") * w) as u32,
                    (field("height") * h) as u32,
                )
                .grayscale();
            if invert {
                frame.invert();
            }
            frames.push((path, frame));
        }
    }
    frames
}

#[test]
fn reusing_shapes_preserves_exact_outputs_across_the_four_game_corpus() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let models = root.join("resources/ocr-models");
    if !models.join("det.mnn").is_file() {
        eprintln!("skipping: no resources/ocr-models");
        return;
    }
    let manifest = ModelManifest::for_dir(&models).expect("manifest");
    let factory = MnnBackendFactory::cpu(4).expect("four-thread CPU runtime");
    let mut detector = Detector::load(&manifest, &factory).expect("detector");
    // Detect once so fresh-versus-resized detector rounding cannot obscure a
    // recognition scheduling regression. Every recognizer gets identical pixels.
    let frames: Vec<_> = frames(&root)
        .into_iter()
        .map(|(path, frame)| {
            let crops = detector
                .detect_and_crop(&frame)
                .expect("detected crops")
                .into_iter()
                .map(|(_, crop)| crop)
                .collect::<Vec<_>>();
            (path, crops)
        })
        .collect();
    let expected: Vec<_> = frames
        .iter()
        .map(|(_, crops)| {
            // A fresh recognizer has no remembered shape: its first call uses the
            // original ascending schedule, providing an independent reference.
            Recognizer::load(&manifest, &factory)
                .expect("reference recognizer")
                .recognize(&crops.iter().collect::<Vec<_>>())
                .expect("reference output")
        })
        .collect();
    let mut recognizer = Recognizer::load(&manifest, &factory).expect("recognizer");
    for _ in 0..2 {
        for ((path, crops), reference) in frames.iter().zip(&expected) {
            // Repeated frames exercise both execution orders; changing frames
            // also covers the session retaining a shape from a different ROI.
            for _ in 0..3 {
                let actual = recognizer
                    .recognize(&crops.iter().collect::<Vec<_>>())
                    .expect("recognizes crops");
                assert_eq!(&actual, reference, "{} changed output", path.display());
                if path
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|name| name == "mafia-2")
                {
                    assert_eq!(actual.len(), 2, "both Mafia subtitle lines must remain");
                    assert!(
                        actual.iter().all(|line| line.confidence >= 0.6),
                        "both lines must clear the default production confidence gate"
                    );
                }
            }
        }
    }
}
