//! Safe Rust bindings for [MNN](https://github.com/alibaba/MNN)'s CPU inference
//! path, shaped for the one access pattern OCR needs: a small, fixed set of
//! input shapes, each pinned to its own session, run over and over.
//!
//! This crate knows nothing about OCR — no image types, no models, no
//! detection or recognition. It is the inference substrate that
//! `gr-ocr-engine` builds on, and it is deliberately swappable for another
//! backend behind that crate's `InferenceBackend` trait.
//!
//! See `AGENTS.md` for the crate contract, including the rule that `unsafe`
//! lives only under `src/ffi/`.

mod config;
mod error;
mod ffi;
mod model;
mod runtime;
mod session;
mod session_pool;
mod shape;

pub use config::{Backend, MemoryMode, PowerMode, Precision, RuntimeConfig};
pub use error::{MnnError, MnnResult};
pub use model::Model;
pub use runtime::Runtime;
pub use session::Session;
pub use session_pool::{SessionPool, MAX_POOLED_SHAPES};
pub use shape::{Shape, MAX_DIMS};
