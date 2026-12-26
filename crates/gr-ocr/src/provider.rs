//! `OcrSubtitleProvider` — the three-task OCR pipeline orchestrator. Each
//! stage is a separate tokio task; data flows through two mpsc channels, and
//! a single `watch::Sender<bool>` carries the shutdown signal.
//!
//! The three task implementations live in their own files:
//! - [`crate::capture_task`] — capture task
//! - [`crate::preprocess_task`] — preprocess-and-gate task
//! - [`crate::inference_task`] — inference task

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use gr_core::session::{DetectionSink, SessionError, SubtitleSource};
use gr_core::{CaptureTarget, CaptureTargetInfo, Preset, RoiGeometry, RoiPreset, RoiRect};
use image::DynamicImage;
use parking_lot::Mutex as PlMutex;
use tokio::sync::{broadcast, mpsc, watch, RwLock};
use tokio::task::JoinHandle;
use tracing::{info, Instrument};

use crate::capture::ScreenCapture;
use crate::capture_task::{run_capture_task, SharedCaptureList, SharedCaptureSpecs};
use crate::engine::{TextDetector, TextRecognizer};
use crate::gates::{CaptureCadence, GateStats};
use crate::inference_task::run_inference_task;
use crate::preprocess::Pipeline;
use crate::preprocess_task::{run_preprocess_task, PreprocessTaskDeps};
use crate::sdr_colors::SdrColors;
use crate::settings::PipelineSettings;

/// Shared, single-instance text detector slot. `None` until a model is loaded;
/// the composition root shares one `Arc` across the provider and the dev
/// preview so the model loads at most once.
pub type SharedDetector = Arc<PlMutex<Option<Box<dyn TextDetector>>>>;
/// Shared, single-instance text recognizer slot. See [`SharedDetector`].
pub type SharedRecognizer = Arc<PlMutex<Option<Box<dyn TextRecognizer>>>>;

/// Aborts the wrapped tasks when dropped. Ensures that if `run`'s future is
/// cancelled (the session aborts the producer task instead of cooperatively
/// stopping) the three OCR child tasks are cancelled too, instead of detaching
/// and running forever.
struct AbortOnDrop(Vec<JoinHandle<()>>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        for h in &self.0 {
            h.abort();
        }
    }
}

/// Status surfaced to the UI over a broadcast channel.
#[derive(Debug, Clone)]
pub enum ProviderStatus {
    /// Engine load attempted; carries human-readable state.
    Loading,
    Ready,
    /// Soft failure — provider keeps running so the rest of the session works.
    Error {
        message: String,
    },
}

/// Raw capture job (capture task → preprocess task).
#[derive(Debug)]
pub struct RawRoiJob {
    pub name: String,
    pub crop: DynamicImage,
    /// Set when `crop` is tone-mapped from HDR: the colour rules must read it
    /// through this instead of directly.
    pub sdr_colors: Option<SdrColors>,
    /// Monotonic instant this frame was captured. Threaded to the inference
    /// task so the emitted detection can anchor its end-to-end latency at the
    /// frame that first recognized the candidate, without reconstructing a
    /// monotonic clock from wall time.
    pub captured_at: Instant,
    /// Wall-clock cost of the capture stage for this tick (shared across all
    /// ROIs captured together). Threaded downstream so the inference task can
    /// emit one consolidated per-stage perf log.
    pub capture_ms: f64,
}

/// What the preprocess-and-gate task decided about a frame — the payload of a
/// [`CookedRoiJob`]. Crucially, *every* surviving tick sends **some** payload
/// (never silently dropped), so the inference task's FSM keeps seeing frames
/// and can drive both the disappear/`Clear` path and Active-state keep-alive.
#[derive(Debug)]
pub enum CookedPayload {
    /// Changed frame with detected text → recognize these crops.
    Crops(Vec<crate::engine::DetectedCrop>),
    /// Same on-screen content as the last frame (pHash gate or crop-signature
    /// match) → replay the cached recognition, skipping OCR entirely.
    Unchanged,
    /// Changed frame with no text (signal-mask fail or zero detected crops) →
    /// feed empty text so the FSM's disappear/`Clear` logic runs.
    NoText,
}

