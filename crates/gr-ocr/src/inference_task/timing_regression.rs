//! Production emission-path regressions for the candidate timing anchors.
//!
//! Every test drives the real [`run_inference_task`] over its channels and a
//! mock recognizer. Time is **real**: a tick's capture instant is taken before
//! its job is sent, the mock recognizer sleeps for a bounded, realistic
//! recognition cost, and the scripted stabilization gap is an actual sleep.
//! That is what lets these tests prove the relationship the metric contract
//! depends on — `emitted_at − captured_at` covers the reported OCR stages plus
//! the disjoint post-recognition `debounce_ms` — instead of comparing two
//! independently chosen synthetic fields.
//!
//! `recognized_at` is stamped inside the production inference task after
//! recognition completes, so the tests wait for the recognizer's completion
//! signal before starting the stabilization gap.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::*;
use crate::engine::{DetectedCrop, RecognizedText, TextRecognizer};

/// Real recognition work, so `recognize_ms` and the recognition-completion
/// instant are meaningfully after the capture anchor.
const RECOGNITION: Duration = Duration::from_millis(5);
/// Float/clock slack for the `>=` relationships; not a substitute for the real
/// waits the tests script.
const CLOCK_SLACK_MS: f64 = 1.0;

#[derive(Debug)]
struct Reads {
    reads: PlMutex<VecDeque<Result<Vec<RecognizedText>, OcrError>>>,
    recognized: mpsc::UnboundedSender<Instant>,
}

impl TextRecognizer for Reads {
    fn recognize(&self, _: &[&DynamicImage]) -> Result<Vec<RecognizedText>, OcrError> {
        std::thread::sleep(RECOGNITION);
        let out = self
            .reads
            .lock()
            .pop_front()
            .expect("one queued read per Crops tick");
        // Sent immediately before returning: the production task stamps its
        // own `recognized_at` microseconds later, after the blocking join.
        let _ = self.recognized.send(Instant::now());
        out
    }

    fn is_loaded(&self) -> bool {
        true
    }
}

struct Sink(mpsc::UnboundedSender<DetectedSubtitle>);

impl DetectionSink for Sink {
    fn emit(&self, detected: DetectedSubtitle) {
        self.0.send(detected).expect("test receiver alive");
    }
}

