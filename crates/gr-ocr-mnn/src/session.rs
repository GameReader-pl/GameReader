//! One inference session, pinned to a single input shape for its whole life.

use std::sync::Arc;

use crate::error::MnnResult;
use crate::ffi::raw::{ModelHandle, SessionHandle};
use crate::runtime::{Runtime, RuntimeInner};
use crate::shape::Shape;

/// A shape-pinned MNN session.
///
/// The steady-state loop is allocation-free:
///
/// ```no_run
/// # use gr_ocr_mnn::{Model, Runtime, RuntimeConfig, Shape};
/// # fn demo(model: &Model) -> Result<(), gr_ocr_mnn::MnnError> {
/// let mut session = model.session(Shape::nchw(1, 3, 48, 320)?)?;
/// session.input_mut().fill(0.0); // write NCHW floats straight into MNN
/// session.run()?;
/// let logits = session.output();
/// # let _ = logits;
/// # Ok(())
/// # }
/// ```
///
/// `Session` is [`Send`] but not [`Sync`]; [`Session::run`] takes `&mut self`,
/// so a session can never be driven from two places at once.
pub struct Session {
    handle: SessionHandle,
    runtime: Arc<RuntimeInner>,
    /// Keeps the interpreter alive for as long as any session built from it.
    _model: Arc<ModelHandle>,
    input_shape: Shape,
}

impl Session {
    pub(crate) fn new(
        model: &Arc<ModelHandle>,
        runtime: &Runtime,
        shape: Shape,
    ) -> MnnResult<Self> {
        let inner = runtime.inner().clone();
        let handle = SessionHandle::new(model, inner.handle(), shape)?;
        tracing::debug!(
            input = %shape,
            output = %handle.output_shape(),
            direct_input = handle.input_is_direct(),
            memory_mb = handle.memory_mb(),
            "MNN session created"
        );
        Ok(Self {
            handle,
            runtime: inner,
            _model: model.clone(),
            input_shape: shape,
        })
    }

    /// The writable NCHW input buffer, exactly [`Shape::elements`] floats long.
    ///
    /// When [`Session::input_is_direct`] is true this *is* MNN's own tensor
    /// buffer, so filling it costs nothing beyond the writes themselves.
    pub fn input_mut(&mut self) -> &mut [f32] {
        self.handle.input_mut()
    }

    /// Runs one forward pass over whatever is currently in the input buffer.
    ///
    /// # Errors
    /// Returns [`crate::MnnError::Ffi`] if MNN's `runSession` fails.
    pub fn run(&mut self) -> MnnResult<()> {
        // Sessions sharing a runtime must not run concurrently — see the
        // comment on `RuntimeInner::run_lock`.
        let _guard = self.runtime.lock_for_run();
        self.handle.run()
    }

    /// The output of the most recent [`Session::run`].
    #[must_use]
    pub fn output(&self) -> &[f32] {
        self.handle.output()
    }

    /// Shape of the output buffer.
    #[must_use]
    pub fn output_shape(&self) -> Shape {
        self.handle.output_shape()
    }

    /// Shape this session is pinned to.
    #[must_use]
    pub fn input_shape(&self) -> Shape {
        self.input_shape
    }

    /// Re-pins this session to `shape`, reusing the same session and arena.
    ///
    /// The alternative to holding one session per shape. MNN grows the arena to
    /// the largest shape the session has ever been resized to and never shrinks
    /// it, so over a *bounded* shape set (bucket tables) the steady-state cost
    /// is the largest shape rather than the sum over every shape — but each
    /// change of shape pays a resize.
    ///
    /// # Errors
    /// Returns [`crate::MnnError::Ffi`] if MNN's resize fails, or
    /// [`crate::MnnError::InvalidShape`] if the model rejects the extents.
    pub fn resize(&mut self, shape: Shape) -> MnnResult<()> {
        if self.input_shape == shape {
            return Ok(());
        }
        let _guard = self.runtime.lock_for_run();
        self.handle.resize(shape)?;
        self.input_shape = shape;
        Ok(())
    }

    /// Whether writes to [`Session::input_mut`] land in MNN's tensor with no
    /// commit copy. Diagnostics only — correctness does not depend on it.
    #[must_use]
    pub fn input_is_direct(&self) -> bool {
        self.handle.input_is_direct()
    }

    /// MNN's own accounting of this session's memory in MB, when available.
    #[must_use]
    pub fn memory_mb(&self) -> Option<f32> {
        self.handle.memory_mb()
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("input_shape", &self.input_shape)
            .field("output_shape", &self.handle.output_shape())
            .finish_non_exhaustive()
    }
}
