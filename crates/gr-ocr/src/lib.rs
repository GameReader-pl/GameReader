//! OCR subtitle pipeline. `OcrSubtitleProvider` is the public surface
//! implementing `gr_core::SubtitleProvider` — it captures ROIs, runs them
//! through a configurable pipeline (preprocessing + signal-mask + pHash +
//! MNN), debounces via FSM + emission ring, and emits `DetectedSubtitle`s
//! into the session sink.

pub mod benchmark;
mod cadence;
mod capture;
mod capture_task;
pub(crate) mod center_line_filter;
mod debouncer;
mod emission_gate;
pub mod engine;
mod frame_diff;
mod fsm;
mod gate_state;
mod gate_stats;
mod gates;
pub(crate) mod inference_task;
pub mod line_appearance;
pub(crate) mod line_filter;
mod line_pixels;
mod line_tracker;
mod pipeline;
pub mod pipeline_cache;
mod preprocess;
pub(crate) mod preprocess_task;
mod preview;
mod preview_diagnostics;
mod provider;
mod recognition_timing;
mod sdr_colors;
// Test doubles for the two model traits. Always compiled, not `#[cfg(test)]`:
// the pipeline and provider are generic over the traits and their tests build
// pipelines from these without pulling MNN in.
mod mocks;
pub mod settings;
pub mod signal_mask;
pub mod speaker_color;
mod stage_perf;
mod text_similarity;
mod types;

/// Internals exposed for the crate's own integration tests. Not a supported
/// API: the hold gate's fingerprints have to be exercised against the real
/// frames under `tweaks/`, which lives outside the unit-test scope.
#[doc(hidden)]
pub mod testing {
    pub use crate::frame_diff::{
        anchor_of, profile_delta, profile_stats, signal_anchor_of, HoldDistance, HoldMatch,
        InkAnchor,
    };
    pub use crate::gates::hold_anchor;
}

pub use capture::{NoopCapture, ScreenCapture};
pub use debouncer::SubtitleDebouncer;
pub use engine::{
    lines_from, DetectedCrop, OcrResult, RecognizedText, TextDetector, TextRecognizer,
};
#[cfg(feature = "mnn")]
pub use engine::{EngineOptions, GrDetector, GrRecognizer};
pub use fsm::FsmStatus;
pub use line_filter::{
    filter_lines_by_gates, sort_reading_order, FilteredLines, RejectReason, RejectedLine,
};
pub use line_tracker::{RoiLineTracker, TrackedEmission, MAX_TRACKED_LINES};
pub use mocks::{MockDetector, MockRecognizer};
pub use pipeline::OcrPipeline;
pub use pipeline_cache::{PipelineCache, PipelineKey};
pub use preprocess::Pipeline as PreprocessPipeline;
pub use preview::{PreviewImages, PreviewTimings, RecognizeOutcome};
pub use preview_diagnostics::{FrameDiagnostics, FrameVerdict, LineDiagnostic, LineVerdict};
pub use provider::{
    CookedPayload, CookedRoiJob, OcrProviderDeps, OcrSubtitleProvider, ProviderStatus, RawRoiJob,
    SharedDetector, SharedRecognizer,
};
pub use recognition_timing::RecognitionTiming;
pub use sdr_colors::{RuleColors, SdrColorMap, SdrColors};
pub use settings::PipelineSettings;
pub use types::{OcrError, OcrTextLine};

#[cfg(feature = "mnn")]
pub use benchmark::{build_summary, run_sweep, run_sweep_with_progress, SweepStep};
pub use benchmark::{
    default_baseline, default_ofat, load_dataset, load_datasets, validate, write_csv, write_json,
    write_markdown, AggregatedRow, BenchConfig, BenchImage, BenchImageMeta, BenchIteration,
    BenchResult, BenchSummary, EngineConfig, GridLevel, ImageBenchResult,
};

use std::sync::Arc;

use async_trait::async_trait;
use gr_core::session::{DetectionSink, SessionError, SubtitleProvider};
use gr_core::CaptureTarget;

/// `SubtitleProvider` adapter — wraps `OcrSubtitleProvider` for the session.
#[derive(Debug)]
pub struct OcrSubtitleProviderAdapter {
    inner: Arc<OcrSubtitleProvider>,
}

impl OcrSubtitleProviderAdapter {
    #[must_use]
    pub fn new(inner: Arc<OcrSubtitleProvider>) -> Self {
        Self { inner }
    }

    /// Preserve the adapter construction API; target resolution happens in
    /// `prepare` through the shared capture facade.
    #[must_use]
    pub fn with_capture_target(inner: Arc<OcrSubtitleProvider>, _target: CaptureTarget) -> Self {
        // The capture target is plumbed through `prepare` (see
        // [`SubtitleProvider::prepare`]); the adapter does not need to cache
        // its own copy.
        Self { inner }
    }
}

#[async_trait]
impl SubtitleProvider for OcrSubtitleProviderAdapter {
    async fn run(&self, sink: Arc<dyn DetectionSink>) -> Result<(), SessionError> {
        self.inner.run(sink).await
    }

    async fn prepare(&self, capture_target: &CaptureTarget) -> Result<(), SessionError> {
        let info = self
            .inner
            .target_info_for(capture_target)
            .await
            .map_err(|error| SessionError::CaptureTargetInvalid {
                target: Box::new(capture_target.clone()),
                message: error.to_string(),
            })?;
        self.inner
            .set_capture_target(capture_target.clone(), info)
            .await;
        Ok(())
    }

    async fn stop(&self) {
        // Fire the provider's watch signal so `run`'s three capture/preprocess/
        // inference tasks exit and `run` returns, instead of being orphaned when
        // the session aborts the producer task.
        self.inner.shutdown();
    }
}