struct Harness {
    gates: Arc<PlMutex<HashMap<String, RoiGateState>>>,
    tx: mpsc::Sender<CookedRoiJob>,
    out_rx: mpsc::UnboundedReceiver<DetectedSubtitle>,
    recognized_rx: mpsc::UnboundedReceiver<Instant>,
    shutdown: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl Harness {
    fn new(reads: Vec<Vec<(&str, f32)>>, stable_frames: u8, multi_line: bool) -> Self {
        let reads = reads
            .into_iter()
            .map(|frame| {
                frame
                    .into_iter()
                    .map(|(text, confidence)| RecognizedText {
                        text: text.to_owned(),
                        confidence,
                    })
                    .collect()
            })
            .map(Ok)
            .collect();
        Self::scripted(reads, stable_frames, multi_line)
    }

    fn scripted(
        reads: VecDeque<Result<Vec<RecognizedText>, OcrError>>,
        stable_frames: u8,
        multi_line: bool,
    ) -> Self {
        let (recognized_tx, recognized_rx) = mpsc::unbounded_channel();
        let recognizer: SharedRecognizer = Arc::new(PlMutex::new(Some(Box::new(Reads {
            reads: PlMutex::new(reads),
            recognized: recognized_tx,
        }))));
        let roi: RoiPreset = serde_json::from_value(serde_json::json!({
            "name": "dialog",
            "rect": {"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0},
            "preprocessing": [],
            "multi_line": if multi_line {
                serde_json::json!({"coalesce_frames": 0, "forget_frames": 1})
            } else {
                serde_json::Value::Null
            }
        }))
        .expect("valid test ROI");
        let rois = Arc::new(PlMutex::new(HashMap::from([(
            "dialog".to_owned(),
            Arc::new(roi),
        )])));
        let settings = Arc::new(RwLock::new(OcrSettings {
            stable_frames,
            min_text_length: 1,
            confidence_threshold: 0.5,
            ..OcrSettings::default()
        }));
        let (tx, mut rx) = mpsc::channel(32);
        let (out_tx, out_rx) = mpsc::unbounded_channel();
        let (shutdown, _) = watch::channel(false);
        let task_shutdown = shutdown.clone();
        let gates = Arc::new(PlMutex::new(HashMap::new()));
        let task_gates = Arc::clone(&gates);
        let task = tokio::spawn(async move {
            run_inference_task(
                recognizer,
                task_gates,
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
        Self {
            gates,
            tx,
            out_rx,
            recognized_rx,
            shutdown,
            task,
        }
    }

    /// Capture instant for a tick that carries no OCR stages (`Unchanged`/
    /// `NoText`): now.
    fn tick() -> Instant {
        Instant::now()
    }

    /// Send a recognizing tick and return its capture anchor.
    ///
    /// The anchor is placed `capture + preprocess + detect` before dispatch,
    /// because those stages really run before this job reaches the inference
    /// task in production. Recognition itself then takes [`RECOGNITION`] in
    /// the mock. This is a bounded deterministic timeline: the reported stage
    /// costs and the real recognition wait, not two unrelated constants.
    async fn crops(
        &self,
        capture_ms: f64,
        preprocess_ms: f64,
        detect_ms: f64,
        texts: usize,
    ) -> Instant {
        let pre_recognition_ms = capture_ms + preprocess_ms + detect_ms;
        let captured_at = Instant::now() - Duration::from_secs_f64(pre_recognition_ms / 1000.0);
        let crops = (0..texts)
            .map(|row| DetectedCrop {
                image: DynamicImage::new_rgb8(32, 16),
                bbox: [0.0, row as f64 * 20.0, 32.0, row as f64 * 20.0 + 16.0],
            })
            .collect();
        self.send(CookedRoiJob {
            name: "dialog".to_owned(),
            payload: CookedPayload::Crops(crops),
            prepared_w: 32,
            captured_at,
            capture_ms,
            preprocess_ms,
            detect_ms,
        })
        .await;
        captured_at
    }

    async fn unchanged(&self, captured_at: Instant, capture_ms: f64) {
        self.send(CookedRoiJob {
            name: "dialog".to_owned(),
            payload: CookedPayload::Unchanged,
            prepared_w: 0,
            captured_at,
            capture_ms,
            preprocess_ms: 0.0,
            detect_ms: 0.0,
        })
        .await;
    }

    async fn no_text(&self, captured_at: Instant) {
        self.send(CookedRoiJob {
            name: "dialog".to_owned(),
            payload: CookedPayload::NoText,
            prepared_w: 0,
            captured_at,
            capture_ms: 0.0,
            preprocess_ms: 0.0,
            detect_ms: 0.0,
        })
        .await;
    }

    async fn send(&self, job: CookedRoiJob) {
        self.tx.send(job).await.expect("inference task alive");
    }

    /// Wait until the mock recognizer finished a tick's recognition.
    async fn recognized(&mut self) -> Instant {
        tokio::time::timeout(Duration::from_secs(5), self.recognized_rx.recv())
            .await
            .expect("recognition within timeout")
            .expect("task alive")
    }

    async fn next(&mut self) -> DetectedSubtitle {
        tokio::time::timeout(Duration::from_secs(5), self.out_rx.recv())
            .await
            .expect("emission within timeout")
            .expect("sink alive")
    }

    async fn finish(self) {
        self.shutdown.send(true).expect("task alive");
        self.task.await.expect("inference task joins");
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[tokio::test]
async fn failed_recognition_invalidates_both_anchors_and_cannot_confirm_an_older_reading() {
    let read = |text: &str| {
        Ok(vec![RecognizedText {
            text: text.into(),
            confidence: 0.99,
        }])
    };
    let mut harness = Harness::scripted(
        VecDeque::from([
            read("previous candidate"),
            Err(OcrError::EngineNotLoaded),
            read("completely different subtitle"),
        ]),
        1,
        false,
    );
    {
        let mut gates = harness.gates.lock();
        for roi in ["dialog", "other"] {
            gates.insert(
                roi.to_owned(),
                RoiGateState {
                    crop_sig: Some(vec![]),
                    ..RoiGateState::default()
                },
            );
        }
    }
    harness.crops(0.0, 0.0, 0.0, 1).await;
    harness.crops(0.0, 0.0, 0.0, 1).await;
    harness.unchanged(Harness::tick(), 0.0).await;
    let retried = harness.crops(0.0, 0.0, 0.0, 1).await;
    harness.unchanged(Harness::tick(), 0.0).await;
    let detected = harness.next().await;
    assert_eq!(detected.text, "completely different subtitle");
    assert_eq!(detected.captured_at, Some(retried));
    assert!(!harness.gates.lock().contains_key("dialog"));
    assert!(harness.gates.lock().contains_key("other"));
    harness.finish().await;
}

fn stage_sum(detected: &DetectedSubtitle) -> f64 {
    detected.capture_ms + detected.preprocess_ms + detected.detect_ms + detected.recognize_ms
}

/// The provider-side span must cover the occurrence's OCR stages and the
/// post-recognition stabilization wait without overlap.
fn assert_disjoint_provider_span(detected: &DetectedSubtitle, captured_at: Instant) {
    let emitted_at = detected
        .emitted_at
        .expect("OCR detections carry an emission instant");
    let provider_span_ms = ms(emitted_at.saturating_duration_since(captured_at));
    let stages = stage_sum(detected);
    assert!(
        provider_span_ms + CLOCK_SLACK_MS >= detected.debounce_ms + stages,
        "provider span {provider_span_ms}ms must cover debounce {}ms + OCR stages {stages}ms",
        detected.debounce_ms
    );
}

#[tokio::test]
async fn recognizes_at_tick_a_and_emits_after_debounce_anchors_the_detection_at_a() {
    let mut harness = Harness::new(vec![vec![("hello there", 0.9)]], 1, false);
    let a = harness.crops(5.0, 2.0, 8.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(70)).await;
    harness.unchanged(Harness::tick(), 3.0).await;

    let detected = harness.next().await;
    assert_eq!(detected.text, "hello there");
    assert_eq!(
        detected.captured_at,
        Some(a),
        "e2e must start at the first recognizing tick, not the emitting tick"
    );
    assert_eq!(
        (
            detected.capture_ms,
            detected.preprocess_ms,
            detected.detect_ms
        ),
        (5.0, 2.0, 8.0),
        "stage costs must come from the recognizing tick"
    );
    assert!(
        detected.recognize_ms >= 4.0,
        "the recognizing tick's OCR compute must be reported, got {}",
        detected.recognize_ms
    );
    assert!(
        detected.debounce_ms >= 60.0,
        "debounce must cover the real A→B stabilization wait, got {}",
        detected.debounce_ms
    );
    assert_disjoint_provider_span(&detected, a);
    assert!(detected.first_reading);

    harness.finish().await;
}

#[tokio::test]
async fn re_recognizing_the_same_pending_candidate_keeps_its_first_anchor() {
    let mut harness = Harness::new(
        vec![
            vec![("hello there", 0.9)],
            vec![("hello there", 0.9)],
            vec![("hello there", 0.9)],
        ],
        2,
        false,
    );
    // Three recognition ticks; only the first may define the anchor, the
    // reported stage costs and the start of the stabilization wait.
    let a = harness.crops(5.0, 2.0, 8.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(40)).await;
    harness.crops(6.0, 3.0, 9.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(40)).await;
    harness.crops(7.0, 4.0, 10.0, 1).await;
    harness.recognized().await;

    let detected = harness.next().await;
    assert_eq!(
        detected.captured_at,
        Some(a),
        "a re-read of the same pending candidate must not reset the anchor"
    );
    assert!(
        detected.debounce_ms >= 70.0,
        "debounce must start at the first recognition's completion, got {}",
        detected.debounce_ms
    );
    assert_eq!(
        (
            detected.capture_ms,
            detected.preprocess_ms,
            detected.detect_ms
        ),
        (5.0, 2.0, 8.0),
        "stage costs must stay on the first recognizing tick"
    );
    assert_disjoint_provider_span(&detected, a);

    harness.finish().await;
}

#[tokio::test]
async fn a_replacement_candidate_anchors_at_its_own_first_recognition() {
    let mut harness = Harness::new(
        vec![vec![("hello there", 0.9)], vec![("goodbye now", 0.9)]],
        1,
        false,
    );
    harness.crops(5.0, 2.0, 8.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(40)).await;
    // A different line retires the previous candidate on this tick; the
    // following stable frame emits the replacement.
    let b = harness.crops(6.0, 3.0, 9.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(40)).await;
    harness.unchanged(Harness::tick(), 3.0).await;

    let detected = harness.next().await;
    assert_eq!(detected.text, "goodbye now");
    assert_eq!(
        detected.captured_at,
        Some(b),
        "a replacement must not inherit the previous candidate's timing"
    );
    assert!(
        detected.debounce_ms >= 30.0,
        "the replacement's own wait is reported, got {}",
        detected.debounce_ms
    );
    assert_eq!(
        (
            detected.capture_ms,
            detected.preprocess_ms,
            detected.detect_ms
        ),
        (6.0, 3.0, 9.0)
    );
    assert_disjoint_provider_span(&detected, b);

    harness.finish().await;
}

#[tokio::test]
async fn a_back_to_back_replacement_emits_on_its_own_tick_without_a_confirmation_wait() {
    // Production default `stable_frames: 0`. A line replacing the one on
    // screen used to wait for the next capture (one full capture interval,
    // ~250 ms) before it was published; it now goes out on the tick that
    // recognized it, anchored to that tick.
    let mut harness = Harness::new(
        vec![vec![("hello there", 0.9)], vec![("goodbye now", 0.9)]],
        0,
        false,
    );
    harness.crops(5.0, 2.0, 8.0, 1).await;
    let first = harness.next().await;
    assert_eq!(first.text, "hello there");
    assert!(first.first_reading);

    let b = harness.crops(6.0, 3.0, 9.0, 1).await;
    let detected = harness.next().await;
    assert_eq!(detected.text, "goodbye now");
    assert!(!detected.first_reading);
    assert_eq!(
        detected.captured_at,
        Some(b),
        "a replacement must not inherit the previous line's timing"
    );
    assert!(
        detected.debounce_ms < 20.0,
        "a replacement must not wait for a confirmation tick, got {}",
        detected.debounce_ms
    );
    assert_eq!(
        (
            detected.capture_ms,
            detected.preprocess_ms,
            detected.detect_ms
        ),
        (6.0, 3.0, 9.0)
    );
    assert_disjoint_provider_span(&detected, b);

    harness.finish().await;
}

#[tokio::test]
async fn an_unreadable_frame_does_not_leave_a_stale_anchor() {
    let mut harness = Harness::new(
        vec![
            vec![("hello there", 0.9)],
            vec![], // crops detected, nothing recognizable
            vec![("hello there", 0.9)],
        ],
        1,
        false,
    );
    harness.crops(5.0, 2.0, 8.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    harness.crops(6.0, 3.0, 9.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    let c = harness.crops(7.0, 4.0, 10.0, 1).await;
    harness.recognized().await;

    let detected = harness.next().await;
    assert_eq!(
        detected.captured_at,
        Some(c),
        "an unreadable frame must not be inherited by the next reading"
    );
    assert_eq!(
        (
            detected.capture_ms,
            detected.preprocess_ms,
            detected.detect_ms
        ),
        (7.0, 4.0, 10.0)
    );
    assert_disjoint_provider_span(&detected, c);

    harness.finish().await;
}

#[tokio::test]
async fn a_clear_between_readings_starts_a_new_anchor() {
    let mut harness = Harness::new(
        vec![vec![("hello there", 0.9)], vec![("hello there", 0.9)]],
        1,
        false,
    );
    harness.crops(5.0, 2.0, 8.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    harness.no_text(Harness::tick()).await;
    // The FSM is back in Idle, so this is a first reading again; the next
    // stable frame emits it.
    let c = harness.crops(7.0, 4.0, 10.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    harness.unchanged(Harness::tick(), 3.0).await;

    let detected = harness.next().await;
    assert_eq!(
        detected.captured_at,
        Some(c),
        "a cleared region must not inherit the previous appearance's timing"
    );
    assert!(
        detected.debounce_ms >= 20.0,
        "the new appearance's wait starts at its own first recognition, got {}",
        detected.debounce_ms
    );
    assert_disjoint_provider_span(&detected, c);

    harness.finish().await;
}

#[tokio::test]
async fn separate_speaker_lifetimes_keep_separate_anchors() {
    let mut harness = Harness::new(
        vec![
            vec![("Pierwsza kwestia", 0.9)],
            vec![("Pierwsza kwestia", 0.9), ("Druga kwestia", 0.9)],
        ],
        0,
        true,
    );
    let a = harness.crops(5.0, 2.0, 8.0, 1).await;
    harness.recognized().await;

    let first = harness.next().await;
    assert_eq!(first.text, "Pierwsza kwestia");
    assert_eq!(
        first.captured_at,
        Some(a),
        "the first speaker's line anchors at its own appearance"
    );

    let b = harness.crops(6.0, 3.0, 9.0, 2).await;
    harness.recognized().await;

    let second = harness.next().await;
    assert_eq!(second.text, "Druga kwestia");
    assert_eq!(
        second.captured_at,
        Some(b),
        "the second speaker's line must not inherit the first lifetime's anchor"
    );
    assert_eq!(
        (second.capture_ms, second.preprocess_ms, second.detect_ms),
        (6.0, 3.0, 9.0),
        "the second speaker's stage costs must come from its own tick"
    );
    assert_disjoint_provider_span(&second, b);

    harness.finish().await;
}

#[tokio::test]
async fn a_short_tracked_line_reports_the_stages_of_the_tick_that_first_recognized_it() {
    let mut harness = Harness::new(vec![vec![("Tak.", 0.9)], vec![("Tak.", 0.9)]], 0, true);
    // A short line waits one extra capture for confirmation, so the emit
    // happens at B but the occurrence began at A.
    let a = harness.crops(5.0, 2.0, 8.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    harness.crops(6.0, 3.0, 9.0, 1).await;
    harness.recognized().await;

    let detected = harness.next().await;
    assert_eq!(detected.text, "Tak.");
    assert_eq!(
        detected.captured_at,
        Some(a),
        "the tracker's confirmation wait must be part of e2e"
    );
    assert!(
        detected.debounce_ms >= 50.0,
        "the confirmation wait is reported, got {}",
        detected.debounce_ms
    );
    assert_eq!(
        (
            detected.capture_ms,
            detected.preprocess_ms,
            detected.detect_ms
        ),
        (5.0, 2.0, 8.0),
        "a later confirmation tick must not replace the original stages"
    );
    assert_disjoint_provider_span(&detected, a);

    harness.finish().await;
}

#[tokio::test]
async fn a_disappearing_short_tracked_line_flushes_with_its_original_stages() {
    let mut harness = Harness::new(vec![vec![("Tak.", 0.9)]], 0, true);
    let a = harness.crops(5.0, 2.0, 8.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    // `NoText` drops the ROI-wide recognition cache before the tracker flushes
    // its withheld caption; the pending line must carry its own packet.
    harness.no_text(Harness::tick()).await;

    let detected = harness.next().await;
    assert_eq!(detected.text, "Tak.");
    assert_eq!(
        detected.captured_at,
        Some(a),
        "the flush must anchor at the withheld caption's first recognition"
    );
    assert_eq!(
        (
            detected.capture_ms,
            detected.preprocess_ms,
            detected.detect_ms
        ),
        (5.0, 2.0, 8.0),
        "the disappearing caption must not flush with zeroed stages"
    );
    assert!(
        detected.recognize_ms >= 4.0,
        "the original recognition cost must survive the flush, got {}",
        detected.recognize_ms
    );
    assert!(
        detected.debounce_ms >= 50.0,
        "the flush wait starts at the original recognition completion, got {}",
        detected.debounce_ms
    );
    assert_disjoint_provider_span(&detected, a);

    harness.finish().await;
}

#[tokio::test]
async fn a_replaced_short_tracked_line_flushes_with_its_original_stages() {
    let mut harness = Harness::new(
        vec![
            vec![("Tak.", 0.9)],
            vec![("To jest długa kwestia po potwierdzeniu.", 0.9)],
        ],
        0,
        true,
    );
    let a = harness.crops(5.0, 2.0, 8.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(40)).await;
    let b = harness.crops(6.0, 3.0, 9.0, 1).await;
    harness.recognized().await;

    let flushed = harness.next().await;
    assert_eq!(flushed.text, "Tak.");
    assert_eq!(flushed.captured_at, Some(a));
    assert_eq!(
        (flushed.capture_ms, flushed.preprocess_ms, flushed.detect_ms),
        (5.0, 2.0, 8.0),
        "the replacement flush must keep the pending caption's own stages"
    );
    assert_disjoint_provider_span(&flushed, a);

    let replacement = harness.next().await;
    assert_eq!(replacement.text, "To jest długa kwestia po potwierdzeniu.");
    assert_eq!(replacement.captured_at, Some(b));
    assert_eq!(
        (
            replacement.capture_ms,
            replacement.preprocess_ms,
            replacement.detect_ms
        ),
        (6.0, 3.0, 9.0),
        "the replacing line reports its own tick"
    );

    harness.finish().await;
}

#[tokio::test]
async fn a_grouped_pending_run_anchors_and_reports_the_earliest_occurrence() {
    let mut harness = Harness::new(
        vec![
            vec![("Tak.", 0.9)],
            vec![
                ("Tak.", 0.9),
                ("To jest długa kwestia po potwierdzeniu.", 0.9),
            ],
        ],
        0,
        true,
    );
    let a = harness.crops(5.0, 2.0, 8.0, 1).await;
    harness.recognized().await;
    tokio::time::sleep(Duration::from_millis(40)).await;
    harness.crops(6.0, 3.0, 9.0, 2).await;
    harness.recognized().await;

    let detected = harness.next().await;
    assert_eq!(
        detected.text,
        "Tak. To jest długa kwestia po potwierdzeniu."
    );
    assert_eq!(
        detected.captured_at,
        Some(a),
        "the run anchors at the earliest pending occurrence"
    );
    assert_eq!(
        (
            detected.capture_ms,
            detected.preprocess_ms,
            detected.detect_ms
        ),
        (5.0, 2.0, 8.0),
        "the run's stage costs must belong to the anchor's tick"
    );
    assert_disjoint_provider_span(&detected, a);

    harness.finish().await;
}
