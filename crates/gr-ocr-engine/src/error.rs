//! Errors raised by the OCR pipeline. Hand-written `Display` and no
//! `thiserror`, matching `gr_core::SessionError` and `gr_ocr::OcrError`.

use std::fmt;

/// Result alias for every fallible operation in this crate.
pub type EngineResult<T> = Result<T, EngineError>;

/// Something the pipeline could not do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    /// A `model.json` manifest was missing, unreadable, or malformed.
    Manifest(String),
    /// A charset file was missing, unreadable, or empty.
    Charset(String),
    /// A model file could not be loaded by the inference backend.
    ModelLoad(String),
    /// The backend refused or failed a forward pass.
    Inference(String),
    /// The backend produced a tensor the pipeline cannot interpret.
    OutputShape(String),
    /// An image could not be resized or cropped.
    Image(String),
    /// The caller asked for a shape outside the configured bucket tables.
    UnsupportedShape(String),
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Manifest(what) => write!(f, "invalid model manifest: {what}"),
            Self::Charset(what) => write!(f, "invalid charset: {what}"),
            Self::ModelLoad(what) => write!(f, "failed to load model: {what}"),
            Self::Inference(what) => write!(f, "inference failed: {what}"),
            Self::OutputShape(what) => write!(f, "unexpected model output: {what}"),
            Self::Image(what) => write!(f, "image operation failed: {what}"),
            Self::UnsupportedShape(what) => write!(f, "unsupported input shape: {what}"),
        }
    }
}

impl std::error::Error for EngineError {}
