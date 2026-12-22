use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct SkipEngine {
    played: UnboundedSender<SubtitleId>,
    skips: AtomicUsize,
    shutdowns: AtomicUsize,
}

struct SkipProvider(Mutex<Option<tokio::sync::oneshot::Sender<Arc<dyn DetectionSink>>>>);

#[async_trait]
impl SubtitleProvider for SkipProvider {
    async fn run(&self, sink: Arc<dyn DetectionSink>) -> Result<(), SessionError> {
        self.0
            .lock()
            .unwrap()
            .take()
            .unwrap()
            .send(sink)
            .ok()
            .unwrap();
        Ok(())
    }
}

#[async_trait]
impl AudioEngine for SkipEngine {
    async fn init(&self) -> Result<(), SessionError> {
        Ok(())
    }

    async fn play(&self, clip: AudioClip) -> Result<PlaybackInfo, SessionError> {
        self.played.send(clip.id).unwrap();
        Ok(PlaybackInfo { speed: 1.0 })
    }

    async fn skip(&self) -> Result<(), SessionError> {
        self.skips.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    async fn shutdown(&self) {
        self.shutdowns.fetch_add(1, Ordering::Relaxed);
    }
}

#[tokio::test]
async fn skip_forwards_to_queue_owner_without_stopping_or_resetting_history() {
    let (played, mut received) = mpsc::unbounded_channel();
    let (ready, sink) = tokio::sync::oneshot::channel();
    let engine = Arc::new(SkipEngine {
        played,
        skips: AtomicUsize::new(0),
        shutdowns: AtomicUsize::new(0),
    });
    let session = GameSession::start(
        sample_pack(),
        SessionDeps {
            loader: Arc::new(FakeLoader {
                subtitles: SubtitlesFile::from_entries(vec![
                    entry("a", "First reply"),
                    entry("b", "Second reply"),
                ]),
                clips: HashMap::from([("a".into(), vec![1]), ("b".into(), vec![2])]),
            }),
            engine: engine.clone(),
            provider: Arc::new(SkipProvider(Mutex::new(Some(ready)))),
            events: Arc::new(FakeEvents::default()),
            source: gr_core::SubtitleSource::Ocr,
            capture_target: CaptureTarget::Primary,
            matching: MatchingMode::WholeText,
            suppress_last_subtitle_replay: false,
            session_id: SessionId::new(),
        },
    )
    .await
    .unwrap();

    let sink = sink.await.unwrap();
    let lifetime = Arc::new(());
    let reading = DetectedSubtitle {
        lines: vec!["First reply".into()],
        line_lifetimes: vec![lifetime],
        first_reading: true,
        ..detected("First reply")
    };

    session.skip().await.unwrap(); // Idle remains Listening.
    sink.emit(reading.clone());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), received.recv())
            .await
            .unwrap()
            .unwrap()
            .as_str(),
        "a"
    );
    session.skip().await.unwrap();
    assert_eq!(session.status(), SessionStatus::Listening);
    assert_eq!(engine.shutdowns.load(Ordering::Relaxed), 0);
    sink.emit(DetectedSubtitle {
        first_reading: false,
        ..reading
    });
    session.inject("Second reply".into()).unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), received.recv())
            .await
            .unwrap()
            .unwrap()
            .as_str(),
        "b",
        "skipped reading must not replay"
    );
    session.skip().await.unwrap();
    assert_eq!(engine.skips.load(Ordering::Relaxed), 3);
    assert!(received.try_recv().is_err());
    session.stop().await;
    assert_eq!(engine.shutdowns.load(Ordering::Relaxed), 1);
}
