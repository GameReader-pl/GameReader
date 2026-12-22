//! Runs the signal mask vectors shared with the preset editor's TypeScript
//! mirror (`src/lib/components/preset-editor/signal-mask.ts`), so the
//! on-frame mask the author tunes against cannot drift from the gate.

use std::fs;
use std::path::Path;

use gr_core::SubtitleDetectionConfig;
use gr_ocr::signal_mask::{self, SignalVerdict};
use image::{DynamicImage, Rgba, RgbaImage};
use serde::Deserialize;

#[derive(Deserialize)]
struct Vectors {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    config: SubtitleDetectionConfig,
    /// Row length; one row when absent.
    width: Option<usize>,
    pixels: Vec<[u8; 3]>,
    expected: Expected,
}

#[derive(Deserialize)]
struct Expected {
    per_signal: Vec<u32>,
    union: u32,
    /// Term counts per variant, checked when present.
    variants: Option<Vec<Vec<u32>>>,
    excluded: u32,
    floor: u32,
    ceilings: Vec<Option<u32>>,
    verdict: Verdict,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Verdict {
    Pass,
    BelowFloor,
    AboveCeiling { signal: usize },
    NoVariant,
}

impl From<Verdict> for SignalVerdict {
    fn from(verdict: Verdict) -> Self {
        match verdict {
            Verdict::Pass => Self::Pass,
            Verdict::BelowFloor => Self::BelowFloor,
            Verdict::AboveCeiling { signal } => Self::AboveCeiling { signal },
            Verdict::NoVariant => Self::NoVariant,
        }
    }
}

fn image_of(width: usize, pixels: &[[u8; 3]]) -> DynamicImage {
    assert_eq!(pixels.len() % width, 0, "pixels must fill whole rows");
    let to_u32 = |n: usize| u32::try_from(n).expect("vector frames are small");
    let mut img = RgbaImage::new(to_u32(width), to_u32(pixels.len() / width));
    for (i, [r, g, b]) in pixels.iter().enumerate() {
        img.put_pixel(
            to_u32(i % width),
            to_u32(i / width),
            Rgba([*r, *g, *b, 255]),
        );
    }
    DynamicImage::ImageRgba8(img)
}

#[test]
fn shared_vectors_match_the_rust_gate() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/signal_mask_vectors.json");
    let text = fs::read_to_string(&path).expect("signal mask vectors are checked in");
    let vectors: Vectors = serde_json::from_str(&text).expect("vectors parse");
    assert!(!vectors.cases.is_empty(), "the vector file must hold cases");

    for case in vectors.cases {
        case.config.validate().expect("vector configs are valid");
        let img = image_of(case.width.unwrap_or(case.pixels.len()), &case.pixels);
        let eval = signal_mask::evaluate(&img, &case.config);
        let expected = case.expected;
        let name = &case.name;
        assert_eq!(eval.per_signal, expected.per_signal, "{name}: per_signal");
        assert_eq!(eval.union, expected.union, "{name}: union");
        if let Some(variants) = &expected.variants {
            let counts: Vec<Vec<u32>> = eval
                .variants
                .iter()
                .map(|v| v.terms.iter().map(|t| t.count).collect())
                .collect();
            assert_eq!(&counts, variants, "{name}: variants");
        }
        assert_eq!(eval.excluded, expected.excluded, "{name}: excluded");
        assert_eq!(eval.total as usize, case.pixels.len(), "{name}: total");
        assert_eq!(eval.floor, expected.floor, "{name}: floor");
        assert_eq!(eval.ceilings, expected.ceilings, "{name}: ceilings");
        let verdict = SignalVerdict::from(expected.verdict);
        assert_eq!(eval.verdict, verdict, "{name}: verdict");
        assert_eq!(
            signal_mask::passes_fast(&img, &case.config),
            verdict.is_pass(),
            "{name}: passes_fast must agree with evaluate"
        );
    }
}
