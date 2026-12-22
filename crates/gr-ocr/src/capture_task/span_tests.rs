//! The capture backend runs on the blocking pool, which does not inherit the
//! caller's span. Its events (backend creation, tier demotion, frame stalls)
//! only reach the per-session log when the session span is carried across.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gr_core::{CaptureTarget, CaptureTargetInfo, RoiGeometry, RoiRect, RoiSpec};
use image::DynamicImage;
use parking_lot::Mutex as PlMutex;
use tokio::sync::{mpsc, watch};
use tracing::Instrument;

use super::run_capture_task;
use crate::capture::ScreenCapture;
use crate::gates::CaptureCadence;
use crate::settings::PipelineSettings;
use crate::stage_perf::StagePerf;
use crate::types::OcrError;

#[derive(Debug)]
struct SpanProbeCapture {
    saw_session_span: AtomicBool,
    shutdown: watch::Sender<bool>,
}

impl ScreenCapture for SpanProbeCapture {
    fn target_info(&self, target: &CaptureTarget) -> Result<CaptureTargetInfo, OcrError> {
        Ok(CaptureTargetInfo {
            target: target.clone(),
            width: 64,
            height: 64,
        })
    }

    fn capture_full_target(&self, _info: &CaptureTargetInfo) -> Result<DynamicImage, OcrError> {
        unreachable!("the capture task only reads regions")
    }

    fn capture_target_regions(
        &self,
        _info: &CaptureTargetInfo,
        specs: &[RoiSpec],
    ) -> Result<Vec<DynamicImage>, OcrError> {
        let in_session = tracing::Span::current()
            .metadata()
            .is_some_and(|metadata| metadata.name() == "session");
        self.saw_session_span.store(in_session, Ordering::SeqCst);
        let _ = self.shutdown.send(true);
        Ok(specs
            .iter()
            .map(|_| DynamicImage::new_rgba8(8, 8))
            .collect())
    }
}

#[tokio::test]
async fn capture_backend_runs_inside_the_session_span() {
    // The registry tracks the current span per thread; it must be global
    // because the probe runs on a blocking-pool thread.
    let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry());

    let (shutdown, _) = watch::channel(false);
    let capture = Arc::new(SpanProbeCapture {
        saw_session_span: AtomicBool::new(false),
        shutdown: shutdown.clone(),
    });
    let spec = RoiSpec {
        rect: RoiRect {
            x: 0.0,
            y: 0.0,
            width: 0.5,
            height: 0.5,
        },
        geometry: RoiGeometry::Stretch,
    };
    let list: Arc<[(String, RoiSpec)]> = vec![("roi".to_owned(), spec.clone())].into();
    let specs: Arc<[RoiSpec]> = vec![spec].into();
    let info = CaptureTargetInfo {
        target: CaptureTarget::Primary,
        width: 64,
        height: 64,
    };
    let (raw_tx, _raw_rx) = mpsc::channel(1);
    let session_span = tracing::info_span!("session", session_id = "test");

    run_capture_task(
        Arc::clone(&capture) as Arc<dyn ScreenCapture>,
        Arc::new(PlMutex::new(list)),
        Arc::new(PlMutex::new(specs)),
        Arc::new(tokio::sync::RwLock::new(info)),
        raw_tx,
        shutdown,
        Arc::new(CaptureCadence::new(&PipelineSettings::default())),
        Arc::new(StagePerf::default()),
    )
    .instrument(session_span)
    .await;

    assert!(
        capture.saw_session_span.load(Ordering::SeqCst),
        "capture backend events would miss the per-session log"
    );
}
