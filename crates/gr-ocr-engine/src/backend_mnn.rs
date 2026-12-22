//! The MNN implementation of [`InferenceBackend`].
//!
//! This is the only file in the crate that knows MNN exists. Everything else
//! works against the trait, which is why the pipeline compiles and unit-tests
//! with the `mnn` feature off.

use std::path::Path;

use gr_ocr_mnn::{
    MemoryMode, MnnError, Model, PowerMode, Precision, Runtime, RuntimeConfig, SessionPool,
    Shape as MnnShape,
};

use crate::backend::{BackendFactory, InferenceBackend};
use crate::error::{EngineError, EngineResult};
use crate::tensor::{Shape, TensorView};

fn to_mnn_shape(shape: Shape) -> EngineResult<MnnShape> {
    MnnShape::from_slice(shape.as_slice()).map_err(from_mnn)
}

fn from_mnn(error: MnnError) -> EngineError {
    match error {
        MnnError::LoadFailed(what) => EngineError::ModelLoad(what),
        MnnError::ShapeNotPooled(what) | MnnError::InvalidShape(what) => {
            EngineError::UnsupportedShape(what)
        }
        other => EngineError::Inference(other.to_string()),
    }
}

/// An MNN-backed inference backend for one model.
#[derive(Debug)]
pub struct MnnBackend {
    pool: SessionPool,
}

impl MnnBackend {
    /// Loads `path` and prepares every shape in `shapes`.
    ///
    /// The pool is left **open** so a shape that was not pre-declared can still
    /// be created on first use. Detection geometry depends on the frame, so
    /// pre-declaring it is not possible; it is bounded in practice because a
    /// session's ROI size is fixed. Call [`InferenceBackend::seal`] once the
    /// working set is known to make any further growth an error.
    ///
    /// # Errors
    /// Returns [`EngineError::ModelLoad`] if the model cannot be loaded or a
    /// declared shape cannot be allocated.
    pub fn open(path: &Path, runtime: &Runtime, shapes: &[Shape]) -> EngineResult<Self> {
        Self::open_with_capacity(path, runtime, shapes, gr_ocr_mnn::MAX_POOLED_SHAPES)
    }

    /// As [`MnnBackend::open`], but caps the pool at `capacity` sessions
    /// instead of [`gr_ocr_mnn::SessionPool`]'s own default backstop.
    ///
    /// # Errors
    /// As [`MnnBackend::open`].
    pub fn open_with_capacity(
        path: &Path,
        runtime: &Runtime,
        shapes: &[Shape],
        capacity: usize,
    ) -> EngineResult<Self> {
        let model = Model::open(path, runtime).map_err(from_mnn)?;
        let mut pool = SessionPool::with_capacity(model, capacity);
        for shape in shapes {
            pool.get_mut(to_mnn_shape(*shape)?).map_err(from_mnn)?;
        }
        Ok(Self { pool })
    }

    /// Summed MNN-reported session memory, in MB. Diagnostics only.
    #[must_use]
    pub fn memory_mb(&self) -> f32 {
        self.pool.memory_mb()
    }

    /// How many distinct shapes have been instantiated.
    #[must_use]
    pub fn pooled_shapes(&self) -> usize {
        self.pool.len()
    }
}

impl InferenceBackend for MnnBackend {
    fn infer(
        &mut self,
        shape: Shape,
        fill: &mut dyn FnMut(&mut [f32]) -> EngineResult<()>,
    ) -> EngineResult<TensorView<'_>> {
        let session = self.pool.get_mut(to_mnn_shape(shape)?).map_err(from_mnn)?;
        // Writes land directly in MNN's tensor when its input is plain NCHW.
        fill(session.input_mut())?;
        session.run().map_err(from_mnn)?;

        let out_shape = Shape::new(session.output_shape().as_slice())?;
        TensorView::new(session.output(), out_shape)
    }

    fn supports_shape(&self, shape: Shape) -> bool {
        let Ok(mnn) = to_mnn_shape(shape) else {
            return false;
        };
        self.pool.accepts(mnn)
    }

    fn seal(&mut self) {
        self.pool.seal();
    }
}

/// Builds [`MnnBackend`]s that all share one [`Runtime`].
#[derive(Debug, Clone)]
pub struct MnnBackendFactory {
    runtime: Runtime,
}

impl MnnBackendFactory {
    /// Creates a factory with the given runtime configuration.
    ///
    /// # Errors
    /// Returns [`EngineError::ModelLoad`] if MNN rejects the configuration.
    pub fn new(config: RuntimeConfig) -> EngineResult<Self> {
        let runtime = Runtime::new(config).map_err(from_mnn)?;
        Ok(Self { runtime })
    }

    /// A CPU configuration tuned for subtitle OCR: fp16 arithmetic, low-memory
    /// arenas, and big-core scheduling.
    ///
    /// # Errors
    /// Returns [`EngineError::ModelLoad`] if MNN rejects the configuration.
    pub fn cpu(threads: u32) -> EngineResult<Self> {
        Self::new(
            RuntimeConfig::default()
                .with_threads(threads)
                .with_precision(Precision::Low)
                .with_memory(MemoryMode::Low)
                .with_power(PowerMode::High),
        )
    }

    /// The runtime every backend from this factory shares.
    #[must_use]
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }
}

impl BackendFactory for MnnBackendFactory {
    fn open(&self, path: &Path, shapes: &[Shape]) -> EngineResult<Box<dyn InferenceBackend>> {
        Ok(Box::new(MnnBackend::open(path, &self.runtime, shapes)?))
    }

    fn open_capped(
        &self,
        path: &Path,
        shapes: &[Shape],
        capacity: usize,
    ) -> EngineResult<Box<dyn InferenceBackend>> {
        Ok(Box::new(MnnBackend::open_with_capacity(
            path,
            &self.runtime,
            shapes,
            capacity,
        )?))
    }
}
