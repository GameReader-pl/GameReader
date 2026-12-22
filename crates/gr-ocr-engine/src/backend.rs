//! The inference seam. Everything above this trait is arithmetic on `f32`
//! buffers; everything below it is somebody else's runtime.

use std::path::Path;

use crate::error::{EngineError, EngineResult};
use crate::tensor::{Shape, TensorView};

/// One forward pass, expressed so that no buffer is copied on the way in.
///
/// The single-call `infer` shape is deliberate. A `run(&[f32])` signature would
/// force the caller to build an input vector that the backend then copies into
/// its own tensor; instead the backend hands its tensor buffer to `fill` and the
/// preprocessing writes normalized values straight into it. On MNN with a plain
/// NCHW host input that is genuinely zero-copy.
///
/// Implementations must not allocate per call for a shape they have already
/// seen — that is the property the whole crate is built around.
pub trait InferenceBackend: Send + std::fmt::Debug {
    /// Fills the input buffer for `shape` via `fill`, runs the graph, and
    /// returns a view of the output.
    ///
    /// The slice handed to `fill` is exactly `shape.elements()` long and holds
    /// whatever the previous run left behind; `fill` must write all of it.
    ///
    /// # Errors
    /// Returns [`EngineError::UnsupportedShape`] if `shape` is outside the
    /// backend's configured set, [`EngineError::Inference`] if the forward pass
    /// fails, or whatever `fill` returned.
    fn infer(
        &mut self,
        shape: Shape,
        fill: &mut dyn FnMut(&mut [f32]) -> EngineResult<()>,
    ) -> EngineResult<TensorView<'_>>;

    /// Whether `shape` can be run — either already prepared, or preparable.
    fn supports_shape(&self, shape: Shape) -> bool;

    /// Closes the backend to new shapes and releases any load-time scratch.
    ///
    /// After this, `infer` with an unprepared shape must fail rather than
    /// silently allocate. Default: no-op.
    fn seal(&mut self) {}
}

/// Opens backends for a model file. The pipeline takes one of these rather than
/// a concrete backend so that swapping MNN for another runtime touches one
/// construction site.
pub trait BackendFactory {
    /// Loads `path` and prepares every shape in `shapes`.
    ///
    /// # Errors
    /// Returns [`EngineError::ModelLoad`] if the model cannot be loaded or a
    /// shape cannot be prepared.
    fn open(&self, path: &Path, shapes: &[Shape]) -> EngineResult<Box<dyn InferenceBackend>>;

    /// Like [`BackendFactory::open`], but caps the backend's session working
    /// set at `capacity` sessions instead of its own default backstop.
    ///
    /// This exists for backends whose input shape is derived from live data
    /// (detection geometry tracks the captured frame) rather than a small
    /// fixed bucket table, so their working set needs a tighter ceiling than
    /// the shared default. Default: ignores `capacity` and delegates to
    /// [`BackendFactory::open`].
    ///
    /// # Errors
    /// As [`BackendFactory::open`].
    fn open_capped(
        &self,
        path: &Path,
        shapes: &[Shape],
        capacity: usize,
    ) -> EngineResult<Box<dyn InferenceBackend>> {
        let _ = capacity;
        self.open(path, shapes)
    }
}

/// A backend that runs no model at all: it hands `fill` a scratch buffer and
/// replays a canned output.
///
/// This is what lets `det_postprocess`, `ctc`, `detector` and `recognizer` be
/// unit-tested with the `mnn` feature off, against outputs with known geometry.
#[derive(Debug)]
pub struct MockBackend {
    scratch: Vec<f32>,
    output: Vec<f32>,
    output_shape: Shape,
    supported: Option<Vec<Shape>>,
    /// Number of `infer` calls, so tests can assert batching behaviour.
    pub calls: usize,
    /// Every shape `infer` was called with, in order.
    pub seen_shapes: Vec<Shape>,
    sealed: bool,
}

