use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

struct StartupEngine {
    fail_init: bool,
    shutdown: AtomicBool,
}

#[async_trait]
impl AudioEngine for StartupEngine {
    async fn init(&self) -> Result<(), SessionError> {
        if self.fail_init {
            Err(SessionError::Audio("device unavailable".to_owned()))
        } else {
            Ok(())
        }
    }

    async fn skip(&self) -> Result<(), SessionError> {
        unreachable!()
    }

    async fn play(&self, _clip: AudioClip) -> Result<PlaybackInfo, SessionError> {
        unreachable!()
    }

    async fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

struct BusyCaptureProvider;

#[async_trait]
impl SubtitleProvider for BusyCaptureProvider {
    async fn prepare(&self, target: &CaptureTarget) -> Result<(), SessionError> {
        Err(SessionError::CaptureTargetInvalid {
            target: Box::new(target.clone()),
            message: "video device is in use by another application".to_owned(),
        })
    }

    async fn run(&self, _sink: Arc<dyn DetectionSink>) -> Result<(), SessionError> {
        panic!("capture must not start after failed initialization")
    }
}

async fn assert_startup_rollback(fail_init: bool) {
    let engine = Arc::new(StartupEngine {
        fail_init,
        shutdown: AtomicBool::new(false),
    });
    let events = Arc::new(FakeEvents::default());
    let target = CaptureTarget::Device {
        id: "usb-capture".to_owned(),
        name: "USB2 Video".to_owned(),
    };
    let result = GameSession::start(
        sample_pack(),
        SessionDeps {
            loader: Arc::new(FakeLoader {
                subtitles: SubtitlesFile::from_entries(Vec::new()),
                clips: HashMap::new(),
            }),
            engine: engine.clone(),
            provider: Arc::new(BusyCaptureProvider),
            events: events.clone(),
            source: gr_core::SubtitleSource::Ocr,
            capture_target: target.clone(),
            matching: MatchingMode::WholeText,
            suppress_last_subtitle_replay: false,
            session_id: SessionId::new(),
        },
    )
    .await;

    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("startup should fail"),
    };
    if fail_init {
        assert!(matches!(error, SessionError::Audio(_)));
    } else {
        assert!(
            matches!(error, SessionError::CaptureTargetInvalid { target: actual, .. } if *actual == target)
        );
    }
    assert!(engine.shutdown.load(Ordering::SeqCst));
    assert_eq!(
        *events.statuses.lock().unwrap(),
        vec![
            SessionStatus::LoadingVoicePack,
            SessionStatus::InitializingAudio,
            SessionStatus::Stopped,
        ]
    );
}

#[tokio::test]
async fn busy_capture_card_shuts_down_audio_and_restores_stopped_status() {
    assert_startup_rollback(false).await;
}

#[tokio::test]
async fn failed_audio_initialization_shuts_down_and_restores_stopped_status() {
    assert_startup_rollback(true).await;
}
