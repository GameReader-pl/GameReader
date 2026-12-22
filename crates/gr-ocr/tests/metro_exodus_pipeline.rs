//! Real-model guard for the Metro Exodus preset, including production gates.
#![cfg(feature = "mnn")]

use std::path::Path;

use gr_core::{Preset, SubtitleEntry, SubtitleId, SubtitlesFile};
use gr_ocr::{GrDetector, GrRecognizer, OcrPipeline, PipelineSettings};

#[test]
fn metro_exodus_frames_preserve_complete_dialogue_without_speaker_labels() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dataset = root.join("tweaks/metro-exodus");
    let preset: Preset =
        serde_json::from_slice(&std::fs::read(dataset.join("preset.json")).unwrap()).unwrap();
    let roi = &preset.rois[0];
    let models = root.join("resources/ocr-models");
    let mut pipeline = OcrPipeline::new(
        Box::new(GrDetector::load(&models).unwrap()),
        Box::new(GrRecognizer::load(&models).unwrap()),
        PipelineSettings::default(),
    );
    let pack = SubtitlesFile::from_entries(
        (1..=2)
            .map(|frame| SubtitleEntry {
                id: SubtitleId::new(frame.to_string()),
                text: std::fs::read_to_string(dataset.join(format!("{frame}.txt")))
                    .unwrap()
                    .trim()
                    .to_owned(),
                texts: Default::default(),
            })
            .collect(),
    );
    for frame in 1..=2 {
        let image = image::open(dataset.join(format!("{frame}.png"))).unwrap();
        let rect = roi.spec().to_pixels(image.width(), image.height());
        let crop = image.crop_imm(rect.x as u32, rect.y as u32, rect.width, rect.height);
        pipeline.reset_state();
        let lines = pipeline.recognize_one(roi, &crop).unwrap();
        assert_eq!(lines.len(), 1, "frame {frame}: {lines:?}");
        let text = &lines[0].text;
        let expected_start = if frame == 1 { "I" } else { "Z drogi" };
        assert!(text.starts_with(expected_start), "frame {frame}: {text}");
        let ending = if frame == 1 {
            "Geigera."
        } else {
            "pielęgniarki?"
        };
        assert!(text.ends_with(ending), "frame {frame}: {text}");
        let (_, entry) = pack
            .find_by_text_fuzzy_with_score(text, 0.85)
            .unwrap_or_else(|| panic!("frame {frame} does not match: {text}"));
        assert_eq!(entry.id, SubtitleId::new(frame.to_string()));
    }
}
