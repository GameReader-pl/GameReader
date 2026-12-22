use std::fmt;

use serde::{Deserialize, Serialize};
use specta::Type;

/// One recognized text line emitted by an OCR engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct OcrTextLine {
    pub text: String,
    /// This line's text before a speaker-label rule ran, set only when one
    /// fired: an inline label (`Name:`, `[Name]`, a custom pattern) stripped
    /// from this line, or a separate name line folded in above it. The session
    /// resolves the two readings against the pack rather than trusting the
    /// heuristic — see `gr_core::resolve_speaker_strip`.
    #[serde(default)]
    pub text_unstripped: Option<String>,
    pub confidence: f32,
    pub bbox: Option<[f64; 4]>,
}

impl OcrTextLine {
    #[must_use]
    pub fn new(text: impl Into<String>, confidence: f32) -> Self {
        Self {
            text: text.into(),
            text_unstripped: None,
            confidence,
            bbox: None,
        }
    }
}

/// Errors raised by the OCR pipeline. `Display` is hand-written — `gr-core` /
/// `gr-ocr` do not pull `thiserror`.
#[derive(Debug, Clone, PartialEq)]
pub enum OcrError {
    EngineNotLoaded,
    ModelLoadFailed(String),
    CaptureFailed(String),
    CaptureUnavailable,
    InferenceFailed(String),
    PipelineFailed(String),
}

impl fmt::Display for OcrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OcrError::EngineNotLoaded => f.write_str("OCR engine is not loaded"),
            OcrError::ModelLoadFailed(message) => write!(f, "failed to load OCR model: {message}"),
            OcrError::CaptureFailed(message) => write!(f, "screen capture failed: {message}"),
            OcrError::CaptureUnavailable => {
                f.write_str("screen capture is not available on this platform")
            }
            OcrError::InferenceFailed(message) => write!(f, "OCR inference failed: {message}"),
            OcrError::PipelineFailed(message) => write!(f, "OCR pipeline failed: {message}"),
        }
    }
}

impl std::error::Error for OcrError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_covers_every_variant() {
        let _ = OcrError::EngineNotLoaded.to_string();
        let _ = OcrError::ModelLoadFailed("missing det.mnn".into()).to_string();
        let _ = OcrError::CaptureFailed("BitBlt returned 0".into()).to_string();
        let _ = OcrError::CaptureUnavailable.to_string();
        let _ = OcrError::InferenceFailed("MNN".into()).to_string();
        let _ = OcrError::PipelineFailed("signal-mask loop overflowed".into()).to_string();
    }

    #[test]
    fn text_line_new_default_confidence() {
        let l = OcrTextLine::new("hello", 0.9);
        assert_eq!(l.text, "hello");
        assert!((l.confidence - 0.9).abs() < 1e-6);
        assert!(l.bbox.is_none());
    }
}
