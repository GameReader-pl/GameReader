use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use gr_core::{
    AudioClip, AudioEngine, CaptureTarget, DetectedSubtitle, DetectionSink, LoadedVoicePack,
    MatchingMode, Name, PlaybackInfo, SessionError, SessionEventSink, SessionId, SessionStatus,
    SubtitleEntry, SubtitleId, SubtitleProvider, SubtitlesFile, TtsEngine, Version, VoicePack,
    VoicePackId, VoicePackLoader,
};
use gr_session::{GameSession, SessionDeps};
use tokio::sync::mpsc::{self, UnboundedSender};

mod garbled_readings;
mod multiline_replay;
mod replay_suppression;
mod skip;
mod startup_failure;
mod truncated_entries;

// --- fakes ---------------------------------------------------------------

struct FakeLoadedPack {
    id: VoicePackId,
    subtitles: SubtitlesFile,
    clips: HashMap<String, Vec<u8>>,
}

#[async_trait]
impl LoadedVoicePack for FakeLoadedPack {
    fn voice_pack_id(&self) -> VoicePackId {
        self.id
    }
    fn subtitles(&self) -> &SubtitlesFile {
        &self.subtitles
    }
    async fn read_clip(&self, id: &SubtitleId) -> Result<Vec<u8>, SessionError> {
        self.clips
            .get(id.as_str())
            .cloned()
            .ok_or_else(|| SessionError::MissingClip(id.clone()))
    }
}

struct FakeLoader {
    subtitles: SubtitlesFile,
    clips: HashMap<String, Vec<u8>>,
}

#[async_trait]
impl VoicePackLoader for FakeLoader {
    async fn load(&self, pack: &VoicePack) -> Result<Arc<dyn LoadedVoicePack>, SessionError> {
        Ok(Arc::new(FakeLoadedPack {
            id: pack.id,
            subtitles: self.subtitles.clone(),
            clips: self.clips.clone(),
        }))
    }
}

struct FakeEngine {
    played: UnboundedSender<SubtitleId>,
}

#[async_trait]
impl AudioEngine for FakeEngine {
    async fn skip(&self) -> Result<(), SessionError> {
        Ok(())
    }
    async fn init(&self) -> Result<(), SessionError> {
        Ok(())
    }
    async fn play(&self, clip: AudioClip) -> Result<PlaybackInfo, SessionError> {
        let _ = self.played.send(clip.id);
        Ok(PlaybackInfo { speed: 1.0 })
    }
    async fn shutdown(&self) {}
}

#[derive(Default)]
struct FakeVolumeEngine {
    volumes: Mutex<Vec<u8>>,
}

#[async_trait]
impl AudioEngine for FakeVolumeEngine {
    async fn skip(&self) -> Result<(), SessionError> {
        Ok(())
    }
    async fn init(&self) -> Result<(), SessionError> {
        Ok(())
    }

    async fn play(&self, _clip: AudioClip) -> Result<PlaybackInfo, SessionError> {
        Ok(PlaybackInfo { speed: 1.0 })
    }

    async fn set_volume(&self, volume: u8) {
        self.volumes.lock().unwrap().push(volume);
    }

    async fn shutdown(&self) {}
}

/// Emits a preset list of detections, then returns.
struct FakeProvider {
    detections: Vec<DetectedSubtitle>,
}

#[async_trait]
impl SubtitleProvider for FakeProvider {
    async fn run(&self, sink: Arc<dyn DetectionSink>) -> Result<(), SessionError> {
        for detection in &self.detections {
            sink.emit(detection.clone());
        }
        Ok(())
    }
}

struct FailingProvider;

#[async_trait]
impl SubtitleProvider for FailingProvider {
    async fn run(&self, _sink: Arc<dyn DetectionSink>) -> Result<(), SessionError> {
        Err(SessionError::Unimplemented(gr_core::SubtitleSource::Ocr))
    }
}

/// A provider whose `run` never returns on its own and whose `stop` is the
/// default no-op — exercises `GameSession::stop`'s fallback abort path when
/// cooperative shutdown does not complete within `PROVIDER_STOP_TIMEOUT`.
struct HangingProvider;

