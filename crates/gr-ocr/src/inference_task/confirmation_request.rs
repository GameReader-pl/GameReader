//! The live inference task asks the capture task for an early frame while a
//! short tracked line waits for its confirming reading, and not otherwise.

use std::time::Duration;

use super::*;
use crate::engine::{DetectedCrop, RecognizedText, TextRecognizer};

#[derive(Debug)]
struct OneRead(String);

impl TextRecognizer for OneRead {
    fn recognize(&self, _: &[&DynamicImage]) -> Result<Vec<RecognizedText>, OcrError> {
        Ok(vec![RecognizedText {
            text: self.0.clone(),
            confidence: 0.99,
        }])
    }
    fn is_loaded(&self) -> bool {
        true
    }
}

struct Discard;
impl DetectionSink for Discard {
    fn emit(&self, _: DetectedSubtitle) {}
}

/// Feeds one boxed reading of `text` through a tracked ROI and reports
/// whether the task requested an early confirmation capture.
async fn requests_confirmation(text: &str) -> bool {
    let recognizer: SharedRecognizer =
        Arc::new(PlMutex::new(Some(Box::new(OneRead(text.to_owned())))));
    let roi: RoiPreset = serde_json::from_value(serde_json::json!({
        "name": "dialog", "rect": {"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0},
        "preprocessing": [],
        "multi_line": {"coalesce_frames": 0, "forget_frames": 1}
    }))
    .expect("valid test ROI");
    let rois = Arc::new(PlMutex::new(HashMap::from([(
        "dialog".to_owned(),
        Arc::new(roi),
    )])));
    let settings = Arc::new(RwLock::new(OcrSettings {
        min_text_length: 1,
        confidence_threshold: 0.5,
        ..OcrSettings::default()
    }));
    let cadence = Arc::new(CaptureCadence::new(&PipelineSettings::default()));
    let (tx, mut rx) = mpsc::channel(4);
    let (shutdown, _) = watch::channel(false);
    let task = {
        let shutdown = shutdown.clone();
        let cadence = Arc::clone(&cadence);
        tokio::spawn(async move {
            run_inference_task(
                recognizer,
                Arc::default(),
                rois,
                settings,
                &mut rx,
                Arc::new(Discard),
                shutdown,
                Arc::new(GateStats::default()),
                Arc::new(StagePerf::default()),
                cadence,
            )
            .await;
        })
    };
    tx.send(CookedRoiJob {
        name: "dialog".to_owned(),
        payload: CookedPayload::Crops(vec![DetectedCrop {
            image: DynamicImage::new_rgb8(32, 16),
            bbox: [0.0, 0.0, 32.0, 16.0],
        }]),
        prepared_w: 32,
        captured_at: Instant::now(),
        capture_ms: 0.0,
        preprocess_ms: 0.0,
        detect_ms: 0.0,
    })
    .await
    .expect("inference task is running");
    let requested =
        tokio::time::timeout(Duration::from_millis(500), cadence.confirmation_requested())
            .await
            .is_ok();
    shutdown.send(true).expect("task holds a receiver");
    task.await.expect("inference task exits cleanly");
    requested
}

#[tokio::test]
async fn a_short_boxed_line_requests_an_early_confirmation_frame() {
    assert!(requests_confirmation("Jasne.").await);
}

#[tokio::test]
async fn a_long_line_emits_at_once_and_requests_nothing() {
    assert!(!requests_confirmation("To jest wystarczajaco dluga linia.").await);
}
