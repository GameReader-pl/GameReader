//! A RapidOCR-architecture OCR pipeline — detect text regions, then recognize
//! each one — over PaddleOCR's PP-OCR model family.
//!
//! Both halves of what usually gets hardcoded are swappable here:
//!
//! - **Inference** goes through the [`InferenceBackend`] trait. The MNN
//!   implementation lives behind the `mnn` feature; every other module in the
//!   crate is backend-agnostic and testable without one.
//! - **Models** are described by a `model.json` [`ModelManifest`] sitting beside
//!   the weights, carrying normalization constants, thresholds, input geometry,
//!   and the charset. Swapping PP-OCRv6 small for tiny, or for a different
//!   language pack, is a manifest edit rather than a code change.
//!
//! See `AGENTS.md` for the crate contract.

mod backend;
#[cfg(feature = "mnn")]
mod backend_mnn;
mod boxes;
mod charset;
mod crop;
mod crossed_l;
mod ctc;
mod det_postprocess;
mod det_preprocess;
mod detector;
mod engine;
mod error;
mod manifest;
mod normalize;
mod rec_preprocess;
mod recognizer;
mod tensor;

pub use backend::{BackendFactory, InferenceBackend, MockBackend};
#[cfg(feature = "mnn")]
pub use backend_mnn::{MnnBackend, MnnBackendFactory};
pub use boxes::Quad;
pub use charset::Charset;
pub use ctc::{CtcDecode, DecodedLine};
pub use detector::{DetectedBox, Detector};
pub use engine::{OcrEngine, OcrLine};
pub use error::{EngineError, EngineResult};
/// The MNN runtime knobs, re-exported so callers can configure a backend
/// without depending on `gr-ocr-mnn` directly.
#[cfg(feature = "mnn")]
pub use gr_ocr_mnn::{MemoryMode, PowerMode, Precision, RuntimeConfig};
pub use manifest::{
    DetSpec, LimitType, ModelManifest, RecSpec, ScoreMode, CHARSET_FILE, DET_FILE, REC_FILE,
};
pub use recognizer::Recognizer;
pub use tensor::{Shape, TensorView, MAX_RANK};