#[async_trait]
impl SubtitleProvider for HangingProvider {
    async fn run(&self, _sink: Arc<dyn DetectionSink>) -> Result<(), SessionError> {
        std::future::pending().await
    }
}

/// Always fails to play, so `handle_outcome`'s `engine.play` error branch runs.
struct FailingPlayEngine;

#[async_trait]
impl AudioEngine for FailingPlayEngine {
    async fn skip(&self) -> Result<(), SessionError> {
        Ok(())
    }
    async fn init(&self) -> Result<(), SessionError> {
        Ok(())
    }
    async fn play(&self, _clip: AudioClip) -> Result<PlaybackInfo, SessionError> {
        Err(SessionError::Audio("device gone".to_owned()))
    }
    async fn shutdown(&self) {}
}

/// Records every `set_ducking` / `set_playback_speed` call.
#[derive(Default)]
struct FakeControlEngine {
    ducking: Mutex<Vec<(bool, u8)>>,
    speeds: Mutex<Vec<f32>>,
}

#[async_trait]
impl AudioEngine for FakeControlEngine {
    async fn skip(&self) -> Result<(), SessionError> {
        Ok(())
    }
    async fn init(&self) -> Result<(), SessionError> {
        Ok(())
    }
    async fn play(&self, _clip: AudioClip) -> Result<PlaybackInfo, SessionError> {
        Ok(PlaybackInfo { speed: 1.0 })
    }
    async fn set_ducking(&self, enabled: bool, mute_level: u8) {
        self.ducking.lock().unwrap().push((enabled, mute_level));
    }
    async fn set_playback_speed(&self, speed: f32) {
        self.speeds.lock().unwrap().push(speed);
    }
    async fn shutdown(&self) {}
}

#[derive(Default)]
struct FakeEvents {
    statuses: Mutex<Vec<SessionStatus>>,
    played: Mutex<Vec<String>>,
    errors: Mutex<Vec<String>>,
}

impl SessionEventSink for FakeEvents {
    fn status_changed(&self, status: SessionStatus) {
        self.statuses.lock().unwrap().push(status);
    }
    fn subtitle_detected(&self, _detected: DetectedSubtitle) {}
    fn clip_played(&self, _id: SubtitleId, text: String, _speed: f32, _e2e_ms: Option<f64>) {
        self.played.lock().unwrap().push(text);
    }
    fn provider_error(&self, message: String) {
        self.errors.lock().unwrap().push(message);
    }
}

// --- helpers -------------------------------------------------------------

fn entry(id: &str, text: &str) -> SubtitleEntry {
    SubtitleEntry {
        id: SubtitleId::new(id),
        text: text.to_owned(),
        texts: Default::default(),
    }
}

fn detected(text: &str) -> DetectedSubtitle {
    DetectedSubtitle::new(text.to_owned(), 1.0)
}

/// A detection carrying an OCR candidate-capture anchor, the provider's
/// emission handoff stamp, plus non-zero OCR-stage costs, so the pump runs its
/// end-to-end (`e2e_ms`) and queue (`pump_queue_ms`) timing paths and the
/// fields are proven to thread through `run_pump` unchanged rather than being
/// dropped. `DetectedSubtitle::new` leaves all of these at their zero/`None`
/// defaults, so they're set explicitly here.
fn detected_at(text: &str, captured_at: Instant) -> DetectedSubtitle {
    DetectedSubtitle {
        captured_at: Some(captured_at),
        emitted_at: Some(Instant::now()),
        capture_ms: 5.0,
        preprocess_ms: 2.0,
        detect_ms: 8.0,
        recognize_ms: 12.0,
        debounce_ms: 20.0,
        ..DetectedSubtitle::new(text.to_owned(), 1.0)
    }
}

