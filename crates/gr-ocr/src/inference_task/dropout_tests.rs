use super::*;
use std::collections::VecDeque;
use std::time::Duration;

use crate::engine::{DetectedCrop, RecognizedText, TextRecognizer};

#[derive(Debug)]
struct Reads(PlMutex<VecDeque<Vec<RecognizedText>>>);

impl TextRecognizer for Reads {
    fn recognize(&self, _: &[&DynamicImage]) -> Result<Vec<RecognizedText>, OcrError> {
        Ok(self.0.lock().pop_front().unwrap())
    }
    fn is_loaded(&self) -> bool {
        true
    }
}

struct Sink(mpsc::UnboundedSender<DetectedSubtitle>);
impl DetectionSink for Sink {
    fn emit(&self, detected: DetectedSubtitle) {
        self.0.send(detected).unwrap();
    }
}

async fn detections(frames: Vec<Option<(&str, f32)>>, multi: bool) -> Vec<DetectedSubtitle> {
    line_detections(
        frames
            .into_iter()
            .map(|frame| frame.into_iter().collect())
            .collect(),
        multi,
    )
    .await
}

async fn line_detections(mut frames: Vec<Vec<(&str, f32)>>, multi: bool) -> Vec<DetectedSubtitle> {
    const END: &str = "koniec testu";
    frames.extend([vec![(END, 0.9)], vec![(END, 0.9)]]);
    let reads = frames
        .iter()
        .filter(|frame| !frame.is_empty())
        .map(|frame| {
            frame
                .iter()
                .map(|(text, confidence)| RecognizedText {
                    text: (*text).into(),
                    confidence: *confidence,
                })
                .collect()
        })
        .collect();
    let recognizer: SharedRecognizer =
        Arc::new(PlMutex::new(Some(Box::new(Reads(PlMutex::new(reads))))));
    let roi: RoiPreset = serde_json::from_value(serde_json::json!({
        "name": "dialog", "rect": {"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0},
        "preprocessing": [],
        "multi_line": if multi { serde_json::json!({"coalesce_frames":0, "forget_frames":1}) } else { serde_json::Value::Null }
    })).unwrap();
    let rois = Arc::new(PlMutex::new(HashMap::from([(
        "dialog".into(),
        Arc::new(roi),
    )])));
    let settings = Arc::new(RwLock::new(OcrSettings {
        stable_frames: 0,
        min_text_length: 1,
        confidence_threshold: 0.5,
        ..OcrSettings::default()
    }));
    let (tx, mut rx) = mpsc::channel(32);
    let (out_tx, mut out_rx) = mpsc::unbounded_channel();
    let (shutdown, _) = watch::channel(false);
    let task_shutdown = shutdown.clone();
    let task = tokio::spawn(async move {
        run_inference_task(
            recognizer,
            Arc::default(),
            rois,
            settings,
            &mut rx,
            Arc::new(Sink(out_tx)),
            task_shutdown,
            Arc::new(GateStats::default()),
            Arc::new(StagePerf::default()),
            Arc::new(CaptureCadence::new(&PipelineSettings::default())),
        )
        .await;
    });
    for frame in frames {
        let payload = if !frame.is_empty() {
            CookedPayload::Crops(
                frame
                    .iter()
                    .enumerate()
                    .map(|(index, _)| DetectedCrop {
                        image: DynamicImage::new_rgb8(32, 16),
                        bbox: [0.0, index as f64 * 20.0, 32.0, index as f64 * 20.0 + 16.0],
                    })
                    .collect(),
            )
        } else {
            CookedPayload::NoText
        };
        tx.send(CookedRoiJob {
            name: "dialog".into(),
            payload,
            prepared_w: 32,
            captured_at: Instant::now(),
            capture_ms: 0.0,
            preprocess_ms: 0.0,
            detect_ms: 0.0,
        })
        .await
        .unwrap();
    }
    let mut out = Vec::new();
    loop {
        let detection = tokio::time::timeout(Duration::from_secs(5), out_rx.recv())
            .await
            .unwrap()
            .unwrap();
        if detection.text == END {
            break;
        }
        out.push(detection);
    }
    shutdown.send(true).unwrap();
    task.await.unwrap();
    out
}

#[tokio::test]
async fn metro_geigera_survives_rereading_the_upper_row_in_live_inference() {
    let readings = [
        "I...? Dalej nic? Artem, słyszę tylko tykanie licznika",
        "I...? Dalej nic? Artem, słysze tylko tykanie licznika",
        "I..? Dalej nic? Artem, slysze tylko tykanie licznika",
        "I...? Dalej nic? Arter, slysze tylko tykanie licznika",
    ];
    let mut frames: Vec<_> = readings
        .iter()
        .map(|top| vec![(*top, 0.97), ("Geigera.", 0.99)])
        .collect();
    // Confirm the short wrapped tail before exercising changed upper readings.
    frames.insert(0, frames[0].clone());
    let out = line_detections(frames, true).await;
    assert_eq!(out.len(), readings.len());
    for (index, detected) in out.iter().enumerate() {
        assert_eq!(detected.text, format!("{} Geigera.", readings[index]));
        assert_eq!(detected.lines, [readings[index], "Geigera."]);
        assert_eq!(detected.first_reading, index == 0);
        for row in 0..2 {
            assert!(Arc::ptr_eq(
                &out[0].line_lifetimes[row],
                &detected.line_lifetimes[row]
            ));
        }
    }
}

#[tokio::test]
async fn unreadable_crops_preserve_history_in_both_modes() {
    for multi in [false, true] {
        let mut frames = vec![Some(("Wszystko w porządku?", 0.9))];
        frames.extend([Some(("nieczytelne", 0.1)); 10]);
        frames.extend([Some(("Wszystko w porzadku?", 0.9)); 2]);
        let out = detections(frames, multi).await;
        assert_eq!(out.len(), 2);
        assert!(!out[1].first_reading);
        if multi {
            assert!(Arc::ptr_eq(
                &out[0].line_lifetimes[0],
                &out[1].line_lifetimes[0]
            ));
        }
    }
}

#[tokio::test]
async fn detector_miss_followed_by_noisy_read_keeps_the_same_lifetime() {
    let out = detections(
        vec![
            Some(("Wszystko w porządku?", 0.9)),
            None,
            Some(("Wszystko w porzadku?", 0.9)),
        ],
        true,
    )
    .await;
    assert_eq!(out.len(), 2);
    assert!(!out[1].first_reading);
    assert!(Arc::ptr_eq(
        &out[0].line_lifetimes[0],
        &out[1].line_lifetimes[0]
    ));
}

#[tokio::test]
async fn identical_greetings_in_new_occurrences_are_both_forwarded() {
    for multi in [false, true] {
        let mut frames = vec![Some(("cześć!", 0.9))];
        frames.extend([None; 6]);
        frames.push(Some(("cześć!", 0.9)));
        let out = detections(frames, multi).await;
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|d| d.first_reading));
    }
}
