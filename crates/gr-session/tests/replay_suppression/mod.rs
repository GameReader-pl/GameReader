//! Supplemental OCR replay suppression after a subtitle disappears.
//!
//! These tests drive the real `GameSession` pump with a fake provider and audio
//! engine. Each case pins one sentence of the persisted
//! `SystemSettings::suppress_last_subtitle_replay` contract:
//!
//! - only the most recent spoken group stays quiet after a new occurrence;
//! - a different pack entry still plays and advances the group;
//! - a mixed separate-speakers group suppresses its returning companions while
//!   allowing a new reply;
//! - absence, an unmatched reading and failed playback never clear the group;
//! - a new session starts with no memory;
//! - switching the preference off restores the historical behaviour;
//! - HOOK is untouched because its events do not report disappearance.

use async_trait::async_trait;

use super::*;

const A: &str = "Wszystko w porządku?";
const B: &str = "Tak, tylko mnie uderzył.";
const C: &str = "Hej, co to za gość się na nas gapi?";
const D: &str = "Nie wiem, co się stało.";

fn entries() -> Vec<SubtitleEntry> {
    vec![entry("a", A), entry("b", B), entry("c", C), entry("d", D)]
}

/// A first reading: the visual line disappeared and came back, or is new.
fn appears(text: &str) -> DetectedSubtitle {
    DetectedSubtitle {
        first_reading: true,
        ..DetectedSubtitle::new(text.to_owned(), 1.0)
    }
}

fn tracked(lines: &[&str], lifetimes: &[Arc<()>], first_reading: bool) -> DetectedSubtitle {
    DetectedSubtitle {
        line_lifetimes: lifetimes.to_vec(),
        first_reading,
        ..detected_lines(lines)
    }
}

#[tokio::test]
async fn reappearing_last_subtitle_is_not_replayed() {
    let played = play_all_with_suppression(
        vec![entry("a", A)],
        vec![appears(A), appears(A)],
        MatchingMode::WholeText,
        true,
    )
    .await;
    assert_eq!(played, ["a"]);
}

#[tokio::test]
async fn off_preserves_the_historical_repeat() {
    let played = play_all_with_suppression(
        vec![entry("a", A)],
        vec![appears(A), appears(A)],
        MatchingMode::WholeText,
        false,
    )
    .await;
    assert_eq!(played, ["a", "a"]);
}

#[tokio::test]
async fn a_genuinely_new_line_still_plays() {
    let played = play_all_with_suppression(
        vec![entry("a", A), entry("b", B)],
        vec![appears(A), appears(B)],
        MatchingMode::WholeText,
        true,
    )
    .await;
    assert_eq!(played, ["a", "b"]);
}

#[tokio::test]
async fn a_return_after_the_group_advanced_plays_again() {
    let played = play_all_with_suppression(
        vec![entry("a", A), entry("b", B)],
        vec![appears(A), appears(B), appears(A)],
        MatchingMode::WholeText,
        true,
    )
    .await;
    assert_eq!(
        played,
        ["a", "b", "a"],
        "only the most recently spoken entry is suppressed; history advanced to b"
    );
}

#[tokio::test]
async fn identical_greetings_in_one_detection_both_play_with_the_guard_on() {
    // The group is snapshotted before the detection, so two fresh segments of
    // the same pack entry in one frame do not suppress each other.
    let played = play_all_with_suppression(
        vec![entry("hello", "cześć!")],
        vec![detected_lines(&["cześć!", "cześć!"])],
        MatchingMode::WholeText,
        true,
    )
    .await;
    assert_eq!(played, ["hello", "hello"]);
}

#[tokio::test]
async fn a_fuzzy_equivalent_of_the_last_entry_is_suppressed() {
    // One OCR glyph drifted, so the second reading is not text-identical but
    // still resolves to the same pack entry through the existing 0.85 matcher.
    let played = play_all_with_suppression(
        vec![entry("a", A)],
        vec![appears(A), appears("Wszystko w porzadku?")],
        MatchingMode::WholeText,
        true,
    )
    .await;
    assert_eq!(played, ["a"]);
}