/// Detected job (preprocess-and-gate task → inference task). The `payload`
/// tells the inference task whether to recognize, replay the cache, or clear.
/// The `*_ms` fields accumulate per-stage timings so the inference task can log
/// capture + preprocess + detect + recognize in a single line.
#[derive(Debug)]
pub struct CookedRoiJob {
    pub name: String,
    pub payload: CookedPayload,
    /// Width of the preprocessed image detection ran on — the coordinate
    /// space of every crop's bbox, and the denominator the center-line gate
    /// resolves its ratio bands against. `0` on payloads that skipped
    /// preprocessing (the gate short-circuits on a non-positive width).
    pub prepared_w: u32,
    /// Monotonic instant this tick's frame was captured (threaded from the
    /// capture task unchanged).
    pub captured_at: Instant,
    pub capture_ms: f64,
    pub preprocess_ms: f64,
    pub detect_ms: f64,
}

/// Composition config for the provider. The detector and recognizer are two
/// independent single-instance models (see [`SharedDetector`] /
/// [`SharedRecognizer`]): detection runs in the pre-inference gate, recognition
/// in the inference task.
#[derive(Debug)]
pub struct OcrProviderDeps {
    pub capture: Arc<dyn ScreenCapture>,
    pub detector: SharedDetector,
    pub recognizer: SharedRecognizer,
    pub settings: Arc<RwLock<gr_core::OcrSettings>>,
    pub status_tx: broadcast::Sender<ProviderStatus>,
}

/// Three-task OCR provider. `run` spawns the tasks; `update_settings` writes
/// through the `RwLock`; `activate` resolves the active preset (pre-compiling
/// per-ROI preprocessing pipelines + frame-diff state).
#[derive(Debug)]
pub struct OcrSubtitleProvider {
    capture: Arc<dyn ScreenCapture>,
    detector: SharedDetector,
    recognizer: SharedRecognizer,
    settings: Arc<RwLock<gr_core::OcrSettings>>,
    status_tx: broadcast::Sender<ProviderStatus>,

    shutdown_tx: watch::Sender<bool>,

    active_preset: Arc<RwLock<Option<Preset>>>,
    pipelines: Arc<PlMutex<HashMap<String, Arc<Pipeline>>>>,
    /// Per-ROI preset data resolved once at activate-time so the preprocess /
    /// inference tasks pay an `Arc` clone per frame instead of a preset
    /// `RwLock` read + linear find + `RoiPreset` clone.
    rois: Arc<PlMutex<HashMap<String, Arc<RoiPreset>>>>,
    /// `(name, spec)` capture list snapshot, rebuilt at activate-time; the
    /// capture task clones the `Arc` per tick instead of re-cloning every
    /// name/spec out of the preset.
    capture_list: SharedCaptureList,
    /// Parallel pre-cloned `Arc<[RoiSpec]>` so the capture task can hand the
    /// `&[RoiSpec]` straight to the backend without re-cloning each spec into
    /// a per-tick `Vec`. Built once at activate-time.
    capture_specs: SharedCaptureSpecs,
    /// Consolidated per-ROI gate state (frame hash, signal count, row
    /// projection, crop signature, recheck timestamps). Cleared at activate /
    /// deactivate; the NoText gates clear individual entries' anchors.
    gate_state: Arc<PlMutex<HashMap<String, crate::gate_state::RoiGateState>>>,
    /// Capture target resolved at activate-time and retained for session APIs.
    /// The capture task routes through `capture_info.target`.
    capture_target: Arc<RwLock<CaptureTarget>>,
    /// Resolved geometry for the current capture target. Re-read by the
    /// capture task on every tick; the concrete adapter refreshes live window
    /// dimensions before projecting the specs.
    capture_info: Arc<RwLock<CaptureTargetInfo>>,
}