fn sample_pack() -> VoicePack {
    VoicePack {
        id: VoicePackId::new(),
        manifest_id: *VoicePackId::new().as_uuid(),
        name: Name::new("Achilles"),
        version: Version::parse("1.0.0").unwrap(),
        author: "vux".to_owned(),
        tts_engine: TtsEngine::new("ElevenLabs"),
        zip_size_bytes: 0,
        checksum: "abc".to_owned(),
        file_path: "voice-packs/test.zip".to_owned(),
        settings: None,
        preset: None,
        plugin: None,
        cover_path: None,
        description: None,
        locale: None,
        tts_voice: None,
        requirements: vec![],
        subtitle_language: None,
    }
}

async fn poll_until<F: Fn() -> bool>(predicate: F) -> bool {
    for _ in 0..200 {
        if predicate() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    false
}

// --- tests ---------------------------------------------------------------

#[tokio::test]
async fn matched_detection_reads_and_plays_clip() {
    let (played_tx, mut played_rx) = mpsc::unbounded_channel();
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![
                entry("s1", "Hello there"),
                entry("s2", "Goodbye"),
            ]),
            clips: HashMap::from([("s1".to_owned(), b"audio1".to_vec())]),
        }),
        engine: Arc::new(FakeEngine { played: played_tx }),
        // first detection has no match, second matches "Hello there" (normalized)
        provider: Arc::new(FakeProvider {
            detections: vec![detected("nope"), detected("hello   there")],
        }),
        events: Arc::new(FakeEvents::default()),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();

    let played = tokio::time::timeout(Duration::from_secs(1), played_rx.recv())
        .await
        .expect("clip should be played")
        .unwrap();
    assert_eq!(played.as_str(), "s1");

    session.stop().await;
}

#[tokio::test]
async fn emits_status_sequence_then_stopped() {
    let events = Arc::new(FakeEvents::default());
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![]),
            clips: HashMap::new(),
        }),
        engine: Arc::new(FakeEngine {
            played: mpsc::unbounded_channel().0,
        }),
        provider: Arc::new(FakeProvider { detections: vec![] }),
        events: events.clone(),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();
    session.stop().await;

    let statuses = events.statuses.lock().unwrap().clone();
    assert_eq!(
        statuses,
        vec![
            SessionStatus::LoadingVoicePack,
            SessionStatus::InitializingAudio,
            SessionStatus::Listening,
            SessionStatus::Stopped,
        ]
    );
}

#[tokio::test]
async fn set_volume_forwards_to_audio_engine() {
    let engine = Arc::new(FakeVolumeEngine::default());
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![]),
            clips: HashMap::new(),
        }),
        engine: engine.clone(),
        provider: Arc::new(FakeProvider { detections: vec![] }),
        events: Arc::new(FakeEvents::default()),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();
    session.set_volume(175).await;
    assert_eq!(*engine.volumes.lock().unwrap(), vec![175]);
    session.stop().await;
}

#[tokio::test]
async fn inject_plays_matching_clip() {
    let (played_tx, mut played_rx) = mpsc::unbounded_channel();
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![entry("s9", "Inject me")]),
            clips: HashMap::from([("s9".to_owned(), b"x".to_vec())]),
        }),
        engine: Arc::new(FakeEngine { played: played_tx }),
        provider: Arc::new(FakeProvider { detections: vec![] }),
        events: Arc::new(FakeEvents::default()),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();
    session.inject("inject me".to_owned()).unwrap();

    let played = tokio::time::timeout(Duration::from_secs(1), played_rx.recv())
        .await
        .expect("injected clip should be played")
        .unwrap();
    assert_eq!(played.as_str(), "s9");

    session.stop().await;
}

#[tokio::test]
async fn ocr_detection_with_captured_at_plays_clip() {
    // A detection tagged with a real capture instant must flow through the
    // pump's timed end-to-end path (fuzzy → read_clip → play → e2e) and still
    // play its clip. This guards the `SystemTime`→`Instant`/`saturating_*`
    // arithmetic against panics and off-by-one regressions.
    let (played_tx, mut played_rx) = mpsc::unbounded_channel();
    let captured_at = Instant::now();
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![entry("s1", "Hello there")]),
            clips: HashMap::from([("s1".to_owned(), b"audio1".to_vec())]),
        }),
        engine: Arc::new(FakeEngine { played: played_tx }),
        provider: Arc::new(FakeProvider {
            detections: vec![detected_at("hello there", captured_at)],
        }),
        events: Arc::new(FakeEvents::default()),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();

    let played = tokio::time::timeout(Duration::from_secs(1), played_rx.recv())
        .await
        .expect("clip should be played")
        .unwrap();
    assert_eq!(played.as_str(), "s1");

    session.stop().await;
}

