//! Errors crossing the MNN boundary. Hand-written `Display` and no `thiserror`,
//! matching `gr_core::SessionError` and `gr_ocr::OcrError`.

use std::fmt;

/// Result alias for every fallible operation in this crate.
pub type MnnResult<T> = Result<T, MnnError>;

/// Something MNN could not do. The `Ffi*` variants correspond one-to-one with
/// the `GrMnnStatus` codes in `cpp/gr_mnn.h`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MnnError {
    /// A model file could not be read or parsed as an `.mnn` graph.
    LoadFailed(String),
    /// MNN refused to create or allocate a session for the requested shape.
    SessionCreateFailed(String),
    /// `runSession` returned an MNN error code.
    RunFailed,
    /// The requested shape has more than [`crate::MAX_DIMS`] dimensions, or a
    /// non-positive extent.
    InvalidShape(String),
    /// The caller asked for a shape the pool is not allowed to grow into.
    ShapeNotPooled(String),
    /// A model path contained an interior NUL byte and cannot cross into C.
    InvalidPath(String),
    /// MNN returned a status code this crate does not model.
    Ffi(i32),
}

impl fmt::Display for MnnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LoadFailed(what) => write!(f, "failed to load MNN model: {what}"),
            Self::SessionCreateFailed(what) => write!(f, "failed to create MNN session: {what}"),
            Self::RunFailed => write!(f, "MNN inference failed"),
            Self::InvalidShape(what) => write!(f, "invalid tensor shape: {what}"),
            Self::ShapeNotPooled(what) => write!(f, "shape is not in the session pool: {what}"),
            Self::InvalidPath(what) => write!(f, "invalid model path: {what}"),
            Self::Ffi(code) => write!(f, "MNN returned status {code}"),
        }
    }
}

impl std::error::Error for MnnError {}
