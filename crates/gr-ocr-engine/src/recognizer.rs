//! Text recognition: crops → bucketed batches → CTC-decoded lines.

use image::DynamicImage;

use crate::backend::InferenceBackend;
use crate::charset::Charset;
use crate::ctc::{CtcDecode, DecodedLine};
use crate::error::{EngineError, EngineResult};
use crate::manifest::RecSpec;
use crate::rec_preprocess::{self, RecPreprocess};
use crate::tensor::Shape;

/// One recognition session, re-pinned to whichever bucket a batch needs.
///
/// The bucket tables bound the working set, but a session *per* bucket bounds it
/// at the whole cross-product, and each session carries its own MNN arena.
/// Measured against the shipped `ppocr-v6-small` tables (`tests/arena_budget.rs`
/// in `gr-ocr-mnn`), the six default width buckets cost 24.6, 25.5, 27.2, 29.9,
/// 32.7 and 38.4 MB — 178 MB once a session has visited them all, which it does
/// gradually as different subtitle line widths appear. That was the bulk of the
/// app's steady-state growth over a long session.
///
/// A single session resized between buckets costs the *largest* bucket instead
/// of their sum: 48.8 MB against 189.9 MB, for ~0.4 ms per bucket change (a
/// forward pass is 5-23 ms). The resize is bit-for-bit output-identical to a
/// freshly pinned session, so this is a pure win — see
/// `a_resized_session_matches_a_freshly_pinned_one_bit_for_bit`.
const RECOGNIZER_POOL_CAPACITY: usize = 1;

/// Runs CRNN/CTC text recognition over a backend.
#[derive(Debug)]
pub struct Recognizer {
    backend: Box<dyn InferenceBackend>,
    charset: Charset,
    spec: RecSpec,
    pre: RecPreprocess,
    // Only a successful inference establishes which shape can be reused.
    last_shape: Option<Shape>,
}

impl Recognizer {
    /// Loads **only** the recognition model and charset described by
    /// `manifest`.
    ///
    /// The detection weights are never touched. See [`crate::Detector::load`]
    /// for why the two stages can be built independently.
    ///
    /// Runs one dummy inference at the smallest bucket shape to confirm the
    /// model's output class count agrees with the charset — the one class of
    /// mismatch (a user-pointed models directory with a `keys.txt` that
    /// doesn't match `rec.mnn`) that would otherwise pass loading silently and
    /// error on every frame thereafter, forever, via [`CtcDecode::decode`].
    ///
    /// # Errors
    /// Returns [`crate::EngineError::Charset`] if the charset is unusable or
    /// disagrees with the model's class count, or
    /// [`crate::EngineError::ModelLoad`] if the model cannot be loaded.
    pub fn load(
        manifest: &crate::manifest::ModelManifest,
        factory: &dyn crate::backend::BackendFactory,
    ) -> EngineResult<Self> {
        let charset = Charset::load(
            &manifest.charset_path(),
            manifest.rec.blank_index,
            manifest.rec.has_space_char,
        )?;
        let backend = factory.open_capped(&manifest.rec_path(), &[], RECOGNIZER_POOL_CAPACITY)?;
        tracing::debug!(
            file = crate::manifest::REC_FILE,
            labels = charset.len(),
            "recognizer loaded"
        );
        let mut rec = Self::new(backend, charset, manifest.rec.clone());
        rec.verify_class_count(manifest.smallest_rec_shape()?)?;
        Ok(rec)
    }

    /// Runs one forward pass at `shape` — the manifest's smallest bucket — and
    /// checks the output's class dimension against the charset.
    ///
    /// # Errors
    /// Returns [`crate::EngineError::Charset`] on a mismatch, or whatever the
    /// backend itself returns for the probe shape.
    fn verify_class_count(&mut self, shape: Shape) -> EngineResult<()> {
        let classes = self
            .backend
            .infer(shape, &mut |buf| {
                buf.fill(0.0);
                Ok(())
            })?
            .shape()
            .dim(2)
            .unwrap_or(0);
        if classes != self.charset.len() {
            return Err(EngineError::Charset(format!(
                "recognizer model emits {classes} classes but keys.txt has {} labels — \
                 model and charset disagree",
                self.charset.len()
            )));
        }
        Ok(())
    }