#[tokio::test]
async fn engine_play_failure_is_reported_but_not_fatal() {
    let events = Arc::new(FakeEvents::default());
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![entry("s1", "Hello there")]),
            clips: HashMap::from([("s1".to_owned(), b"audio1".to_vec())]),
        }),
        engine: Arc::new(FailingPlayEngine),
        provider: Arc::new(FakeProvider {
            detections: vec![detected("hello there")],
        }),
        events: events.clone(),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();

    // The clip matched but the engine refused to play it: no `clip_played`
    // event, and the session stays alive (no panic, no crash).
    let stayed_alive = poll_until(|| {
        events
            .statuses
            .lock()
            .unwrap()
            .contains(&SessionStatus::Listening)
    })
    .await;
    assert!(stayed_alive);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(events.played.lock().unwrap().is_empty());

    session.stop().await;
}

#[tokio::test]
async fn clip_read_failure_reports_provider_error() {
    let events = Arc::new(FakeEvents::default());
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![entry("s1", "Hello there")]),
            // No clip bytes registered for "s1" — `read_clip` returns
            // `SessionError::MissingClip`.
            clips: HashMap::new(),
        }),
        engine: Arc::new(FakeEngine {
            played: mpsc::unbounded_channel().0,
        }),
        provider: Arc::new(FakeProvider {
            detections: vec![detected("hello there")],
        }),
        events: events.clone(),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();

    let reported = poll_until(|| !events.errors.lock().unwrap().is_empty()).await;
    assert!(
        reported,
        "a clip read failure should report a provider error"
    );
    assert!(events.played.lock().unwrap().is_empty());

    session.stop().await;
}

#[tokio::test]
async fn set_ducking_and_playback_speed_forward_to_audio_engine() {
    let engine = Arc::new(FakeControlEngine::default());
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![]),
            clips: HashMap::new(),
        }),
        engine: engine.clone(),
        provider: Arc::new(FakeProvider { detections: vec![] }),
        events: Arc::new(FakeEvents::default()),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();
    session.set_ducking(true, 40).await;
    session.set_playback_speed(1.4).await;

    assert_eq!(*engine.ducking.lock().unwrap(), vec![(true, 40)]);
    assert_eq!(*engine.speeds.lock().unwrap(), vec![1.4]);

    session.stop().await;
}

#[tokio::test]
async fn a_replay_of_the_clip_just_played_does_not_play_again() {
    // Two readings of a region that never blanked: the first is a genuine
    // new line, the second is `first_reading: false` and resolves to the
    // same entry — the session-level replay-suppression path in
    // `handle_outcome`, not just the `RecentPlay` unit under test elsewhere.
    let (played_tx, mut played_rx) = mpsc::unbounded_channel();
    let first = DetectedSubtitle {
        first_reading: true,
        ..DetectedSubtitle::new("hello there".to_owned(), 1.0)
    };
    let reread = DetectedSubtitle {
        first_reading: false,
        ..DetectedSubtitle::new("hello there".to_owned(), 1.0)
    };
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![entry("s1", "Hello there")]),
            clips: HashMap::from([("s1".to_owned(), b"audio1".to_vec())]),
        }),
        engine: Arc::new(FakeEngine { played: played_tx }),
        provider: Arc::new(FakeProvider {
            detections: vec![first, reread],
        }),
        events: Arc::new(FakeEvents::default()),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();

    let played = drain_played(&mut played_rx).await;
    assert_eq!(played, ["s1"], "the re-reading must not play a second time");

    session.stop().await;
}

