use std::sync::mpsc as blocking;

use gr_core::{CaptureTarget, RoiGeometry, RoiRect};

use super::*;
use crate::settings::PipelineSettings;

#[derive(Debug, PartialEq)]
enum Event {
    Reading,
    Released,
}

#[derive(Debug)]
struct Probe {
    events: mpsc::UnboundedSender<Event>,
    resume: Arc<PlMutex<blocking::Receiver<()>>>,
    scoped: bool,
}

impl Drop for Probe {
    fn drop(&mut self) {
        if self.scoped {
            let _ = self.events.send(Event::Released);
        }
    }
}

impl ScreenCapture for Probe {
    fn session_capture(&self) -> Option<Arc<dyn ScreenCapture>> {
        Some(Arc::new(Self {
            events: self.events.clone(),
            resume: Arc::clone(&self.resume),
            scoped: true,
        }))
    }

    fn target_info(&self, _: &CaptureTarget) -> Result<CaptureTargetInfo, OcrError> {
        unreachable!()
    }

    fn capture_full_target(&self, _: &CaptureTargetInfo) -> Result<DynamicImage, OcrError> {
        unreachable!()
    }

    fn capture_target_regions(
        &self,
        _: &CaptureTargetInfo,
        _: &[RoiSpec],
    ) -> Result<Vec<DynamicImage>, OcrError> {
        assert!(self.scoped);
        self.events.send(Event::Reading).unwrap();
        self.resume
            .lock()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        Err(OcrError::CaptureUnavailable)
    }
}

async fn check_lifetime(abort: bool) {
    let (events, mut observed) = mpsc::unbounded_channel();
    let (resume, wait) = blocking::channel();
    let application = Arc::new(Probe {
        events,
        resume: Arc::new(PlMutex::new(wait)),
        scoped: false,
    });
    let spec = RoiSpec {
        rect: RoiRect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        },
        geometry: RoiGeometry::Stretch,
    };
    let info = CaptureTargetInfo {
        target: CaptureTarget::Primary,
        width: 10,
        height: 10,
    };
    let (raw_tx, _rx) = mpsc::channel(1);
    let (shutdown, _) = watch::channel(false);
    let cadence = Arc::new(CaptureCadence::new(&PipelineSettings::default()));
    cadence.request_confirmation();
    let task = tokio::spawn(run_capture_task(
        application.clone(),
        Arc::new(PlMutex::new(Arc::from([("roi".into(), spec.clone())]))),
        Arc::new(PlMutex::new(Arc::from([spec]))),
        Arc::new(tokio::sync::RwLock::new(info)),
        raw_tx,
        shutdown,
        cadence,
        Arc::new(StagePerf::default()),
    ));
    assert_eq!(observed.recv().await, Some(Event::Reading));
    if abort {
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert!(observed.is_empty());
        resume.send(()).unwrap();
    } else {
        resume.send(()).unwrap();
        task.await.unwrap();
    }
    assert_eq!(observed.recv().await, Some(Event::Released));
    assert_eq!(Arc::strong_count(&application), 1);
}

#[tokio::test]
async fn cancellation_keeps_session_alive_until_blocking_read_returns() {
    tokio::time::timeout(Duration::from_secs(5), check_lifetime(true))
        .await
        .unwrap();
}

#[tokio::test]
async fn unavailable_capture_releases_session_while_application_stays_alive() {
    tokio::time::timeout(Duration::from_secs(5), check_lifetime(false))
        .await
        .unwrap();
}