#[tokio::test]
async fn mixed_speakers_only_suppress_returning_companions() {
    let played = play_all_with_suppression(
        entries(),
        vec![
            detected_lines(&[A, B]),
            detected_lines(&[A]),
            detected_lines(&[A, B]),
            // A returning companion plus a genuinely new speaker line.
            detected_lines(&[A, C]),
            // The retained companion stays quiet on its own...
            detected_lines(&[A]),
            detected_lines(&[C]),
            // ...until a different line is accepted and replaces the group.
            detected_lines(&[D]),
            detected_lines(&[A]),
        ],
        MatchingMode::WholeText,
        true,
    )
    .await;
    assert_eq!(played, ["a", "b", "c", "d", "a"]);
}

#[tokio::test]
async fn a_suppressed_returning_lifetime_stays_suppressed_after_the_group_advances() {
    // Step 2 suppresses a new occurrence of `a` and must remember that visual
    // line. Step 3 advances the group to `d`; step 4 re-reads the still-visible
    // `a` line with `first_reading: false`. Only the remembered lifetime can
    // keep it quiet now that `a` is no longer the most recent spoken entry.
    let a1 = Arc::new(());
    let a2 = Arc::new(());
    let d = Arc::new(());
    let played = play_all_with_suppression(
        vec![entry("a", A), entry("d", D)],
        vec![
            tracked(&[A], std::slice::from_ref(&a1), true),
            tracked(&[A], std::slice::from_ref(&a2), true),
            tracked(&[D], std::slice::from_ref(&d), true),
            tracked(&[A], std::slice::from_ref(&a2), false),
        ],
        MatchingMode::WholeText,
        true,
    )
    .await;
    assert_eq!(played, ["a", "d"]);
}

#[tokio::test]
async fn an_unmatched_reading_does_not_clear_the_group() {
    let played = play_all_with_suppression(
        vec![entry("a", A)],
        vec![
            appears(A),
            appears("zupełnie obcy tekst, którego nie ma w paczce"),
            appears(A),
        ],
        MatchingMode::WholeText,
        true,
    )
    .await;
    assert_eq!(played, ["a"]);
}

struct FailingPlaybackEngine {
    played: UnboundedSender<SubtitleId>,
    fail_id: &'static str,
}

#[async_trait]
impl AudioEngine for FailingPlaybackEngine {
    async fn skip(&self) -> Result<(), SessionError> {
        Ok(())
    }
    async fn init(&self) -> Result<(), SessionError> {
        Ok(())
    }
    async fn play(&self, clip: AudioClip) -> Result<PlaybackInfo, SessionError> {
        if clip.id.as_str() == self.fail_id {
            return Err(SessionError::Audio("device gone".to_owned()));
        }
        let _ = self.played.send(clip.id);
        Ok(PlaybackInfo { speed: 1.0 })
    }
    async fn shutdown(&self) {}
}

#[tokio::test]
async fn failed_playback_does_not_advance_the_group() {
    // `b` resolves and is attempted, but the engine rejects it. The group must
    // stay on `a`, so the returning `a` remains quiet.
    let (played_tx, mut played_rx) = mpsc::unbounded_channel();
    let entries = vec![entry("a", A), entry("b", B)];
    let clips = entries
        .iter()
        .map(|e| (e.id.as_str().to_owned(), b"audio".to_vec()))
        .collect();
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(entries),
            clips,
        }),
        engine: Arc::new(FailingPlaybackEngine {
            played: played_tx,
            fail_id: "b",
        }),
        provider: Arc::new(FakeProvider {
            detections: vec![appears(A), appears(B), appears(A)],
        }),
        events: Arc::new(FakeEvents::default()),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::WholeText,
        suppress_last_subtitle_replay: true,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();
    let played = drain_played(&mut played_rx).await;
    session.stop().await;
    assert_eq!(played, ["a"]);
}