    /// Wraps a backend that has the recognition model loaded.
    #[must_use]
    pub fn new(backend: Box<dyn InferenceBackend>, charset: Charset, spec: RecSpec) -> Self {
        Self {
            backend,
            charset,
            spec,
            pre: RecPreprocess::new(),
            last_shape: None,
        }
    }

    /// The recognition parameters in force.
    #[must_use]
    pub fn spec(&self) -> &RecSpec {
        &self.spec
    }

    /// The label table.
    #[must_use]
    pub fn charset(&self) -> &Charset {
        &self.charset
    }

    /// Replaces the recognition parameters without touching the loaded model.
    ///
    /// Changing `height` or the bucket tables changes which shapes the backend
    /// is asked for; an open pool absorbs that, a sealed one rejects it.
    pub fn set_spec(&mut self, spec: RecSpec) {
        self.spec = spec;
    }

    /// Recognizes every crop, returning results in the caller's original order.
    ///
    /// Crops are internally reordered into width buckets for batching; the
    /// output is scattered back so `result[i]` always corresponds to `crops[i]`.
    ///
    /// # Errors
    /// Returns [`crate::EngineError::Image`] if a crop cannot be resized,
    /// [`crate::EngineError::Inference`] if a forward pass fails, or
    /// [`crate::EngineError::OutputShape`] if the model's class count disagrees
    /// with the charset.
    pub fn recognize(&mut self, crops: &[&DynamicImage]) -> EngineResult<Vec<DecodedLine>> {
        if crops.is_empty() {
            return Ok(Vec::new());
        }

        let mut batches = rec_preprocess::plan(crops, &self.spec)?;
        // The backend keeps one session. Start with its current shape when
        // possible, avoiding a resize between calls without adding an arena.
        // Crop indices below restore caller order regardless of execution order.
        if let Some(last_shape) = self.last_shape {
            if let Some(first) = batches
                .iter()
                .position(|batch| batch.shape(self.spec.height).ok() == Some(last_shape))
            {
                batches.rotate_left(first);
            }
        }
        let mut out = vec![
            DecodedLine {
                text: String::new(),
                confidence: 0.0,
            };
            crops.len()
        ];

        for batch in &batches {
            let shape = batch.shape(self.spec.height)?;
            let (pre, spec) = (&mut self.pre, &self.spec);
            self.last_shape = None;
            let logits = self
                .backend
                .infer(shape, &mut |buf| pre.fill(crops, batch, spec, buf))?;
            self.last_shape = Some(shape);

            let decoded = CtcDecode::decode(&logits, &self.charset)?;
            // The batch may be padded past the crops it carries; zipping stops
            // at the shorter of the two, which drops the tail rows.
            for (line, crop_index) in decoded.into_iter().zip(&batch.items) {
                out[*crop_index] = line;
            }
        }

        Ok(out)
    }
}