impl OcrSubtitleProvider {
    /// Construct a provider. The caller wires `OcrProviderDeps` so the
    /// provider has no platform-specific knowledge.
    pub fn new(deps: OcrProviderDeps) -> Self {
        let (shutdown_tx, _) = watch::channel(false);
        let primary_info = CaptureTargetInfo {
            target: CaptureTarget::Primary,
            width: 0,
            height: 0,
        };
        Self {
            capture: deps.capture,
            detector: deps.detector,
            recognizer: deps.recognizer,
            settings: deps.settings,
            status_tx: deps.status_tx,
            shutdown_tx,
            active_preset: Arc::new(RwLock::new(None)),
            pipelines: Arc::new(PlMutex::new(HashMap::new())),
            rois: Arc::new(PlMutex::new(HashMap::new())),
            capture_list: Arc::new(PlMutex::new(Arc::from(Vec::new()))),
            capture_specs: Arc::new(PlMutex::new(Arc::from(Vec::new()))),
            gate_state: Arc::new(PlMutex::new(HashMap::new())),
            capture_target: Arc::new(RwLock::new(CaptureTarget::Primary)),
            capture_info: Arc::new(RwLock::new(primary_info)),
        }
    }

    pub fn status(&self) -> ProviderStatus {
        if self.models_loaded() {
            ProviderStatus::Ready
        } else {
            ProviderStatus::Loading
        }
    }

    /// Both models must be loaded for the provider to be functional.
    fn models_loaded(&self) -> bool {
        let det = self
            .detector
            .lock()
            .as_ref()
            .map(|d| d.is_loaded())
            .unwrap_or(false);
        let rec = self
            .recognizer
            .lock()
            .as_ref()
            .map(|r| r.is_loaded())
            .unwrap_or(false);
        det && rec
    }

    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<ProviderStatus> {
        self.status_tx.subscribe()
    }

    /// Apply a new settings snapshot to the live session. Fire-and-forget: the
    /// capture/preprocess/inference tasks each read on their own cadence, so we
    /// don't block the caller on the write here.
    pub fn update_settings(&self, settings: gr_core::OcrSettings) {
        let s = Arc::clone(&self.settings);
        tokio::spawn(async move {
            *s.write().await = settings;
        });
    }

    pub async fn set_settings(&self, settings: gr_core::OcrSettings) {
        *self.settings.write().await = settings;
    }

    /// Fresh geometry for `target`. Runs on the blocking pool: resolving a
    /// capture card opens the device, which takes seconds, and the app runs on
    /// very few async workers — blocking one stalls every other command,
    /// including the one that stops the session.
    pub async fn target_info_for(
        &self,
        target: &CaptureTarget,
    ) -> Result<CaptureTargetInfo, crate::OcrError> {
        let capture = Arc::clone(&self.capture);
        let target = target.clone();
        tokio::task::spawn_blocking(move || capture.target_info(&target))
            .await
            .map_err(|error| {
                crate::OcrError::CaptureFailed(format!("target info task failed: {error}"))
            })?
    }

    /// Pin the capture target and resolved geometry. The capture task
    /// reads `capture_target` on every tick; the preprocess / inference
    /// tasks do not need it.
    pub async fn set_capture_target(&self, target: CaptureTarget, info: CaptureTargetInfo) {
        *self.capture_target.write().await = target;
        *self.capture_info.write().await = info;
    }

    /// Returns the cached capture target.
    pub async fn capture_target(&self) -> CaptureTarget {
        self.capture_target.read().await.clone()
    }

    /// Resolve the active preset and capture target. Pre-compiles each
    /// ROI's preprocessing pipeline and seeds the per-ROI frame-hash table.
    pub async fn activate(&self, preset: Preset) {
        self.activate_with_target(preset, CaptureTarget::Primary)
            .await;
    }

