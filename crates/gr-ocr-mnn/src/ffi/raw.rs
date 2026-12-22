//! Owning handles over the `gr_mnn_*` C ABI. This is the last module that
//! speaks in raw pointers: each handle takes ownership on construction, frees
//! in `Drop`, and exposes only operations that are sound given MNN's
//! invariants, so every module above it is plain safe Rust.
#![allow(unsafe_code)]

use std::ffi::CString;
use std::os::raw::c_int;
use std::path::Path;
use std::ptr::NonNull;

use super::sys;
use crate::config::RuntimeConfig;
use crate::error::{MnnError, MnnResult};
use crate::shape::Shape;

/// Owns a `GrMnnRuntime` — MNN's thread pool and static memory pool.
pub(crate) struct RuntimeHandle {
    ptr: NonNull<sys::GrMnnRuntime>,
}

// SAFETY: the handle is an opaque pointer to heap state that MNN itself
// synchronizes for creation/destruction. Concurrent *inference* on sessions
// sharing one runtime is not safe, which is why `Runtime` guards runs with a
// mutex — see `runtime.rs`. Moving and sharing the handle itself is fine.
unsafe impl Send for RuntimeHandle {}
unsafe impl Sync for RuntimeHandle {}

impl RuntimeHandle {
    pub(crate) fn new(cfg: &RuntimeConfig) -> MnnResult<Self> {
        let raw = sys::GrMnnConfig {
            forward_type: cfg.backend as c_int,
            num_thread: cfg.num_thread.max(1) as c_int,
            precision: cfg.precision as c_int,
            memory: cfg.memory as c_int,
            power: cfg.power as c_int,
        };
        // SAFETY: `raw` is a fully initialized, correctly laid out config that
        // outlives the call; the shim only reads it.
        let ptr = unsafe { sys::gr_mnn_runtime_create(&raw) };
        NonNull::new(ptr)
            .map(|ptr| Self { ptr })
            .ok_or_else(|| MnnError::SessionCreateFailed("MNN rejected the runtime config".into()))
    }

    pub(crate) fn as_ptr(&self) -> *mut sys::GrMnnRuntime {
        self.ptr.as_ptr()
    }
}

impl Drop for RuntimeHandle {
    fn drop(&mut self) {
        // SAFETY: `ptr` came from `gr_mnn_runtime_create`, is non-null, and is
        // freed exactly once because `RuntimeHandle` is not `Clone`.
        unsafe { sys::gr_mnn_runtime_destroy(self.ptr.as_ptr()) };
    }
}

/// Owns a `GrMnnModel` — a loaded `MNN::Interpreter`.
pub(crate) struct ModelHandle {
    ptr: NonNull<sys::GrMnnModel>,
}

// SAFETY: `Send` for the same reason as `RuntimeHandle` — the pointer owns heap
// state with no thread affinity. `Sync` is needed so `Session` can hold an
// `Arc<ModelHandle>` and still be `Send`, and is sound because the only method
// reachable through a shared reference from a `Session` is none: sessions keep
// the handle purely to stop the interpreter being freed under them. The two
// methods that do touch MNN state (`as_ptr` during session creation and
// `release_weights`) are `pub(crate)` and reachable only through `Model`, which
// is deliberately `!Sync`.
unsafe impl Send for ModelHandle {}
unsafe impl Sync for ModelHandle {}