#[cfg(test)]
#[path = "recognizer_schedule_tests.rs"]
mod schedule_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::MockBackend;
    use crate::tensor::Shape;
    use image::GrayImage;

    /// Labels: 0 blank, 1 'a', 2 'b', 3 'c', 4 ' '.
    fn charset() -> Charset {
        Charset::from_text("a\nb\nc\n", 0, true).expect("valid charset")
    }

    fn gray(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageLuma8(GrayImage::from_pixel(w, h, image::Luma([255])))
    }

    /// A backend whose output decodes to `text` for every row of the batch.
    fn backend_emitting(batch: usize, classes: usize, labels: &[usize]) -> MockBackend {
        let steps = labels.len();
        let mut data = vec![0.0_f32; batch * steps * classes];
        for n in 0..batch {
            for (t, label) in labels.iter().enumerate() {
                data[n * steps * classes + t * classes + label] = 0.9;
            }
        }
        let shape = Shape::new(&[batch as i32, steps as i32, classes as i32]).expect("valid shape");
        MockBackend::new(data, shape).expect("matching lengths")
    }

    #[test]
    fn no_crops_means_no_inference() {
        let backend = backend_emitting(1, charset().len(), &[1]);
        let mut rec = Recognizer::new(Box::new(backend), charset(), RecSpec::default());
        assert!(rec.recognize(&[]).expect("recognizes").is_empty());
    }

    #[test]
    fn a_single_crop_decodes_through_the_pipeline() {
        let cs = charset();
        // "abc": labels 1, 2, 3 with no repeats needing a blank.
        let backend = backend_emitting(1, cs.len(), &[1, 2, 3]);
        let spec = RecSpec {
            batch_buckets: vec![1],
            ..RecSpec::default()
        };
        let mut rec = Recognizer::new(Box::new(backend), cs, spec);

        let img = gray(200, 50);
        let lines = rec.recognize(&[&img]).expect("recognizes");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "abc");
        assert!(lines[0].confidence > 0.8);
    }

    #[test]
    fn results_are_returned_in_the_callers_order_not_the_batching_order() {
        let cs = charset();
        // Two crops in different width buckets, so they are planned as separate
        // batches and the wide one is processed second despite being first.
        let wide = gray(1000, 50);
        let narrow = gray(100, 50);
        let crops = vec![&wide, &narrow];

        let spec = RecSpec {
            batch_buckets: vec![1],
            ..RecSpec::default()
        };

        // Both batches share one canned output, so correctness here is about
        // placement rather than content: every slot must be filled.
        let backend = backend_emitting(1, cs.len(), &[1]);
        let mut rec = Recognizer::new(Box::new(backend), cs, spec);

        let lines = rec.recognize(&crops).expect("recognizes");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "a");
        assert_eq!(lines[1].text, "a");
    }

    #[test]
    fn a_padded_batch_ignores_its_empty_tail_rows() {
        let cs = charset();
        // 3 crops round up to the batch-4 bucket; the mock returns 4 rows.
        let backend = backend_emitting(4, cs.len(), &[1, 2]);
        let mut rec = Recognizer::new(Box::new(backend), cs, RecSpec::default());

        let img = gray(200, 50);
        let crops = vec![&img, &img, &img];
        let lines = rec.recognize(&crops).expect("recognizes");
        assert_eq!(
            lines.len(),
            3,
            "output length follows the crops, not the batch"
        );
        assert!(lines.iter().all(|l| l.text == "ab"));
    }

    #[test]
    fn every_shape_the_backend_sees_comes_from_the_bucket_tables() {
        let cs = charset();
        let spec = RecSpec::default();
        let allowed = spec
            .batch_buckets
            .iter()
            .flat_map(|b| {
                spec.width_buckets.iter().map(move |w| {
                    Shape::nchw(*b as usize, 3, 48, *w as usize).expect("valid shape")
                })
            })
            .collect();

        let backend = backend_emitting(8, cs.len(), &[1]).with_supported_shapes(allowed);
        let mut rec = Recognizer::new(Box::new(backend), cs, spec);

        let sizes = [(80, 50), (300, 48), (700, 40), (2000, 60), (150, 44)];
        let images: Vec<DynamicImage> = sizes.iter().map(|(w, h)| gray(*w, *h)).collect();
        let crops: Vec<&DynamicImage> = images.iter().collect();
        rec.recognize(&crops)
            .expect("only bucketed shapes may reach the backend");
    }

    #[test]
    fn a_charset_that_disagrees_with_the_model_is_reported() {
        // Model emits 99 classes, charset has 5.
        let backend = backend_emitting(1, 99, &[1]);
        let spec = RecSpec {
            batch_buckets: vec![1],
            ..RecSpec::default()
        };
        let mut rec = Recognizer::new(Box::new(backend), charset(), spec);

        let img = gray(200, 50);
        let err = rec.recognize(&[&img]).expect_err("mismatch is fatal");
        assert!(matches!(err, crate::EngineError::OutputShape(_)));
    }
}