#[tokio::test]
async fn stop_aborts_the_producer_when_it_does_not_stop_cooperatively() {
    // `HangingProvider::run` never returns and its `stop` is the default
    // no-op, so `GameSession::stop` must fall through to aborting the
    // producer task after `PROVIDER_STOP_TIMEOUT` rather than hanging forever.
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![]),
            clips: HashMap::new(),
        }),
        engine: Arc::new(FakeEngine {
            played: mpsc::unbounded_channel().0,
        }),
        provider: Arc::new(HangingProvider),
        events: Arc::new(FakeEvents::default()),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();

    // `stop` must complete (not hang) even though the provider never yields
    // control on its own. Bound the wait well past `PROVIDER_STOP_TIMEOUT`
    // (2s) so a regression that removes the abort fallback fails loudly
    // instead of hanging the test suite.
    tokio::time::timeout(Duration::from_secs(5), session.stop())
        .await
        .expect("stop must abort the hung producer rather than hang forever");
}

#[test]
fn find_by_text_fuzzy_with_score_reports_score_and_rejects_below_threshold() {
    let file = SubtitlesFile::from_entries(vec![
        entry("s1", "Hello there general"),
        entry("s2", "Goodbye"),
    ]);

    let (score, hit) = file
        .find_by_text_fuzzy_with_score("hello there general", 0.85)
        .expect("exact match should resolve");
    assert_eq!(hit.id.as_str(), "s1");
    assert!((score - 1.0).abs() < f64::EPSILON, "exact match scores 1.0");

    assert!(
        file.find_by_text_fuzzy_with_score("completely unrelated words", 0.85)
            .is_none(),
        "below-threshold input must not match"
    );
}

#[tokio::test]
async fn provider_error_is_non_fatal() {
    let events = Arc::new(FakeEvents::default());
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![]),
            clips: HashMap::new(),
        }),
        engine: Arc::new(FakeEngine {
            played: mpsc::unbounded_channel().0,
        }),
        provider: Arc::new(FailingProvider),
        events: events.clone(),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();

    // Reached Listening despite the provider failing...
    assert!(events
        .statuses
        .lock()
        .unwrap()
        .contains(&SessionStatus::Listening));
    // ...and the failure was reported, not swallowed.
    let reported = poll_until(|| !events.errors.lock().unwrap().is_empty()).await;
    assert!(reported, "provider error should have been reported");

    session.stop().await;
}

#[tokio::test]
async fn typewriter_growth_plays_exactly_one_clip() {
    let events = Arc::new(FakeEvents::default());
    let (played_tx, mut played_rx) = mpsc::unbounded_channel();
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![entry("alpha", "Hello world alpha")]),
            clips: HashMap::from([("alpha".to_owned(), b"audio".to_vec())]),
        }),
        engine: Arc::new(FakeEngine { played: played_tx }),
        provider: Arc::new(FakeProvider { detections: vec![] }),
        events: events.clone(),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::Typewriter {
            capture_interval: Duration::from_millis(250),
        },
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();

    let growing = [
        "Hello wor",
        "Hello world",
        "Hello world alp",
        "Hello world alpha",
    ];
    for text in growing {
        session.inject(text.to_owned()).unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let played = tokio::time::timeout(Duration::from_secs(2), played_rx.recv())
        .await
        .expect("clip should fire once the prefix covers the entry")
        .unwrap();
    assert_eq!(played.as_str(), "alpha");

    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        events.played.lock().unwrap().len(),
        1,
        "exactly one clip should have played for the growing line"
    );

    session.stop().await;
}

#[tokio::test]
async fn typewriter_ambiguous_short_line_idle_finalize_plays() {
    let (played_tx, mut played_rx) = mpsc::unbounded_channel();
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![
                entry("alpha", "Hello world alpha"),
                entry("beta", "Hello world beta"),
                entry("short", "Tak."),
                entry("long", "Tak, mój panie."),
            ]),
            clips: HashMap::from([("short".to_owned(), b"audio".to_vec())]),
        }),
        engine: Arc::new(FakeEngine { played: played_tx }),
        provider: Arc::new(FakeProvider { detections: vec![] }),
        events: Arc::new(FakeEvents::default()),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::Typewriter {
            capture_interval: Duration::from_millis(250),
        },
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();

    session.inject("Tak.".to_owned()).unwrap();

    let played = tokio::time::timeout(Duration::from_secs(2), played_rx.recv())
        .await
        .expect("clip should play after the idle deadline finalizes the short line")
        .unwrap();
    assert_eq!(played.as_str(), "short");

    session.stop().await;
}

