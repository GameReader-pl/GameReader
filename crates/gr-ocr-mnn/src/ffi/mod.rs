//! The FFI boundary to MNN. **Every `unsafe` block in this crate lives under
//! this module** — see `AGENTS.md`. `sys` holds the raw declarations and `raw`
//! holds owning handles that uphold MNN's invariants, so `runtime.rs`,
//! `model.rs`, and `session.rs` above are ordinary safe Rust.

pub(crate) mod raw;
pub(crate) mod sys;