impl MockBackend {
    /// Builds a mock that always returns `output` reshaped as `output_shape`.
    ///
    /// # Errors
    /// Returns [`EngineError::OutputShape`] if the two disagree in length.
    pub fn new(output: Vec<f32>, output_shape: Shape) -> EngineResult<Self> {
        if output.len() != output_shape.elements() {
            return Err(EngineError::OutputShape(format!(
                "{} values for shape {output_shape}",
                output.len()
            )));
        }
        Ok(Self {
            scratch: Vec::new(),
            output,
            output_shape,
            supported: None,
            calls: 0,
            seen_shapes: Vec::new(),
            sealed: false,
        })
    }

    /// Restricts the mock to a fixed shape set, so tests can prove the pipeline
    /// only ever asks for bucketed shapes.
    #[must_use]
    pub fn with_supported_shapes(mut self, shapes: Vec<Shape>) -> Self {
        self.supported = Some(shapes);
        self
    }

    /// The buffer `fill` last wrote into, so tests can assert on preprocessing.
    #[must_use]
    pub fn last_input(&self) -> &[f32] {
        &self.scratch
    }
}

impl InferenceBackend for MockBackend {
    fn infer(
        &mut self,
        shape: Shape,
        fill: &mut dyn FnMut(&mut [f32]) -> EngineResult<()>,
    ) -> EngineResult<TensorView<'_>> {
        if !self.supports_shape(shape) {
            return Err(EngineError::UnsupportedShape(shape.to_string()));
        }
        self.scratch.resize(shape.elements(), 0.0);
        fill(&mut self.scratch)?;
        self.calls += 1;
        self.seen_shapes.push(shape);
        TensorView::new(&self.output, self.output_shape)
    }

    fn supports_shape(&self, shape: Shape) -> bool {
        match &self.supported {
            Some(shapes) => shapes.contains(&shape),
            None => !self.sealed,
        }
    }

    fn seal(&mut self) {
        self.sealed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock() -> MockBackend {
        let shape = Shape::new(&[1, 2, 2]).expect("valid shape");
        MockBackend::new(vec![1.0, 2.0, 3.0, 4.0], shape).expect("matching lengths")
    }

    #[test]
    fn infer_fills_the_buffer_and_returns_the_canned_output() {
        let mut backend = mock();
        let shape = Shape::nchw(1, 1, 2, 2).expect("valid shape");
        let view = backend
            .infer(shape, &mut |buf| {
                assert_eq!(buf.len(), 4);
                buf.fill(7.0);
                Ok(())
            })
            .expect("infer succeeds");
        assert_eq!(view.data(), &[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(backend.last_input(), &[7.0; 4]);
        assert_eq!(backend.calls, 1);
        assert_eq!(backend.seen_shapes, vec![shape]);
    }

    #[test]
    fn restricted_mock_rejects_unlisted_shapes() {
        let allowed = Shape::nchw(1, 1, 2, 2).expect("valid shape");
        let mut backend = mock().with_supported_shapes(vec![allowed]);
        let other = Shape::nchw(1, 1, 4, 4).expect("valid shape");
        assert!(matches!(
            backend.infer(other, &mut |_| Ok(())),
            Err(EngineError::UnsupportedShape(_))
        ));
    }

    #[test]
    fn sealing_closes_an_unrestricted_mock() {
        let mut backend = mock();
        let shape = Shape::nchw(1, 1, 2, 2).expect("valid shape");
        assert!(backend.supports_shape(shape));
        backend.seal();
        assert!(!backend.supports_shape(shape));
    }

    #[test]
    fn fill_errors_propagate() {
        let mut backend = mock();
        let shape = Shape::nchw(1, 1, 2, 2).expect("valid shape");
        let err = backend
            .infer(shape, &mut |_| Err(EngineError::Image("boom".into())))
            .expect_err("fill failed");
        assert_eq!(err, EngineError::Image("boom".into()));
        assert_eq!(backend.calls, 0);
    }

    #[test]
    fn mock_rejects_mismatched_output_length() {
        let shape = Shape::new(&[2, 2]).expect("valid shape");
        assert!(MockBackend::new(vec![1.0], shape).is_err());
    }
}