/// Regression: an exact short line that also starts longer entries
/// (`Hej, Jung!` / `Hej, Jung! Zobacz!`) used to wait a fixed 900 ms. At a
/// 250 ms capture tick it must finalize after ~1.5 ticks instead.
#[tokio::test]
async fn typewriter_idle_finalize_follows_capture_interval() {
    let (played_tx, mut played_rx) = mpsc::unbounded_channel();
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![
                entry("short", "Hej, Jung!"),
                entry("long", "Hej, Jung! Zobacz!"),
            ]),
            clips: HashMap::from([("short".to_owned(), b"audio".to_vec())]),
        }),
        engine: Arc::new(FakeEngine { played: played_tx }),
        provider: Arc::new(FakeProvider { detections: vec![] }),
        events: Arc::new(FakeEvents::default()),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::Typewriter {
            capture_interval: Duration::from_millis(250),
        },
        suppress_last_subtitle_replay: false,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();

    let injected_at = Instant::now();
    session.inject("Hej, Jung!".to_owned()).unwrap();
    let played = tokio::time::timeout(Duration::from_secs(2), played_rx.recv())
        .await
        .expect("the idle deadline finalizes the short line")
        .unwrap();
    let waited = injected_at.elapsed();
    assert_eq!(played.as_str(), "short");
    assert!(
        waited >= Duration::from_millis(375),
        "an ambiguous line must still wait for the idle window, waited {waited:?}"
    );
    assert!(
        waited < Duration::from_millis(850),
        "a 250 ms tick must not wait the legacy fixed 900 ms window, waited {waited:?}"
    );

    session.stop().await;
}

// --- multi-line detections -----------------------------------------------

/// A detection carrying the per-line breakdown an ROI with `multi_line`
/// enabled produces. `text` is always the join, exactly as the OCR provider
/// builds it, so the pump's whole-detection attempt is realistic.
fn detected_lines(lines: &[&str]) -> DetectedSubtitle {
    DetectedSubtitle {
        lines: lines.iter().map(|l| (*l).to_owned()).collect(),
        ..DetectedSubtitle::new(lines.join(" "), 1.0)
    }
}

/// Drains the played-clip channel until it stays quiet, so a test can assert
/// on *everything* that played — including that nothing extra did.
async fn drain_played(rx: &mut mpsc::UnboundedReceiver<SubtitleId>) -> Vec<String> {
    let mut ids = Vec::new();
    while let Ok(Some(id)) = tokio::time::timeout(Duration::from_millis(250), rx.recv()).await {
        ids.push(id.as_str().to_owned());
    }
    ids
}

/// Session wired to `subtitles`/`clips`, fed `detections`, returning the ids
/// of every clip that played. Existing regression tests exercise the historical
/// behaviour, so the new OCR replay guard is off unless a test opts in.
async fn play_all(
    entries: Vec<SubtitleEntry>,
    detections: Vec<DetectedSubtitle>,
    matching: MatchingMode,
) -> Vec<String> {
    play_all_with(
        entries,
        detections,
        matching,
        false,
        gr_core::SubtitleSource::Ocr,
    )
    .await
}

/// [`play_all`] with the persisted OCR replay-suppression preference.
async fn play_all_with_suppression(
    entries: Vec<SubtitleEntry>,
    detections: Vec<DetectedSubtitle>,
    matching: MatchingMode,
    suppress_last_subtitle_replay: bool,
) -> Vec<String> {
    play_all_with(
        entries,
        detections,
        matching,
        suppress_last_subtitle_replay,
        gr_core::SubtitleSource::Ocr,
    )
    .await
}

