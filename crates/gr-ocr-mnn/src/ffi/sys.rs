//! Raw FFI declarations for the `gr_mnn_*` C ABI defined in `cpp/gr_mnn.h` and
//! compiled by `build.rs` via `cc`. No logic lives here — see `raw.rs` for the
//! owning handles and `session.rs` for the public API.
//!
//! The shim is hand-declared rather than bindgen-generated, matching
//! `gr-opus/src/sys.rs`: the surface is a dozen functions, and it keeps
//! `bindgen` out of the build graph entirely.
#![allow(unsafe_code)]

use std::os::raw::{c_char, c_float, c_int, c_void};

/// Opaque handle to a shared MNN runtime (thread pool + static memory pool).
#[repr(C)]
pub struct GrMnnRuntime {
    _private: [u8; 0],
}

/// Opaque handle to a loaded `MNN::Interpreter`.
#[repr(C)]
pub struct GrMnnModel {
    _private: [u8; 0],
}

/// Opaque handle to a shape-pinned `MNN::Session` plus its staging tensors.
#[repr(C)]
pub struct GrMnnSession {
    _private: [u8; 0],
}

/// Mirrors `GrMnnConfig` in `cpp/gr_mnn.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct GrMnnConfig {
    pub forward_type: c_int,
    pub num_thread: c_int,
    pub precision: c_int,
    pub memory: c_int,
    pub power: c_int,
}

/// Success status returned by [`gr_mnn_session_run`].
pub const GR_MNN_OK: c_int = 0;

extern "C" {
    pub fn gr_mnn_runtime_create(cfg: *const GrMnnConfig) -> *mut GrMnnRuntime;
    pub fn gr_mnn_runtime_destroy(rt: *mut GrMnnRuntime);

    pub fn gr_mnn_model_create_from_file(path: *const c_char) -> *mut GrMnnModel;
    pub fn gr_mnn_model_create_from_buffer(buffer: *const c_void, len: usize) -> *mut GrMnnModel;
    pub fn gr_mnn_model_destroy(model: *mut GrMnnModel);

    pub fn gr_mnn_session_create(
        model: *mut GrMnnModel,
        rt: *mut GrMnnRuntime,
        dims: *const c_int,
        ndims: c_int,
    ) -> *mut GrMnnSession;
    pub fn gr_mnn_session_destroy(session: *mut GrMnnSession);

    pub fn gr_mnn_session_resize(
        session: *mut GrMnnSession,
        dims: *const c_int,
        ndims: c_int,
    ) -> c_int;

    pub fn gr_mnn_session_input(session: *mut GrMnnSession) -> *mut c_float;
    pub fn gr_mnn_session_input_len(session: *const GrMnnSession) -> usize;
    pub fn gr_mnn_session_input_is_direct(session: *const GrMnnSession) -> c_int;

    pub fn gr_mnn_session_run(session: *mut GrMnnSession) -> c_int;

    pub fn gr_mnn_session_output(session: *const GrMnnSession) -> *const c_float;
    pub fn gr_mnn_session_output_len(session: *const GrMnnSession) -> usize;
    pub fn gr_mnn_session_output_ndims(session: *const GrMnnSession) -> c_int;
    pub fn gr_mnn_session_output_dim(session: *const GrMnnSession, index: c_int) -> c_int;

    pub fn gr_mnn_session_memory_mb(session: *const GrMnnSession) -> c_float;
}
