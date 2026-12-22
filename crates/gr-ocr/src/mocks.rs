//! Test doubles for the two model traits.
//!
//! Always compiled, not `#[cfg(test)]`: the sync `OcrPipeline` and the async
//! provider are both generic over the traits, and their tests — plus
//! `pipeline_cache` — construct pipelines from these without pulling MNN in.

use image::{DynamicImage, Rgba, RgbaImage};

use crate::engine::{DetectedCrop, OcrResult, RecognizedText, TextDetector, TextRecognizer};
use crate::types::OcrError;

/// A dark strip with light vertical bars — enough ink, far enough from an even
/// split, for the crop-signature gate to fingerprint it like a real text crop.
#[must_use]
pub fn text_strip() -> DynamicImage {
    let mut img = RgbaImage::from_pixel(64, 16, Rgba([20, 20, 20, 255]));
    for bar in 0..8 {
        for dx in 0..3 {
            for y in 3..13 {
                img.put_pixel(bar * 8 + dx, y, Rgba([235, 235, 235, 255]));
            }
        }
    }
    DynamicImage::ImageRgba8(img)
}

/// Test-only detector that returns canned crops. `unloaded()` errors with
/// `EngineNotLoaded` to exercise the fail-soft path.
#[derive(Debug, Default, Clone)]
pub struct MockDetector {
    pub crops: Vec<DetectedCrop>,
    pub loaded: bool,
}

impl MockDetector {
    #[must_use]
    pub fn new(crops: Vec<DetectedCrop>) -> Self {
        Self {
            crops,
            loaded: true,
        }
    }

    /// Build a detector that returns `n` identical dummy crops. Paired with a
    /// [`MockRecognizer`] carrying `n` texts so the pipeline zips cleanly.
    ///
    /// The crop is a small **text-like strip**, not a flat 1×1 pixel, because
    /// the crop-signature gate fingerprints a crop's ink and refuses anything it
    /// cannot measure (a uniform image has no ink/background split, so it always
    /// reads as "changed"). A degenerate dummy would make the gate untestable
    /// from here — it could never fire, whatever the pipeline did.
    #[must_use]
    pub fn with_crop_count(n: usize) -> Self {
        let crops = (0..n)
            .map(|_| DetectedCrop {
                image: text_strip(),
                bbox: [0.0, 0.0, 0.0, 0.0],
            })
            .collect();
        Self {
            crops,
            loaded: true,
        }
    }

    #[must_use]
    pub fn unloaded() -> Self {
        Self {
            crops: Vec::new(),
            loaded: false,
        }
    }
}

impl TextDetector for MockDetector {
    fn detect(&self, _img: &DynamicImage) -> OcrResult<Vec<DetectedCrop>> {
        if !self.loaded {
            return Err(OcrError::EngineNotLoaded);
        }
        Ok(self.crops.clone())
    }

    fn is_loaded(&self) -> bool {
        self.loaded
    }
}

/// Test-only recognizer that returns canned texts (one per crop). `unloaded()`
/// errors with `EngineNotLoaded`.
#[derive(Debug, Default, Clone)]
pub struct MockRecognizer {
    pub texts: Vec<RecognizedText>,
    pub loaded: bool,
}

impl MockRecognizer {
    #[must_use]
    pub fn new(texts: Vec<RecognizedText>) -> Self {
        Self {
            texts,
            loaded: true,
        }
    }

    #[must_use]
    pub fn unloaded() -> Self {
        Self {
            texts: Vec::new(),
            loaded: false,
        }
    }
}

impl TextRecognizer for MockRecognizer {
    fn recognize(&self, _crops: &[&DynamicImage]) -> OcrResult<Vec<RecognizedText>> {
        if !self.loaded {
            return Err(OcrError::EngineNotLoaded);
        }
        Ok(self.texts.clone())
    }

    fn is_loaded(&self) -> bool {
        self.loaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_detector_returns_canned_crops() {
        let det = MockDetector::with_crop_count(2);
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 255])));
        let crops = det.detect(&img).unwrap();
        assert_eq!(crops.len(), 2);
        assert!(det.is_loaded());
    }

    #[test]
    fn mock_detector_unloaded_errors() {
        let det = MockDetector::unloaded();
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 255])));
        assert!(matches!(det.detect(&img), Err(OcrError::EngineNotLoaded)));
        assert!(!det.is_loaded());
    }

    #[test]
    fn mock_recognizer_returns_canned_texts() {
        let rec = MockRecognizer::new(vec![RecognizedText {
            text: "hello".into(),
            confidence: 0.9,
        }]);
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 255])));
        let out = rec.recognize(&[&img]).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "hello");
        assert!(rec.is_loaded());
    }

    #[test]
    fn mock_recognizer_unloaded_errors() {
        let rec = MockRecognizer::unloaded();
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 255])));
        assert!(matches!(
            rec.recognize(&[&img]),
            Err(OcrError::EngineNotLoaded)
        ));
        assert!(!rec.is_loaded());
    }
}