impl ModelHandle {
    pub(crate) fn from_file(path: &Path) -> MnnResult<Self> {
        let text = path.to_string_lossy();
        let c_path = CString::new(text.as_ref()).map_err(|_| {
            MnnError::InvalidPath(format!("{} contains an interior NUL byte", path.display()))
        })?;
        // SAFETY: `c_path` is a valid NUL-terminated string that outlives the
        // call; the shim copies what it needs.
        let ptr = unsafe { sys::gr_mnn_model_create_from_file(c_path.as_ptr()) };
        NonNull::new(ptr)
            .map(|ptr| Self { ptr })
            .ok_or_else(|| MnnError::LoadFailed(path.display().to_string()))
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> MnnResult<Self> {
        if bytes.is_empty() {
            return Err(MnnError::LoadFailed("empty model buffer".into()));
        }
        // SAFETY: `bytes` is a valid readable range of `bytes.len()` bytes for
        // the duration of the call; MNN copies the graph out of it.
        let ptr =
            unsafe { sys::gr_mnn_model_create_from_buffer(bytes.as_ptr().cast(), bytes.len()) };
        NonNull::new(ptr)
            .map(|ptr| Self { ptr })
            .ok_or_else(|| MnnError::LoadFailed(format!("{} byte buffer", bytes.len())))
    }

    pub(crate) fn as_ptr(&self) -> *mut sys::GrMnnModel {
        self.ptr.as_ptr()
    }
}

impl Drop for ModelHandle {
    fn drop(&mut self) {
        // SAFETY: `ptr` came from a `gr_mnn_model_create_*` call and is freed
        // exactly once. Sessions hold an `Arc` to their model, so no live
        // session can outlive this.
        unsafe { sys::gr_mnn_model_destroy(self.ptr.as_ptr()) };
    }
}

/// Owns a `GrMnnSession` pinned to one input shape.
pub(crate) struct SessionHandle {
    ptr: NonNull<sys::GrMnnSession>,
    input_len: usize,
    output_len: usize,
    output_shape: Shape,
    input_is_direct: bool,
}

// SAFETY: a session is only ever touched through `&mut self` from the thread
// that owns it; `Session` is `Send` but not `Sync`.
unsafe impl Send for SessionHandle {}

impl SessionHandle {
    pub(crate) fn new(
        model: &ModelHandle,
        runtime: &RuntimeHandle,
        shape: Shape,
    ) -> MnnResult<Self> {
        let dims: Vec<c_int> = shape.as_slice().to_vec();
        // SAFETY: `dims` is a valid readable range of `dims.len()` ints for the
        // duration of the call, and both handles are live.
        let ptr = unsafe {
            sys::gr_mnn_session_create(
                model.as_ptr(),
                runtime.as_ptr(),
                dims.as_ptr(),
                dims.len() as c_int,
            )
        };
        let ptr = NonNull::new(ptr).ok_or_else(|| {
            MnnError::SessionCreateFailed(format!("MNN could not allocate shape {shape}"))
        })?;

        // SAFETY: `ptr` is a live session; all four accessors are pure reads of
        // fields the shim filled in during creation.
        let (input_len, output_len, ndims, is_direct) = unsafe {
            (
                sys::gr_mnn_session_input_len(ptr.as_ptr()),
                sys::gr_mnn_session_output_len(ptr.as_ptr()),
                sys::gr_mnn_session_output_ndims(ptr.as_ptr()),
                sys::gr_mnn_session_input_is_direct(ptr.as_ptr()) != 0,
            )
        };

        let mut out_dims = Vec::with_capacity(ndims.max(0) as usize);
        for i in 0..ndims {
            // SAFETY: `i` is within `0..ndims` as reported by the shim.
            out_dims.push(unsafe { sys::gr_mnn_session_output_dim(ptr.as_ptr(), i) });
        }
        let output_shape = Shape::from_slice(&out_dims).inspect_err(|_| {
            // Free the session we just built before bailing out.
            // SAFETY: `ptr` is live and not yet owned by a `SessionHandle`.
            unsafe { sys::gr_mnn_session_destroy(ptr.as_ptr()) };
        })?;

        if input_len != shape.elements() {
            // SAFETY: as above — the session is live and unowned.
            unsafe { sys::gr_mnn_session_destroy(ptr.as_ptr()) };
            return Err(MnnError::InvalidShape(format!(
                "model input holds {input_len} elements but shape {shape} needs {}",
                shape.elements()
            )));
        }

        Ok(Self {
            ptr,
            input_len,
            output_len,
            output_shape,
            input_is_direct: is_direct,
        })
    }

