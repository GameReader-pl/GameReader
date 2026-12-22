use super::*;
use std::sync::{Arc, Mutex};

// Each input row emits a label derived from its pixels, so reordering inference
// without scattering the decoded output back cannot accidentally pass.
#[derive(Debug)]
struct RecordingBackend {
    calls: Arc<Mutex<Vec<Shape>>>,
    output: Vec<f32>,
    fail_next: Arc<std::sync::atomic::AtomicBool>,
}

impl InferenceBackend for RecordingBackend {
    fn infer(
        &mut self,
        shape: Shape,
        fill: &mut dyn FnMut(&mut [f32]) -> EngineResult<()>,
    ) -> EngineResult<crate::tensor::TensorView<'_>> {
        self.calls.lock().expect("calls").push(shape);
        if self
            .fail_next
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            return Err(EngineError::Inference("injected failure".into()));
        }
        let mut input = vec![0.0; shape.elements()];
        fill(&mut input)?;
        let batch = shape.dim(0).expect("batch");
        let row_len = input.len() / batch;
        self.output = vec![0.0; batch * 3];
        for (row, pixels) in input.chunks_exact(row_len).enumerate() {
            let label = if pixels[0] > 0.0 { 1 } else { 2 };
            self.output[row * 3 + label] = 0.9;
        }
        crate::tensor::TensorView::new(&self.output, Shape::new(&[batch as i32, 1, 3])?)
    }

    fn supports_shape(&self, _: Shape) -> bool {
        true
    }
}

fn crop(width: u32, value: u8) -> DynamicImage {
    DynamicImage::ImageLuma8(image::GrayImage::from_pixel(
        width,
        48,
        image::Luma([value]),
    ))
}

fn recognizer(
    calls: &Arc<Mutex<Vec<Shape>>>,
    fail_next: Arc<std::sync::atomic::AtomicBool>,
    spec: RecSpec,
) -> Recognizer {
    let backend = RecordingBackend {
        calls: Arc::clone(calls),
        output: Vec::new(),
        fail_next,
    };
    let charset = Charset::from_text("a\nb\n", 0, false).expect("charset");
    Recognizer::new(Box::new(backend), charset, spec)
}

#[test]
fn repeated_frames_reuse_the_current_shape_and_preserve_line_order() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut rec = recognizer(&calls, Arc::default(), RecSpec::default());
    let wide = crop(1100, 255);
    let narrow = crop(100, 0);
    for _ in 0..3 {
        let result = rec.recognize(&[&wide, &narrow]).expect("recognize");
        assert_eq!(
            result
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
    }
    let widths: Vec<_> = calls
        .lock()
        .expect("calls")
        .iter()
        .map(|shape| shape.dim(3).expect("width"))
        .collect();
    assert_eq!(widths, [160, 1280, 1280, 160, 160, 1280]);
}

#[test]
fn an_absent_shape_and_changed_height_do_not_reuse_a_stale_schedule() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut rec = recognizer(&calls, Arc::default(), RecSpec::default());
    rec.recognize(&[&crop(300, 255)]).expect("initial");
    rec.recognize(&[&crop(100, 255), &crop(1100, 0)])
        .expect("absent shape");
    let mut spec = rec.spec().clone();
    spec.height = 24;
    rec.set_spec(spec);
    rec.recognize(&[&crop(100, 255), &crop(2200, 0)])
        .expect("new height");
    let widths: Vec<_> = calls
        .lock()
        .expect("calls")
        .iter()
        .map(|shape| shape.dim(3).expect("width"))
        .collect();
    assert_eq!(widths, [320, 160, 1280, 160, 1280]);
}

#[test]
fn a_failed_inference_discards_the_remembered_shape() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let fail_next = Arc::default();
    let mut rec = recognizer(&calls, Arc::clone(&fail_next), RecSpec::default());
    let images = [crop(100, 0), crop(1100, 255)];
    let crops: Vec<_> = images.iter().collect();
    rec.recognize(&crops).expect("initial");
    fail_next.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(rec.recognize(&crops).is_err());
    calls.lock().expect("calls").clear();
    rec.recognize(&crops).expect("recovered");
    assert_eq!(calls.lock().expect("calls")[0].dim(3), Some(160));
}

#[test]
fn reused_batches_keep_each_crop_in_its_original_slot() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let spec = RecSpec {
        batch_buckets: vec![1, 2],
        ..RecSpec::default()
    };
    let mut rec = recognizer(&calls, Arc::default(), spec);
    let images = [crop(1100, 255), crop(100, 0), crop(1100, 0)];
    let crops: Vec<_> = images.iter().collect();
    for _ in 0..2 {
        let result = rec.recognize(&crops).expect("recognize");
        assert_eq!(
            result
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "b"]
        );
    }
    let batches: Vec<_> = calls
        .lock()
        .expect("calls")
        .iter()
        .map(|s| (s.dim(0).unwrap(), s.dim(3).unwrap()))
        .collect();
    assert_eq!(batches, [(1, 160), (2, 1280), (2, 1280), (1, 160)]);
}