    /// Like `activate` but also pins the capture target.
    pub async fn activate_with_target(&self, preset: Preset, target: CaptureTarget) {
        {
            let mut pipelines = self.pipelines.lock();
            pipelines.clear();
            for roi in &preset.rois {
                pipelines.insert(
                    roi.name.clone(),
                    Arc::new(Pipeline::from_steps(&roi.preprocessing)),
                );
            }
        }

        {
            let mut rois = self.rois.lock();
            rois.clear();
            for roi in &preset.rois {
                rois.insert(roi.name.clone(), Arc::new(roi.clone()));
            }
        }

        *self.capture_list.lock() = preset
            .rois
            .iter()
            .map(|r| (r.name.clone(), r.spec()))
            .collect::<Vec<_>>()
            .into();
        *self.capture_specs.lock() = preset
            .rois
            .iter()
            .map(|r| r.spec())
            .collect::<Vec<_>>()
            .into();

        self.gate_state.lock().clear();

        *self.capture_target.write().await = target.clone();
        let info = self
            .target_info_for(&target)
            .await
            .unwrap_or(CaptureTargetInfo {
                target,
                width: 0,
                height: 0,
            });
        *self.capture_info.write().await = info;
        *self.active_preset.write().await = Some(preset);
    }

    /// Release the per-session state this provider accumulates so idle RAM
    /// returns toward baseline after a session stops. Mirrors the resets
    /// `activate_with_target` performs at the *start* of a session — clearing
    /// the compiled preprocessing pipelines, the per-ROI frame-hash gate state,
    /// and the active preset. Idempotent; safe to call for non-OCR sessions.
    pub async fn deactivate(&self) {
        self.pipelines.lock().clear();
        self.rois.lock().clear();
        *self.capture_list.lock() = Arc::from(Vec::new());
        *self.capture_specs.lock() = Arc::from(Vec::new());
        self.gate_state.lock().clear();
        *self.active_preset.write().await = None;
    }

    /// Live-updates one ROI's `rect`/`geometry` in the running session — the
    /// overlay's interactive edit mode calls this so a dragged corner takes
    /// effect immediately, without restarting the session. No-op if the
    /// session isn't active or the name doesn't match a current ROI.
    ///
    /// Only `rect`/`geometry` change; preprocessing, signal detection, and
    /// every other per-ROI field stay whatever the pack already had. Clears
    /// the ROI's hold-skip-detection ink fingerprint (it described pixels
    /// under the *old* rect) so the next tick always runs a real detection
    /// instead of comparing against a now-meaningless baseline.
    pub async fn update_roi_rect(&self, roi_name: &str, rect: RoiRect, geometry: RoiGeometry) {
        let mut guard = self.active_preset.write().await;
        let Some(preset) = guard.as_mut() else {
            return;
        };
        let Some(target) = preset.rois.iter_mut().find(|r| r.name == roi_name) else {
            return;
        };
        target.rect = rect;
        target.geometry = geometry;

        {
            let mut rois = self.rois.lock();
            rois.clear();
            for roi in &preset.rois {
                rois.insert(roi.name.clone(), Arc::new(roi.clone()));
            }
        }
        *self.capture_list.lock() = preset
            .rois
            .iter()
            .map(|r| (r.name.clone(), r.spec()))
            .collect::<Vec<_>>()
            .into();
        *self.capture_specs.lock() = preset
            .rois
            .iter()
            .map(|r| r.spec())
            .collect::<Vec<_>>()
            .into();
        self.gate_state.lock().remove(roi_name);
    }

