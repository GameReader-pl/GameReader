//! Print raw OCR boxes and the final preview output for a dataset's preset.
//! `cargo run -p gr-ocr --features mnn --example preset_probe -- tweaks/metro-exodus`
//! Optional arguments: preset JSON path, then an installed subtitles JSON path.

use std::path::{Path, PathBuf};

use gr_core::{Preset, SubtitleEntry, SubtitleId, SubtitlesFile};
use gr_ocr::{GrDetector, GrRecognizer, OcrPipeline, PipelineSettings, PreviewImages};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("expected dataset directory")?,
    );
    let preset_path = std::env::args()
        .nth(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| directory.join("preset.json"));
    let preset: Preset = serde_json::from_slice(&std::fs::read(preset_path)?)?;
    let installed = std::env::args()
        .nth(3)
        .map(|path| -> Result<_, Box<dyn std::error::Error>> {
            Ok(SubtitlesFile::parse(serde_json::from_slice(
                &std::fs::read(path)?,
            )?)?)
        })
        .transpose()?;
    let roi = preset.rois.first().ok_or("preset has no ROI")?;
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/ocr-models");
    let mut pipeline = OcrPipeline::new(
        Box::new(GrDetector::load(&models)?),
        Box::new(GrRecognizer::load(&models)?),
        PipelineSettings::default(),
    );
    let mut paths = std::fs::read_dir(&directory)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    paths.retain(|path| path.extension().is_some_and(|extension| extension == "png"));
    paths.sort();
    for path in paths {
        let image = image::open(&path)?;
        let rect = roi.spec().to_pixels(image.width(), image.height());
        let crop = image.crop_imm(
            rect.x.max(0) as u32,
            rect.y.max(0) as u32,
            rect.width,
            rect.height,
        );
        pipeline.reset_state();
        let mut images = PreviewImages::default();
        let result = pipeline.recognize_one_with_timings(roi, &crop, Some(&mut images))?;
        println!("{} ROI {rect:?}", path.display());
        if let Some(signal) = &roi.signal_detection {
            println!(
                "  signal pixels: {:?}",
                gr_ocr::signal_mask::count_per_signal(&crop, signal)
            );
        }
        // What each line looks like on the raw capture, against the preset's
        // line-appearance check when it has one (see `gr_core::LineAppearance`).
        let boxes: Vec<[f64; 4]> = result
            .recognized_raw
            .iter()
            .filter_map(|l| l.bbox)
            .collect();
        let inspections = match &images.preprocessed {
            Some(prepared) => gr_ocr::line_appearance::inspect_boxes(
                &crop,
                prepared.width(),
                prepared.height(),
                &boxes,
                roi.line_appearance.as_ref(),
            ),
            None => Vec::new(),
        };
        for (i, line) in result.recognized_raw.iter().enumerate() {
            println!(
                "  raw {:?} {:.4}: {}",
                line.bbox, line.confidence, line.text
            );
            if let Some(inspection) = inspections.get(i) {
                println!("    appearance {inspection:?}");
            }
        }
        for line in &result.lines {
            println!("  emitted {:.4}: {}", line.confidence, line.text);
            if let Some(pack) = &installed {
                if let Some((score, entry)) = pack.find_by_text_fuzzy_with_score(&line.text, 0.0) {
                    println!(
                        "  nearest installed entry: score={score:.4} id={:?} text={}",
                        entry.id, entry.text
                    );
                }
            }
            let truth_path = path.with_extension("txt");
            if truth_path.is_file() {
                let pack = SubtitlesFile::from_entries(vec![SubtitleEntry {
                    id: SubtitleId::new("expected"),
                    text: std::fs::read_to_string(truth_path)?.trim().to_owned(),
                    texts: Default::default(),
                }]);
                println!(
                    "  expected-text match at 0.85: {:?}",
                    pack.find_by_text_fuzzy_with_score(&line.text, 0.85)
                        .map(|(score, _)| score)
                );
            }
        }
        println!(
            "  rejected: {:?} {:?}",
            result.rejected_reason, result.rejected_text
        );
    }
    Ok(())
}
