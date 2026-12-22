//! Temporary diagnostic: per-line bbox, det score, confidence, text for one frame.
//! `cargo run --release -p gr-ocr-engine --features mnn --example line_probe -- tweaks/mafia-2/1.png [max_width]`

use std::path::{Path, PathBuf};

use gr_ocr_engine::{MemoryMode, ModelManifest, OcrEngine, PowerMode, Precision, RuntimeConfig};
use image::DynamicImage;

fn main() {
    let mut argv = std::env::args().skip(1);
    let frame_path = argv.next().expect("frame path");
    let max_width: Option<u32> = argv.next().and_then(|v| v.parse().ok());

    let models = PathBuf::from("resources/ocr-models");
    let mut manifest = ModelManifest::for_dir(&models).expect("manifest");
    if let Some(w) = max_width {
        manifest.rec.width_buckets.retain(|b| *b < w);
        manifest.rec.width_buckets.push(w);
    }
    let config = RuntimeConfig::default()
        .with_threads(4)
        .with_precision(Precision::Normal)
        .with_memory(MemoryMode::Low)
        .with_power(PowerMode::High);
    let factory = gr_ocr_engine::MnnBackendFactory::new(config).expect("runtime");
    let mut engine = OcrEngine::load(manifest, &factory).expect("engine");

    let preset_path = Path::new(&frame_path).parent().unwrap().join("preset.json");
    let preset = std::fs::read_to_string(&preset_path).expect("preset");
    let field = |name: &str| -> f32 {
        let key = format!("\"{name}\"");
        let at = preset.find(&key).expect("key");
        let rest = &preset[at + key.len()..];
        let start = rest
            .find(|c: char| c.is_ascii_digit() || c == '-' || c == '.')
            .unwrap();
        let rest = &rest[start..];
        let end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '-' || c == '.' || c == 'e'))
            .unwrap_or(rest.len());
        rest[..end].parse().expect("number")
    };
    let (rx, ry, rw, rh) = (field("x"), field("y"), field("width"), field("height"));

    let img = image::open(&frame_path).expect("frame");
    let (w, h) = (img.width() as f32, img.height() as f32);
    println!(
        "frame {}x{} roi px: x={} y={} w={} h={}",
        w,
        h,
        (rx * w) as u32,
        (ry * h) as u32,
        (rw * w) as u32,
        (rh * h) as u32
    );
    let crop = img.crop_imm(
        (rx * w) as u32,
        (ry * h) as u32,
        (rw * w) as u32,
        (rh * h) as u32,
    );
    let luma = DynamicImage::ImageLuma8(crop.to_luma8());

    let det_boxes = engine.detector().detect(&luma).expect("detect");
    println!("detector boxes: {}", det_boxes.len());
    for b in &det_boxes {
        let b = b.bounds();
        println!(
            "  box [{:.0}, {:.0}, {:.0}, {:.0}] size {:.0}x{:.0} aspect {:.1} score {:.4}",
            b[0],
            b[1],
            b[2],
            b[3],
            b[2] - b[0],
            b[3] - b[1],
            (b[2] - b[0]) / (b[3] - b[1]),
            {
                // re-detect score via read below; print 0 here
                0.0
            }
        );
    }

    let lines = engine.read(&luma).expect("read");
    println!("lines: {}", lines.len());
    for l in &lines {
        println!(
            "  bbox [{:.0}, {:.0}, {:.0}, {:.0}] det {:.4} conf {:.4} text: {}",
            l.bbox[0], l.bbox[1], l.bbox[2], l.bbox[3], l.det_score, l.confidence, l.text
        );
    }

    let pairs = engine.detector().detect_and_crop(&luma).expect("crops");
    for (i, (b, crop)) in pairs.iter().enumerate() {
        let out = format!("{frame_path}.crop{i}.png");
        crop.save(&out).expect("saves");
        println!(
            "saved {out} ({}x{}) from box {:?}",
            crop.width(),
            crop.height(),
            b.bounds()
        );
    }
}