async fn play_all_with(
    entries: Vec<SubtitleEntry>,
    detections: Vec<DetectedSubtitle>,
    matching: MatchingMode,
    suppress_last_subtitle_replay: bool,
    source: gr_core::SubtitleSource,
) -> Vec<String> {
    let (played_tx, mut played_rx) = mpsc::unbounded_channel();
    let clips = entries
        .iter()
        .map(|e| (e.id.as_str().to_owned(), b"audio".to_vec()))
        .collect();
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(entries),
            clips,
        }),
        engine: Arc::new(FakeEngine { played: played_tx }),
        provider: Arc::new(FakeProvider { detections }),
        events: Arc::new(FakeEvents::default()),
        source,
        capture_target: CaptureTarget::Primary,
        matching,
        suppress_last_subtitle_replay,
        session_id: SessionId::new(),
    };
    let session = GameSession::start(sample_pack(), deps).await.unwrap();
    let played = drain_played(&mut played_rx).await;
    session.stop().await;
    played
}

#[tokio::test]
async fn two_line_detection_the_pack_knows_separately_plays_two_clips_in_order() {
    // The screenshot case: two speakers on screen at once. The join matches
    // nothing, so the pump must fall back to the pack-arbitrated split.
    let played = play_all(
        vec![
            entry("s1", "Proszę, no! Proszę, niech ktoś okaże hojność."),
            entry("s2", "Wszystko w porządku?"),
        ],
        vec![detected_lines(&[
            "Proszę, no! Proszę, niech ktoś okaże hojność.",
            "Wszystko w porządku?",
        ])],
        MatchingMode::WholeText,
    )
    .await;
    assert_eq!(played, ["s1", "s2"]);
}

#[tokio::test]
async fn two_line_detection_the_pack_knows_as_one_entry_plays_one_clip() {
    // Word-wrap regression guard: one pack entry spells both visual lines, so
    // the whole-detection match wins and the split never runs.
    let played = play_all(
        vec![
            entry(
                "s1",
                "Nie wiem, co się stało tamtej nocy, ale na pewno nie byłem tam sam.",
            ),
            entry("s2", "Nie wiem, co się stało tamtej nocy, ale"),
        ],
        vec![detected_lines(&[
            "Nie wiem, co się stało tamtej nocy, ale",
            "na pewno nie byłem tam sam.",
        ])],
        MatchingMode::WholeText,
    )
    .await;
    assert_eq!(played, ["s1"]);
}

#[tokio::test]
async fn segment_the_pack_does_not_know_is_skipped_without_blocking_the_others() {
    let played = play_all(
        vec![
            entry("s1", "Pierwsza kwestia mówcy."),
            entry("s3", "Trzecia kwestia mówcy."),
        ],
        vec![detected_lines(&[
            "Pierwsza kwestia mówcy.",
            "Napis interfejsu gry",
            "Trzecia kwestia mówcy.",
        ])],
        MatchingMode::WholeText,
    )
    .await;
    assert_eq!(played, ["s1", "s3"]);
}

#[tokio::test]
async fn a_multi_line_detection_matching_nothing_plays_nothing() {
    let played = play_all(
        vec![entry("s1", "Zupełnie co innego.")],
        vec![detected_lines(&["Pierwsza linia", "Druga linia"])],
        MatchingMode::WholeText,
    )
    .await;
    assert!(played.is_empty());
}

#[tokio::test]
async fn single_line_detection_path_is_unchanged() {
    // One line means no breakdown to fall back on — the plain matcher route.
    let played = play_all(
        vec![entry("s1", "Wszystko w porządku?")],
        vec![detected_lines(&["Wszystko w porządku?"])],
        MatchingMode::WholeText,
    )
    .await;
    assert_eq!(played, ["s1"]);
}

#[tokio::test]
async fn a_detection_without_lines_never_takes_the_segmenting_path() {
    // HOOK and dev-injection detections carry no breakdown. Their joined text
    // must be matched whole, never split, even when the pack happens to hold
    // the pieces separately.
    let played = play_all(
        vec![entry("s1", "Pierwsza."), entry("s2", "Druga.")],
        vec![detected("Pierwsza. Druga.")],
        MatchingMode::WholeText,
    )
    .await;
    assert!(played.is_empty());
}
