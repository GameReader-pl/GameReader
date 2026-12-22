//! A loaded `.mnn` graph. Creating sessions from it is the only thing it does.

use std::marker::PhantomData;
use std::path::Path;
use std::sync::Arc;

use crate::error::MnnResult;
use crate::ffi::raw::ModelHandle;
use crate::runtime::Runtime;
use crate::session::Session;
use crate::shape::Shape;

/// A loaded MNN model.
///
/// `Model` is [`Send`] but deliberately **not** [`Sync`]: MNN's interpreter is
/// mutated by session creation, and `session()` only takes `&self`, so the
/// `!Sync` marker is what stops two threads racing on it. Sessions keep the
/// model alive internally, so a `Model` may be dropped while its sessions run.
pub struct Model {
    handle: Arc<ModelHandle>,
    runtime: Runtime,
    /// Makes `Model: !Sync` while leaving it `Send`.
    _not_sync: PhantomData<std::cell::Cell<()>>,
}

impl Model {
    /// Loads a model from a `.mnn` file.
    ///
    /// # Errors
    /// Returns [`crate::MnnError::LoadFailed`] if the file is missing or not a
    /// valid MNN graph, or [`crate::MnnError::InvalidPath`] if the path cannot
    /// cross the FFI boundary.
    pub fn open(path: &Path, runtime: &Runtime) -> MnnResult<Self> {
        let handle = ModelHandle::from_file(path)?;
        tracing::debug!(path = %path.display(), "MNN model loaded");
        Ok(Self {
            handle: Arc::new(handle),
            runtime: runtime.clone(),
            _not_sync: PhantomData,
        })
    }

    /// Loads a model from an in-memory `.mnn` buffer.
    ///
    /// # Errors
    /// Returns [`crate::MnnError::LoadFailed`] if the buffer is empty or not a
    /// valid MNN graph.
    pub fn from_bytes(bytes: &[u8], runtime: &Runtime) -> MnnResult<Self> {
        let handle = ModelHandle::from_bytes(bytes)?;
        tracing::debug!(bytes = bytes.len(), "MNN model loaded from buffer");
        Ok(Self {
            handle: Arc::new(handle),
            runtime: runtime.clone(),
            _not_sync: PhantomData,
        })
    }

    /// Creates a session pinned to `shape`.
    ///
    /// The shape is fixed for the life of the session — that is the whole point
    /// of this crate. To handle several input sizes, create several sessions
    /// (see [`crate::SessionPool`]).
    ///
    /// # Errors
    /// Returns [`crate::MnnError::SessionCreateFailed`] if MNN cannot allocate
    /// the session, or [`crate::MnnError::InvalidShape`] if the model's input
    /// does not accept `shape`.
    pub fn session(&self, shape: Shape) -> MnnResult<Session> {
        Session::new(&self.handle, &self.runtime, shape)
    }

    /// The runtime this model was loaded against.
    #[must_use]
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }
}

// There is deliberately no `release_weights` here. MNN's
// `Interpreter::releaseModel()` frees the buffer that its own compiled sessions
// read weights out of — see the note in `cpp/gr_mnn.h`. Dropping the `Model`
// while sessions live is safe and is what `SessionPool::seal` does instead.

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Model").finish_non_exhaustive()
    }
}