    /// Re-pins this session to `shape`, in place.
    ///
    /// MNN grows the session's arena to the largest shape it has ever been
    /// resized to and never shrinks it, so a session driven over a bounded set
    /// of shapes costs the largest one rather than the sum over all of them.
    pub(crate) fn resize(&mut self, shape: Shape) -> MnnResult<()> {
        let dims = shape.as_slice();
        // SAFETY: `ptr` is a live session, `dims` is a valid slice for the call,
        // and `&mut self` excludes any outstanding input/output borrow — which
        // matters because the shim invalidates both buffers here.
        let status = unsafe {
            sys::gr_mnn_session_resize(
                self.ptr.as_ptr(),
                dims.as_ptr(),
                dims.len() as std::ffi::c_int,
            )
        };
        if status != sys::GR_MNN_OK {
            return Err(MnnError::Ffi(status));
        }

        // Re-read everything the new shape changed.
        // SAFETY: `ptr` is still live; these are pure reads of shim fields.
        let (input_len, output_len, ndims) = unsafe {
            (
                sys::gr_mnn_session_input_len(self.ptr.as_ptr()),
                sys::gr_mnn_session_output_len(self.ptr.as_ptr()),
                sys::gr_mnn_session_output_ndims(self.ptr.as_ptr()),
            )
        };
        let mut out_dims = Vec::with_capacity(ndims.max(0) as usize);
        for i in 0..ndims {
            // SAFETY: `i` is within `0..ndims` as reported by the shim.
            out_dims.push(unsafe { sys::gr_mnn_session_output_dim(self.ptr.as_ptr(), i) });
        }
        if input_len != shape.elements() {
            return Err(MnnError::InvalidShape(format!(
                "model input holds {input_len} elements after resize but shape {shape} needs {}",
                shape.elements()
            )));
        }

        self.input_len = input_len;
        self.output_len = output_len;
        self.output_shape = Shape::from_slice(&out_dims)?;
        Ok(())
    }

    /// The writable NCHW input buffer.
    pub(crate) fn input_mut(&mut self) -> &mut [f32] {
        // SAFETY: the shim guarantees `gr_mnn_session_input` returns a buffer of
        // `input_len` floats that lives as long as the session. `&mut self`
        // makes this the only live reference to it.
        unsafe {
            let ptr = sys::gr_mnn_session_input(self.ptr.as_ptr());
            std::slice::from_raw_parts_mut(ptr, self.input_len)
        }
    }

    /// Runs one forward pass.
    pub(crate) fn run(&mut self) -> MnnResult<()> {
        // SAFETY: `ptr` is a live session and `&mut self` excludes concurrent
        // use of the same session.
        let status = unsafe { sys::gr_mnn_session_run(self.ptr.as_ptr()) };
        match status {
            sys::GR_MNN_OK => Ok(()),
            code => Err(MnnError::Ffi(code)),
        }
    }

    /// The output buffer from the most recent [`Self::run`].
    pub(crate) fn output(&self) -> &[f32] {
        // SAFETY: the shim guarantees `gr_mnn_session_output` returns a buffer
        // of `output_len` floats owned by the session. `&self` borrows the
        // session, and `run` needs `&mut self`, so the data cannot change while
        // this slice is alive.
        unsafe {
            let ptr = sys::gr_mnn_session_output(self.ptr.as_ptr());
            std::slice::from_raw_parts(ptr, self.output_len)
        }
    }

    pub(crate) fn output_shape(&self) -> Shape {
        self.output_shape
    }

    pub(crate) fn input_is_direct(&self) -> bool {
        self.input_is_direct
    }

    /// MNN's own accounting of this session's memory, in MB, or `None`.
    pub(crate) fn memory_mb(&self) -> Option<f32> {
        // SAFETY: `ptr` is a live session; the shim only reads MNN state.
        let mb = unsafe { sys::gr_mnn_session_memory_mb(self.ptr.as_ptr()) };
        (mb >= 0.0).then_some(mb)
    }
}

impl Drop for SessionHandle {
    fn drop(&mut self) {
        // SAFETY: `ptr` came from `gr_mnn_session_create` and is freed exactly
        // once. The owning `Session` keeps its `Model` alive via `Arc`, so the
        // interpreter this session belongs to is still valid here.
        unsafe { sys::gr_mnn_session_destroy(self.ptr.as_ptr()) };
    }
}