    /// Run the three-task pipeline until shutdown. Returns `Ok(())` on
    /// graceful shutdown or `Err(SessionError::ProviderError)` on fail-soft
    /// issues like missing OCR models.
    pub async fn run(&self, sink: Arc<dyn DetectionSink>) -> Result<(), SessionError> {
        // Ensure both models are loaded; if not, fail-soft.
        if !self.models_loaded() {
            let msg = "OCR engine not loaded (missing models?)".to_string();
            let _ = self.status_tx.send(ProviderStatus::Error {
                message: msg.clone(),
            });
            return Err(SessionError::ProviderError {
                source: SubtitleSource::Ocr,
                message: msg,
            });
        }

        let _ = self.status_tx.send(ProviderStatus::Ready);

        // Players send only the session log, so the target this session reads
        // from has to be stated inside it, not only in the daily app log.
        {
            let info = self.capture_info.read().await;
            let roi_count = self.capture_list.lock().len();
            info!(
                capture_target = ?info.target,
                width = info.width,
                height = info.height,
                roi_count,
                "OCR capture started"
            );
        }
        {
            // Developer-mode facts about GPUs, the game window and process
            // scheduling, logged once so the session file stays small.
            let capture = Arc::clone(&self.capture);
            let info = self.capture_info.read().await.clone();
            let span = tracing::Span::current();
            let logged = tokio::task::spawn_blocking(move || {
                span.in_scope(|| capture.log_session_diagnostics(&info));
            })
            .await;
            if let Err(error) = logged {
                tracing::debug!(%error, "session capture diagnostics task failed");
            }
        }

        // Session-start snapshot seeds the adaptive capture cadence (the
        // preprocess task re-reads live settings per job for the gate config).
        let cadence = {
            let s = self.settings.read().await;
            Arc::new(CaptureCadence::new(&PipelineSettings::from_ocr_settings(
                &s,
            )))
        };

        // Size both channels by the ROI count so that when several ROIs are
        // captured on the same tick, a busy preprocess/inference stage can't
        // force `try_send` to drop a *different* ROI's fresh job (capacity 1
        // held exactly one in-flight job across all ROIs, starving the rest).
        let roi_capacity = {
            let guard = self.active_preset.read().await;
            guard.as_ref().map(|p| p.rois.len()).unwrap_or(1).max(1)
        };
        let (raw_tx, mut raw_rx) = mpsc::channel::<RawRoiJob>(roi_capacity);
        let (cooked_tx, mut cooked_rx) = mpsc::channel::<CookedRoiJob>(roi_capacity);
        let mut shutdown_rx = self.shutdown_tx.subscribe();

        // Per-session drop-gate counters; summarized on shutdown.
        let stats = Arc::new(GateStats::default());
        // Rolling per-stage timings, logged every `LOG_INTERVAL` so the cost of
        // the ticks that never emit is observable too.
        let perf = Arc::new(crate::stage_perf::StagePerf::default());

        // `tokio::spawn` does not inherit the caller's span. The capture task
        // and the 15 s sampler are instrumented with the session span `run`
        // executes in, so capture-backend events and the rolling stage/gate
        // windows reach the per-session log. Preprocess and inference stay out
        // of it on purpose: their developer-mode diagnostics fire per frame
        // (several lines a second) and would swamp the file players send.

        // Spawn capture task
        let capture_handle = {
            let capture = Arc::clone(&self.capture);
            let capture_list = Arc::clone(&self.capture_list);
            let capture_specs = Arc::clone(&self.capture_specs);
            let capture_info = Arc::clone(&self.capture_info);
            let shutdown = self.shutdown_tx.clone();
            let raw_tx_clone = raw_tx.clone();
            let cadence = Arc::clone(&cadence);
            let perf = Arc::clone(&perf);
            tokio::spawn(
                async move {
                    run_capture_task(
                        capture,
                        capture_list,
                        capture_specs,
                        capture_info,
                        raw_tx_clone,
                        shutdown,
                        cadence,
                        perf,
                    )
                    .await;
                }
                .in_current_span(),
            )
        };

        // Spawn preprocess-and-gate task (owns the detector — detection is the
        // final gate before inference).
        let preprocess_handle = {
            let pipelines = Arc::clone(&self.pipelines);
            let gate_state = Arc::clone(&self.gate_state);
            let detector = Arc::clone(&self.detector);
            let rois = Arc::clone(&self.rois);
            let shutdown = self.shutdown_tx.clone();
            let stats = Arc::clone(&stats);
            let cadence = Arc::clone(&cadence);
            let settings = Arc::clone(&self.settings);
            let perf = Arc::clone(&perf);
            tokio::spawn(async move {
                run_preprocess_task(
                    PreprocessTaskDeps {
                        pipelines,
                        gate_state,
                        detector,
                        rois,
                        cadence,
                        settings,
                        cooked_tx,
                        shutdown,
                        stats,
                        perf,
                    },
                    &mut raw_rx,
                )
                .await;
            })
        };

        // Spawn inference task (owns the recognizer + the debounce state).
        let inference_handle = {
            let recognizer = Arc::clone(&self.recognizer);
            let gate_state = Arc::clone(&self.gate_state);
            let rois = Arc::clone(&self.rois);
            let settings = Arc::clone(&self.settings);
            let shutdown = self.shutdown_tx.clone();
            let stats = Arc::clone(&stats);
            let perf = Arc::clone(&perf);
            let cadence = Arc::clone(&cadence);
            tokio::spawn(async move {
                run_inference_task(
                    recognizer,
                    gate_state,
                    rois,
                    settings,
                    &mut cooked_rx,
                    sink,
                    shutdown,
                    stats,
                    perf,
                    cadence,
                )
                .await;
            })
        };

        // Spawn the stage-perf sampler. It sleeps for the whole window and only
        // logs when the window saw ticks, so an idle session costs nothing. The
        // gate counters ride the same window: their hit rates are only useful
        // while a subtitle is actually on screen, which the shutdown-only
        // summary cannot show without stopping the game.
        let perf_handle = {
            let perf = Arc::clone(&perf);
            let stats = Arc::clone(&stats);
            let mut shutdown_rx = self.shutdown_tx.subscribe();
            tokio::spawn(
                async move {
                    let mut previous = crate::gate_stats::GateStatsSnapshot::default();
                    loop {
                        tokio::select! {
                            () = tokio::time::sleep(crate::stage_perf::LOG_INTERVAL) => {
                                perf.log_window();
                                previous = stats.log_window(previous);
                            }
                            _ = shutdown_rx.changed() => break,
                        }
                    }
                }
                .in_current_span(),
            )
        };

        // Own the child handles in an abort-on-drop guard: if this future is
        // cancelled (the session aborts the producer task rather than calling
        // `shutdown`), dropping the guard aborts all children instead of
        // detaching them to run forever.
        let mut guard = AbortOnDrop(vec![
            capture_handle,
            preprocess_handle,
            inference_handle,
            perf_handle,
        ]);

        // Wait for shutdown.
        let _ = shutdown_rx.changed().await;
        info!("OcrSubtitleProvider: shutdown requested, stopping tasks");

        // Signal the children to exit.
        let _ = self.shutdown_tx.send(true);

        // Graceful path: drain all three by mutable reference (so the guard
        // still holds them — a cancellation mid-drain still aborts). They exit
        // cleanly on the shutdown signal; we don't propagate their errors.
        for handle in guard.0.iter_mut() {
            let _ = handle.await;
        }

        // Flush whatever the final partial window collected before summarizing.
        perf.log_window();
        stats.log_summary();
        Ok(())
    }