#[tokio::test]
async fn a_new_session_starts_with_an_empty_group() {
    let pack_entries = vec![entry("a", A)];
    let clips: HashMap<String, Vec<u8>> = pack_entries
        .iter()
        .map(|e| (e.id.as_str().to_owned(), b"audio".to_vec()))
        .collect();
    let (played_tx, mut played_rx) = mpsc::unbounded_channel();
    let mut played = Vec::new();

    for _ in 0..2 {
        let deps = SessionDeps {
            loader: Arc::new(FakeLoader {
                subtitles: SubtitlesFile::from_entries(pack_entries.clone()),
                clips: clips.clone(),
            }),
            engine: Arc::new(FakeEngine {
                played: played_tx.clone(),
            }),
            provider: Arc::new(FakeProvider {
                detections: vec![appears(A)],
            }),
            events: Arc::new(FakeEvents::default()),
            source: gr_core::SubtitleSource::Ocr,
            capture_target: CaptureTarget::Primary,
            matching: MatchingMode::WholeText,
            suppress_last_subtitle_replay: true,
            session_id: SessionId::new(),
        };
        let session = GameSession::start(sample_pack(), deps).await.unwrap();
        played.extend(drain_played(&mut played_rx).await);
        session.stop().await;
    }

    assert_eq!(
        played,
        ["a", "a"],
        "a restart resets the most recent spoken group"
    );
}

#[tokio::test]
async fn hook_repeats_are_not_suppressed() {
    // HOOK never reports disappearance, so the OCR-only guard must not engage
    // even though the persisted preference is on.
    let played = play_all_with(
        vec![entry("a", A)],
        vec![appears(A), appears(A)],
        MatchingMode::Exact,
        true,
        gr_core::SubtitleSource::Hook,
    )
    .await;
    assert_eq!(played, ["a", "a"]);
}

#[tokio::test]
async fn deferred_typewriter_match_consults_the_group_guard() {
    // "Tak." is below the typewriter's minimum needle length, so both the first
    // occurrence and the reappearance are resolved by the idle deadline — i.e.
    // through `Matcher::on_deadline`, not the ordinary `on_text` path. The first
    // must play; the reappearance must be suppressed by the same group snapshot.
    let (played_tx, mut played_rx) = mpsc::unbounded_channel();
    let deps = SessionDeps {
        loader: Arc::new(FakeLoader {
            subtitles: SubtitlesFile::from_entries(vec![
                entry("short", "Tak."),
                entry("long", "Tak, mój panie."),
            ]),
            clips: HashMap::from([
                ("short".to_owned(), b"audio".to_vec()),
                ("long".to_owned(), b"audio".to_vec()),
            ]),
        }),
        engine: Arc::new(FakeEngine { played: played_tx }),
        provider: Arc::new(FakeProvider { detections: vec![] }),
        events: Arc::new(FakeEvents::default()),
        source: gr_core::SubtitleSource::Ocr,
        capture_target: CaptureTarget::Primary,
        matching: MatchingMode::Typewriter {
            capture_interval: Duration::from_millis(250),
        },
        suppress_last_subtitle_replay: true,
        session_id: SessionId::new(),
    };

    let session = GameSession::start(sample_pack(), deps).await.unwrap();

    session.inject("Tak.".to_owned()).unwrap();
    let first = tokio::time::timeout(Duration::from_secs(2), played_rx.recv())
        .await
        .expect("the first deadline-finalized line plays")
        .unwrap();
    assert_eq!(first.as_str(), "short");

    // `TypewriterMatcher` keeps same-line repeats pending for four seconds after
    // a fire. Wait it out so the reappearance starts a fresh candidate and the
    // deadline path runs again.
    tokio::time::sleep(Duration::from_millis(4_100)).await;
    session.inject("Tak.".to_owned()).unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(2), played_rx.recv())
            .await
            .is_err(),
        "the deadline-resolved reappearance must not restart its clip"
    );

    session.stop().await;
}