    /// Request shutdown. After this returns, `run()` will unblock.
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

impl gr_core::OverlayRoiSource for OcrSubtitleProvider {
    fn active_rois(&self) -> Vec<gr_core::ActiveRoi> {
        // `capture_list` is the ordered snapshot the capture task iterates;
        // `rois` carries the full presets. Joining here keeps preset order and
        // costs one hash lookup per ROI on the overlay's 250ms tracker tick.
        let capture_list = self.capture_list.lock().clone();
        let rois = self.rois.lock();
        capture_list
            .iter()
            .map(|(name, spec)| gr_core::ActiveRoi {
                name: name.clone(),
                spec: spec.clone(),
                bands: rois
                    .get(name)
                    .and_then(|roi| roi.center_line_filter.as_ref())
                    .map(|filter| {
                        filter
                            .bands
                            .iter()
                            .filter(|band| band.enabled)
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gr_core::{ReferenceFrame, RoiAnchor, RoiGeometry, RoiRect};

    #[derive(Debug)]
    struct TargetCapture {
        width: u32,
        height: u32,
    }

    impl ScreenCapture for TargetCapture {
        fn target_info(
            &self,
            target: &CaptureTarget,
        ) -> Result<CaptureTargetInfo, crate::OcrError> {
            Ok(CaptureTargetInfo {
                target: target.clone(),
                width: self.width,
                height: self.height,
            })
        }

        fn capture_full_target(
            &self,
            _info: &CaptureTargetInfo,
        ) -> Result<DynamicImage, crate::OcrError> {
            unreachable!()
        }

        fn capture_target_regions(
            &self,
            _info: &CaptureTargetInfo,
            _specs: &[gr_core::RoiSpec],
        ) -> Result<Vec<DynamicImage>, crate::OcrError> {
            unreachable!()
        }
    }

    fn provider(width: u32, height: u32) -> OcrSubtitleProvider {
        let (status_tx, _) = broadcast::channel(1);
        OcrSubtitleProvider::new(OcrProviderDeps {
            capture: Arc::new(TargetCapture { width, height }),
            detector: Arc::new(PlMutex::new(None)),
            recognizer: Arc::new(PlMutex::new(None)),
            settings: Arc::new(RwLock::new(gr_core::OcrSettings::default())),
            status_tx,
        })
    }

    fn anchored_preset() -> Preset {
        Preset {
            rois: vec![RoiPreset {
                name: "subtitle-bottom".to_owned(),
                rect: RoiRect {
                    x: 0.25,
                    y: 0.85,
                    width: 0.5,
                    height: 0.1,
                },
                geometry: RoiGeometry::Anchored {
                    reference: ReferenceFrame {
                        width: 1920,
                        height: 1080,
                    },
                    anchor: Some(RoiAnchor::BottomCenter),
                    ui_scale: None,
                },
                preprocessing: Vec::new(),
                signal_detection: None,
                center_line_filter: None,
                line_appearance: None,
                strip_speaker_prefix: false,
                multi_line: None,
                speaker_label: None,
            }],
        }
    }

    #[tokio::test]
    async fn overlay_roi_source_tracks_activation_lifecycle() {
        let provider = provider(1920, 1080);
        provider.activate(anchored_preset()).await;

        let active = gr_core::OverlayRoiSource::active_rois(&provider);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].name, "subtitle-bottom");
        assert_eq!(
            active[0].spec.to_pixels(1920, 1080),
            gr_core::PixelRect {
                x: 480,
                y: 918,
                width: 960,
                height: 108,
            }
        );
        assert!(active[0].bands.is_empty(), "no filter ⇒ no guides");

        provider.deactivate().await;
        assert!(gr_core::OverlayRoiSource::active_rois(&provider).is_empty());
    }

    #[tokio::test]
    async fn overlay_roi_source_exposes_only_enabled_center_line_bands() {
        let enabled = gr_core::CenterLineBand::centered(0.5);
        let disabled = gr_core::CenterLineBand {
            start_ratio: 0.0,
            width_ratio: 0.2,
            enabled: false,
        };
        let mut preset = anchored_preset();
        preset.rois[0].center_line_filter = Some(gr_core::CenterLineFilter {
            bands: vec![disabled, enabled.clone()],
        });

        let provider = provider(1920, 1080);
        provider.activate(preset).await;

        // A disabled band takes no part in the gate, so drawing it as a guide
        // would misrepresent what the filter actually keeps.
        let active = gr_core::OverlayRoiSource::active_rois(&provider);
        assert_eq!(active[0].bands, vec![enabled]);
    }

    #[tokio::test]
    async fn activate_seeds_info_for_actual_target() {
        let provider = provider(2560, 1440);
        let target = CaptureTarget::Monitor { id: 7 };
        provider
            .activate_with_target(anchored_preset(), target.clone())
            .await;
        assert_eq!(
            *provider.capture_info.read().await,
            CaptureTargetInfo {
                target,
                width: 2560,
                height: 1440,
            }
        );
    }

    #[tokio::test]
    async fn activate_preserves_anchored_capture_spec() {
        let provider = provider(3440, 1440);
        provider
            .activate_with_target(anchored_preset(), CaptureTarget::Monitor { id: 7 })
            .await;
        let list = provider.capture_list.lock().clone();
        assert_eq!(
            list[0].1.to_pixels(3440, 1440),
            gr_core::PixelRect {
                x: 1080,
                y: 1224,
                width: 1280,
                height: 144,
            }
        );
    }
}
