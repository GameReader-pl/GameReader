use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gr_core::{
    build_matcher, resolve_speaker_strip, segment_lines, segment_lines_starts_with, AudioClip,
    AudioEngine, CaptureTarget, DetectedSubtitle, DetectionSink, LoadedVoicePack, MatchOutcome,
    MatchResult, MatchingMode, PlaybackInfo, SessionError, SessionEventSink, SessionId,
    SessionStatus, SubtitleProvider, SubtitleSource, SubtitlesFile, VoicePack, VoicePackId,
    VoicePackLoader,
};
use tokio::sync::mpsc::{self, Receiver, Sender};
use tokio::task::JoinHandle;
use tracing::Instrument;

/// How long `stop` waits for a cooperatively-shutdown provider to exit before
/// falling back to aborting the producer task.
const PROVIDER_STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// Bound on the detection channel between the provider (producer) and the pump.
/// The pipeline must be bounded so a detection burst — or a pump that briefly
/// stalls on a zip read — cannot grow memory without limit. A stale subtitle is
/// worthless once newer ones arrive, so on a full channel we **drop** the
/// detection rather than block the provider (see [`ChannelDetectionSink::emit`]).
const DETECTION_CHANNEL_CAP: usize = 32;

/// Session-level tally of OCR/HOOK detections resolved against the voice pack.
/// Logged on `stop` so the operator can see how many emitted subtitles failed
/// the pack fuzzy-match (a drop that happens *after* the provider emitted),
/// plus the aggregated post-OCR pump costs.
///
/// All timing fields store **nanoseconds** in an `AtomicU64` — chosen up front
/// so peaks can use lock-free `fetch_max` and a u64 ns counter cannot overflow
/// within any realistic session (~584 years). `stop` converts each back to
/// milliseconds the same way (`ns as f64 / 1e6`).
#[derive(Debug, Default)]
struct PumpStats {
    matched: AtomicU64,
    unmatched: AtomicU64,
    /// Detections recognized as a later page of the entry already playing —
    /// deliberately *not* played. A high count next to a low `matched` is the
    /// signature of a game that word-wraps long subtitles across pages.
    continuations: AtomicU64,
    /// Multi-line detections the pack did not recognise whole and that were
    /// split into per-utterance segments. A count near zero on an ROI with
    /// `multi_line` enabled means the region's lines are reaching the pack
    /// joined — i.e. the tracker is coalescing more than it should.
    segmented: AtomicU64,
    /// Σ `find_by_text_fuzzy` cost (OCR scan path only; 0 for HOOK/cache-hit).
    fuzzy_ns_sum: AtomicU64,
    /// Σ `LoadedVoicePack::read_clip` cost for played clips.
    clip_read_ns_sum: AtomicU64,
    /// Σ `AudioEngine::play` accept cost for played clips.
    engine_play_ns_sum: AtomicU64,
    /// Σ end-to-end candidate→playback latency (OCR path): the capture of the
    /// frame that first recognized the emitted candidate, through audio-start.
    e2e_ns_sum: AtomicU64,
    /// Peak single-frame fuzzy-scan cost.
    peak_fuzzy_ns: AtomicU64,
    /// Peak single-frame end-to-end latency.
    peak_e2e_ns: AtomicU64,
    /// Detections that resolved to the entry just played and were therefore not
    /// played again — the repeat readings the provider forwards on purpose so
    /// the pack can rule on them. Expect a few per subtitle; a count near zero
    /// on an OCR session means the provider's gates are still deciding.
    replays_suppressed: AtomicU64,
    /// New occurrences suppressed because their resolved pack entry was part of
    /// the most recent spoken group (the menu/pause replay guard). Separate
    /// from `replays_suppressed`, which covers reads of a still-live lifetime.
    returning_replays_suppressed: AtomicU64,
}

/// Minimum normalized similarity (0.0–1.0) a fuzzy-mode detection must reach
/// against a pack entry to be treated as a match. Used by both OCR (which
/// carries recognition noise) and HOOK packs that opt into the
/// `PackHookOverrides::match_strategy = wholetext` mode. 0.85 tolerates a
/// handful of misread glyphs on a typical subtitle line while still rejecting
/// unrelated text.
const MATCH_SIMILARITY: f64 = 0.85;

mod partial_progress;
mod recent_play;
mod spoken_group;
use recent_play::RecentPlay;
use spoken_group::{SpokenGroup, SpokenGroupTxn};

/// The concrete adapters a session runs on, assembled by the composition root and
/// injected into [`GameSession::start`]. The session depends only on these ports.
pub struct SessionDeps {
    pub loader: Arc<dyn VoicePackLoader>,
    pub engine: Arc<dyn AudioEngine>,
    pub provider: Arc<dyn SubtitleProvider>,
    pub events: Arc<dyn SessionEventSink>,
    pub source: SubtitleSource,
    /// Capture target for OCR sessions. Defaults to `Primary` when omitted
    /// (the composition root constructs `SessionDeps` with the explicit
    /// value from the Sesja page picker). Provider implementations that
    /// don't care (HOOK, dev-injection paths) ignore the value.
    pub capture_target: CaptureTarget,
    /// Subtitle-matching mode resolved for this session by the composition
    /// root from `(source, layered pack settings)` — see
    /// `gr-tauri::commands::session::resolve_matching_mode`. `Exact` is
    /// HOOK's historical hardwired default; OCR uses `WholeText` or
    /// `Typewriter`. A HOOK pack may opt into `WholeText` via
    /// `PackHookOverrides::match_strategy`.
    pub matching: MatchingMode,
    /// Persisted `SystemSettings::suppress_last_subtitle_replay`, read once by
    /// the composition root at session start. When true, an OCR detection that
    /// resolves to an entry in the most recent spoken group after the line
    /// disappeared is not played again. HOOK sessions ignore it: their event
    /// stream does not report disappearance.
    pub suppress_last_subtitle_replay: bool,
    /// Unique id for this run, minted by the composition root. Used as the
    /// `session_id` field on the session span so the per-session log writer
    /// in `gr-logging` can route every event emitted inside the session to
    /// the right JSONL file. Also forwarded to the UI via `SessionEventSink`
    /// so a freshly-built webview can re-hydrate the session log viewer.
    pub session_id: SessionId,
}

impl fmt::Debug for SessionDeps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionDeps").finish_non_exhaustive()
    }
}

/// A running game session — the mediator between the subtitle provider and the audio
/// engine (the two never know about each other).
///
/// `start` loads the pack, initializes the engine, then spawns a **producer** task (the
/// provider, pushing detections into a channel) and a **pump** task (match detected text
/// → read clip → play). `stop` aborts both tasks and shuts the engine down. It drops this
/// session's `Arc` clone of the pack, but the process-wide `ZipVoicePackLoader` cache also
/// holds one, so the zip handle is only closed once that cache is cleared (the Tauri
/// `stop_session` command does this) or the entry is LRU-evicted.
pub struct GameSession {
    session_id: SessionId,
    status: SessionStatus,
    voice_pack_id: VoicePackId,
    voice_pack_name: String,
    source: SubtitleSource,
    engine: Arc<dyn AudioEngine>,
    events: Arc<dyn SessionEventSink>,
    /// Kept so `stop` can cooperatively shut the provider down (fire its
    /// shutdown signal) before aborting the producer task as a fallback.
    provider: Arc<dyn SubtitleProvider>,
    producer: JoinHandle<()>,
    pump: JoinHandle<()>,
    pump_stats: Arc<PumpStats>,
    inject_tx: Sender<DetectedSubtitle>,
    // This session's `Arc` clone of the pack, kept alive for the session's
    // lifetime. Dropped when the session drops; the archive handle closes only
    // once the loader cache's clone is also released (see the type doc).
    _pack: Arc<dyn LoadedVoicePack>,
}

impl fmt::Debug for GameSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GameSession").finish_non_exhaustive()
    }
}

impl GameSession {
    /// Runs the ordered pipeline and returns the live session. Emits a [`SessionStatus`]
    /// at each step so the UI can show progress.
    #[tracing::instrument(
        skip_all,
        err,
        fields(voice_pack_id = %voice_pack.id, name = %voice_pack.name.as_str(), session_id = %deps.session_id)
    )]
    pub async fn start(voice_pack: VoicePack, deps: SessionDeps) -> Result<Self, SessionError> {
        let SessionDeps {
            loader,
            engine,
            provider,
            events,
            source,
            capture_target,
            matching,
            suppress_last_subtitle_replay,
            session_id,
        } = deps;

        let mut session = Self {
            session_id,
            status: SessionStatus::Idle,
            voice_pack_id: voice_pack.id,
            voice_pack_name: voice_pack.name.as_str().to_owned(),
            source,
            engine: Arc::clone(&engine),
            events: Arc::clone(&events),
            provider: Arc::clone(&provider),
            producer: tokio::spawn(async {}),
            pump: tokio::spawn(async {}),
            pump_stats: Arc::new(PumpStats::default()),
            inject_tx: mpsc::channel::<DetectedSubtitle>(DETECTION_CHANNEL_CAP).0,
            // The loader returns a shared `Arc` (it may be a cached instance).
            _pack: loader.load(&voice_pack).await?,
        };

        session.set_status(SessionStatus::LoadingVoicePack);
        let pack = Arc::clone(&session._pack);

        session.set_status(SessionStatus::InitializingAudio);
        let initialization = async {
            session.engine.init().await?;
            // Hand the resolved capture target to the provider before spawning
            // the producer. Hook providers ignore the value.
            provider.prepare(&capture_target).await
        }
        .await;
        if let Err(error) = initialization {
            tracing::warn!(%error, "session initialization failed; shutting down audio");
            session.engine.shutdown().await;
            session.set_status(SessionStatus::Stopped);
            return Err(error);
        }

        let (tx, rx) = mpsc::channel::<DetectedSubtitle>(DETECTION_CHANNEL_CAP);
        session.inject_tx = tx.clone();
        let detection_sink: Arc<dyn DetectionSink> =
            Arc::new(ChannelDetectionSink { tx: tx.clone() });

        let session_span = tracing::info_span!(
            "session",
            session_id = %session_id,
            voice_pack_id = %voice_pack.id,
            source = ?source,
        );

        session.pump = tokio::spawn(
            run_pump(
                rx,
                Arc::clone(&pack),
                Arc::clone(&session.engine),
                Arc::clone(&session.events),
                source,
                matching,
                suppress_last_subtitle_replay,
                Arc::clone(&session.pump_stats),
            )
            .instrument(session_span.clone()),
        );
        session.producer = tokio::spawn(
            run_producer(
                Arc::clone(&provider),
                detection_sink,
                Arc::clone(&session.events),
            )
            .instrument(session_span),
        );

        session.set_status(SessionStatus::Listening);

        Ok(session)
    }

    fn set_status(&mut self, status: SessionStatus) {
        tracing::info!(status = ?status, "session status changed");
        self.status = status.clone();
        self.events.status_changed(status);
    }

    #[must_use]
    pub fn status(&self) -> SessionStatus {
        self.status.clone()
    }

    #[must_use]
    pub fn session_id(&self) -> SessionId {
        self.session_id
    }

    #[must_use]
    pub fn voice_pack_id(&self) -> VoicePackId {
        self.voice_pack_id
    }

    #[must_use]
    pub fn voice_pack_name(&self) -> &str {
        &self.voice_pack_name
    }

    #[must_use]
    pub fn source(&self) -> SubtitleSource {
        self.source
    }

    /// Interrupts the current audio clip without resetting matching or stopping capture.
    pub async fn skip(&self) -> Result<(), SessionError> {
        self.engine.skip().await
    }

    pub async fn set_volume(&self, volume: u8) {
        self.engine.set_volume(volume).await;
    }

    /// Applies a ducking settings change to the running session. `audio_ducking` and
    /// `mute_level` are never pack-overridable (see `gr_core::effective_sound`), so the
    /// caller's global values can be forwarded without re-running the pack merge.
    pub async fn set_ducking(&self, enabled: bool, mute_level: u8) {
        self.engine.set_ducking(enabled, mute_level).await;
    }

    /// Applies a base-playback-speed change to the running session. Speed *is*
    /// pack-overridable (see `gr_core::effective_sound`), so callers must pass the
    /// effective value, not the raw global one.
    pub async fn set_playback_speed(&self, speed: f32) {
        self.engine.set_playback_speed(speed).await;
    }

    /// Injects a subtitle as if a provider had detected it. Used for development/testing
    /// while the real OCR/HOOK providers are stubs.
    pub fn inject(&self, text: String) -> Result<(), SessionError> {
        // `try_send` on the bounded channel: a closed channel means the session
        // is not running; a full channel means the pump is backlogged, which for
        // a dev-injection is the same "can't accept it right now" signal.
        self.inject_tx
            .try_send(DetectedSubtitle::new(text, 1.0))
            .map_err(|_| SessionError::NotRunning)
    }

    /// Stops the session: cooperatively shuts the provider down, then aborts the
    /// tasks, shuts down the engine, and drops this session's pack `Arc`.
    #[tracing::instrument(skip_all)]
    pub async fn stop(mut self) {
        // Cooperative shutdown first: OCR fires its watch signal so its capture/
        // preprocess/inference tasks exit and `run` (the producer) returns on its
        // own. HOOK uses the no-op default and falls through to the abort below.
        self.provider.stop().await;
        if tokio::time::timeout(PROVIDER_STOP_TIMEOUT, &mut self.producer)
            .await
            .is_err()
        {
            tracing::warn!("provider did not stop within timeout; aborting producer");
            self.producer.abort();
            let _ = (&mut self.producer).await;
        }

        self.pump.abort();
        let _ = (&mut self.pump).await;
        self.engine.shutdown().await;

        let matched = self.pump_stats.matched.load(Ordering::Relaxed);
        let unmatched = self.pump_stats.unmatched.load(Ordering::Relaxed);
        let continuations = self.pump_stats.continuations.load(Ordering::Relaxed);
        let segmented = self.pump_stats.segmented.load(Ordering::Relaxed);
        let replays_suppressed = self.pump_stats.replays_suppressed.load(Ordering::Relaxed);
        let returning_replays_suppressed = self
            .pump_stats
            .returning_replays_suppressed
            .load(Ordering::Relaxed);
        let ns_to_ms = |ns: u64| gr_core::round2(ns as f64 / 1_000_000.0);
        tracing::info!(
            matched,
            unmatched,
            continuations,
            segmented,
            replays_suppressed,
            returning_replays_suppressed,
            fuzzy_ms_sum = ns_to_ms(self.pump_stats.fuzzy_ns_sum.load(Ordering::Relaxed)),
            clip_read_ms_sum = ns_to_ms(self.pump_stats.clip_read_ns_sum.load(Ordering::Relaxed)),
            engine_play_ms_sum =
                ns_to_ms(self.pump_stats.engine_play_ns_sum.load(Ordering::Relaxed)),
            e2e_ms_sum = ns_to_ms(self.pump_stats.e2e_ns_sum.load(Ordering::Relaxed)),
            peak_fuzzy_ms = ns_to_ms(self.pump_stats.peak_fuzzy_ns.load(Ordering::Relaxed)),
            peak_e2e_ms = ns_to_ms(self.pump_stats.peak_e2e_ns.load(Ordering::Relaxed)),
            "session pack-match summary"
        );

        tracing::info!(status = ?SessionStatus::Stopped, "session status changed");
        self.events.status_changed(SessionStatus::Stopped);
        self.events.session_ended(self.session_id);
        // `_pack` (this session's Arc clone) is dropped here; the archive handle
        // closes only once the loader cache's clone is also released too.
        tracing::info!("session stopped");
    }
}

#[derive(Debug)]
struct ChannelDetectionSink {
    tx: Sender<DetectedSubtitle>,
}

impl DetectionSink for ChannelDetectionSink {
    fn emit(&self, detected: DetectedSubtitle) {
        // Non-blocking send so a provider (which may emit on a hot capture thread)
        // never stalls on a backlogged pump. `Closed` means the session is
        // stopping; `Full` means the pump can't keep up, and the correct choice
        // for live subtitles is to drop this one rather than queue a growing
        // backlog of stale lines.
        match self.tx.try_send(detected) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                tracing::trace!("detection channel full; dropping stale detection");
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {}
        }
    }
}

#[tracing::instrument(skip_all)]
async fn run_producer(
    provider: Arc<dyn SubtitleProvider>,
    sink: Arc<dyn DetectionSink>,
    events: Arc<dyn SessionEventSink>,
) {
    // A provider failing (e.g. unimplemented) is non-fatal: report it but keep the
    // session alive so the pump (and dev injection) still work.
    if let Err(e) = provider.run(sink).await {
        tracing::warn!(error = %e, "subtitle provider exited");
        events.provider_error(e.to_string());
    }
}

#[allow(clippy::too_many_arguments)]
#[tracing::instrument(skip_all)]
async fn run_pump(
    mut rx: Receiver<DetectedSubtitle>,
    pack: Arc<dyn LoadedVoicePack>,
    engine: Arc<dyn AudioEngine>,
    events: Arc<dyn SessionEventSink>,
    source: SubtitleSource,
    matching: MatchingMode,
    suppress_last_subtitle_replay: bool,
    stats: Arc<PumpStats>,
) {
    let subtitles = pack.subtitles();
    let mut matcher = build_matcher(matching, MATCH_SIMILARITY);
    // One line per session: the typewriter idle window follows the capture
    // interval, so a latency report needs the resolved mode next to it.
    tracing::debug!(?matching, ?matcher, "subtitle matcher built");
    let mut recent = RecentPlay::default();
    // HOOK events do not report disappearance, so the persisted preference is
    // deliberately scoped to OCR here — the same place the session source is
    // resolved for the provider.
    let mut spoken =
        SpokenGroup::new(suppress_last_subtitle_replay && source == SubtitleSource::Ocr);

    loop {
        // Both paths only differ in whether a deadline can pre-empt the receive;
        // the detection itself is handled once, below, so every per-detection
        // step is wired in a single place.
        let detected = if let Some(deadline) = matcher.poll_deadline() {
            tokio::select! {
                biased;
                detection = rx.recv() => {
                    let Some(detected) = detection else { break };
                    detected
                }
                _ = tokio::time::sleep_until(deadline.into()) => {
                    let recv_at = Instant::now();
                    if let Some((result, meta)) = matcher.on_deadline(subtitles, recv_at) {
                        // A deadline-fired match is an OCR match like any
                        // other: it must consult the same spoken-group
                        // snapshot, not bypass the replay guard.
                        let mut group = spoken.begin();
                        handle_outcome(
                            DetectedSubtitle::from(meta),
                            recv_at,
                            result,
                            &pack,
                            &engine,
                            &events,
                            source,
                            &stats,
                            &mut recent,
                            &mut group,
                        )
                        .await;
                        spoken.commit(group);
                    }
                    continue;
                }
            }
        } else {
            let Some(detected) = rx.recv().await else {
                break;
            };
            detected
        };

        // The pump's receive instant: the queue metric ends here, before the
        // speaker-strip resolution. It doubles as the matcher's `now`.
        let recv_at = Instant::now();
        let detected = resolve_detection(detected, subtitles);
        log_detection(&detected, &events);
        // One snapshot per detection: every segment resolved from a multi-line
        // breakdown is compared against the group as it was *before* this
        // frame, so new entries from a mixed group cannot suppress each other.
        let mut group = spoken.begin();
        // Tracked lines have independent playback histories. A joined prefix
        // match would attach the first speaker's id to every line and overwrite
        // those histories as the text grows.
        if matching == MatchingMode::StartsWith && !detected.line_lifetimes.is_empty() {
            play_segments(
                detected,
                recv_at,
                MatchResult {
                    outcome: MatchOutcome::NoMatch,
                    fuzzy_ms: 0.0,
                    fuzzy_score: 0.0,
                },
                subtitles,
                &pack,
                &engine,
                &events,
                source,
                &stats,
                &mut recent,
                &mut group,
                true,
            )
            .await;
            spoken.commit(group);
            continue;
        }
        let result = matcher.on_text(subtitles, &detected, recv_at);
        // A detection carrying a per-line breakdown that the pack does not
        // recognise as a whole is the multi-speaker case: ask the pack to split
        // it. Everything else — including every source that carries no
        // breakdown — takes the historical single-outcome path.
        if detected.lines.len() > 1 && result.outcome == MatchOutcome::NoMatch {
            play_segments(
                detected,
                recv_at,
                result,
                subtitles,
                &pack,
                &engine,
                &events,
                source,
                &stats,
                &mut recent,
                &mut group,
                false,
            )
            .await;
        } else {
            handle_outcome(
                detected,
                recv_at,
                result,
                &pack,
                &engine,
                &events,
                source,
                &stats,
                &mut recent,
                &mut group,
            )
            .await;
        }
        spoken.commit(group);
    }
}

/// Splits a detection into pack utterances and plays each. Tracked StartsWith
/// detections enter directly; other modes enter after the whole-text miss.
///
/// This is the second half of the multi-line design: the OCR tracker decides
/// which lines are new, and the pack — the only authority on what the game can
/// actually say — decides whether contiguous lines are one utterance or
/// several. Nothing here is game- or language-specific.
///
/// Each resolved segment is handed to [`handle_outcome`] so clip read, play,
/// stats, events, and the per-emit perf log all stay in one place. The scan
/// cost is attributed to the first segment: the whole-detection attempt plus
/// the one segmentation pass is what it cost to get here, and no further pack
/// scan runs for the segments after it.
#[allow(clippy::too_many_arguments)]
async fn play_segments(
    detected: DetectedSubtitle,
    recv_at: Instant,
    mut whole: MatchResult,
    subtitles: &SubtitlesFile,
    pack: &Arc<dyn LoadedVoicePack>,
    engine: &Arc<dyn AudioEngine>,
    events: &Arc<dyn SessionEventSink>,
    source: SubtitleSource,
    stats: &Arc<PumpStats>,
    recent: &mut RecentPlay,
    group: &mut SpokenGroupTxn,
    partial: bool,
) {
    let lines: Vec<&str> = detected.lines.iter().map(String::as_str).collect();
    let segment_start = Instant::now();
    let hits = if partial {
        segment_lines_starts_with(subtitles, &lines, MATCH_SIMILARITY)
    } else {
        segment_lines(subtitles, &lines, MATCH_SIMILARITY)
    };
    let segment_ms = segment_start.elapsed().as_secs_f64() * 1000.0;

    if hits.is_empty() {
        // Neither the whole detection nor any run of it is in the pack. That is
        // a plain miss; report it as one so `unmatched` stays truthful.
        whole.fuzzy_ms += segment_ms;
        handle_outcome(
            detected, recv_at, whole, pack, engine, events, source, stats, recent, group,
        )
        .await;
        return;
    }

    stats.segmented.fetch_add(1, Ordering::Relaxed);
    let played: usize = hits.iter().map(|h| h.range.len()).sum();
    // TRACE per the level policy: fires per-segmented detection, which is
    // a high-volume path on multi-line ROIs.
    tracing::trace!(
        roi = ?detected.roi_name,
        lines = lines.len(),
        segments = hits.len(),
        skipped = lines.len() - played,
        segment_ms = gr_core::round2(segment_ms),
        "multi-line detection segmented"
    );

    let mut scan_ms = whole.fuzzy_ms + segment_ms;
    for hit in hits {
        let segment = DetectedSubtitle {
            text: lines[hit.range.clone()].join(" "),
            line_lifetimes: detected
                .line_lifetimes
                .get(hit.range.clone())
                .unwrap_or_default()
                .to_vec(),
            // The breakdown has served its purpose; a segment is a single
            // utterance and must never be split again.
            lines: Vec::new(),
            ..detected.clone()
        };
        let progress_start = Instant::now();
        let claimed = partial
            .then(|| recent.claimed_by_playing(&segment, &hit, recv_at))
            .flatten();
        let outcome = if let Some(id) = claimed {
            MatchOutcome::Continuation { id }
        } else if partial && recent.continues_partial(&segment, &hit, recv_at) {
            MatchOutcome::Continuation { id: hit.id }
        } else {
            MatchOutcome::Match {
                id: hit.id,
                text: hit.text,
            }
        };
        let result = MatchResult {
            outcome,
            fuzzy_ms: std::mem::take(&mut scan_ms)
                + progress_start.elapsed().as_secs_f64() * 1000.0,
            fuzzy_score: hit.score,
        };
        handle_outcome(
            segment, recv_at, result, pack, engine, events, source, stats, recent, group,
        )
        .await;
    }
}

/// Settles the OCR provider's speaker-prefix strip against the pack.
///
/// The provider strips `Name:`-style prefixes from a heuristic alone, because
/// the pack is out of reach there. It cannot tell a real speaker label from a
/// short opening clause, and getting it wrong loses the subtitle entirely. Here
/// the pack is available, so both readings are offered to it and the one it
/// recognises wins. See [`resolve_speaker_strip`] for why this has to run
/// before the matcher rather than as a retry after it.
fn resolve_detection(
    mut detected: DetectedSubtitle,
    subtitles: &SubtitlesFile,
) -> DetectedSubtitle {
    let Some(unstripped) = detected.text_unstripped.take() else {
        return detected;
    };
    let restore = resolve_speaker_strip(&detected.text, &unstripped, subtitles, MATCH_SIMILARITY)
        != detected.text;
    if restore {
        // The pack recognised the un-stripped reading, so the "speaker name"
        // was really part of the line. Logged because it means the upstream
        // heuristic misfired, which is worth seeing when tuning a preset.
        // TRACE per the level policy: rare but per-detection when it fires.
        tracing::trace!(
            stripped = %detected.text,
            restored = %unstripped,
            "speaker-prefix strip overruled by the pack"
        );
        detected.text = unstripped;
    }
    detected
}

fn log_detection(detected: &DetectedSubtitle, events: &Arc<dyn SessionEventSink>) {
    // Per-detection TRACE — fires on every OCR/HOOK frame, so it's TRACE
    // per the project level policy (very fine-grained internal flow).
    // Hidden by default in shipped logs; visible only in dev builds with
    // developer_mode on. The session log file still captures it (no
    // level filter on `SessionLayer`) and the UI can opt in via the
    // DEBUG toggle in the log viewer.
    let text_len = detected.text.len();
    let confidence = gr_core::round2(f64::from(detected.confidence));
    tracing::trace!(
        text_len,
        confidence,
        roi = ?detected.roi_name,
        first_reading = detected.first_reading,
        lines = ?detected.lines,
        tracked_lines = detected.line_lifetimes.len(),
        "subtitle received"
    );
    events.subtitle_detected(detected.clone());
}

/// Time the detection spent in the session's bounded detection channel, from
/// the provider's emit to the pump's receive.
///
/// This is the only "queue" in the pipeline the session owns. It deliberately
/// starts at `emitted_at`, not at `captured_at`: OCR compute and the provider's
/// debounce wait happen *before* the detection is emitted, and `e2e_ms` already
/// covers them from the candidate's first-recognition anchor. Subtracting the
/// capture anchor here (the historical definition) made the queue overlap those
/// costs and grow with the debounce window. HOOK/dev-injection detections carry
/// no provider timestamps, so the metric stays `0.0` (not applicable) for them.
fn detection_queue_ms(detected: &DetectedSubtitle, recv_at: Instant) -> f64 {
    match (detected.captured_at, detected.emitted_at) {
        (Some(_), Some(emitted_at)) => {
            recv_at.saturating_duration_since(emitted_at).as_secs_f64() * 1000.0
        }
        _ => 0.0,
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_outcome(
    detected: DetectedSubtitle,
    recv_at: Instant,
    result: MatchResult,
    pack: &Arc<dyn LoadedVoicePack>,
    engine: &Arc<dyn AudioEngine>,
    events: &Arc<dyn SessionEventSink>,
    source: SubtitleSource,
    stats: &Arc<PumpStats>,
    recent: &mut RecentPlay,
    group: &mut SpokenGroupTxn,
) {
    let MatchResult {
        outcome,
        fuzzy_ms,
        fuzzy_score,
    } = result;
    let text_len = detected.text.len();

    let fuzzy_ns = (fuzzy_ms * 1_000_000.0) as u64;
    stats.fuzzy_ns_sum.fetch_add(fuzzy_ns, Ordering::Relaxed);
    stats.peak_fuzzy_ns.fetch_max(fuzzy_ns, Ordering::Relaxed);

    match outcome {
        MatchOutcome::Pending => {
            tracing::trace!(
                text_len,
                fuzzy_ms = gr_core::round2(fuzzy_ms),
                fuzzy_score = gr_core::round2(fuzzy_score),
                "typewriter pending"
            );
        }
        MatchOutcome::Continuation { id } => {
            stats.continuations.fetch_add(1, Ordering::Relaxed);
            // A later page may still be part of the on-screen group that is
            // already being spoken. Retaining it costs nothing when the group
            // does not advance.
            group.keep_companion(&id);
            // Not a miss and not a play: this text belongs to the clip already
            // running. Per-detection → TRACE so shipped-session logs stay
            // free of one-line-per-page noise.
            tracing::trace!(
                text_len,
                subtitle_id = ?id,
                detected = %detected.text,
                fuzzy_score = gr_core::round2(fuzzy_score),
                "continuation of playing subtitle"
            );
        }
        MatchOutcome::NoMatch => {
            stats.unmatched.fetch_add(1, Ordering::Relaxed);
            // Log the actual detected text (not just its length) so the operator
            // can compare it against the pack when diagnosing missed subtitles.
            // TRACE per the level policy: per-detection noise that would
            // otherwise dominate shipped-session log volume.
            tracing::trace!(text_len, detected = %detected.text, "subtitle not in pack");
        }
        MatchOutcome::Match { id, text } => {
            stats.matched.fetch_add(1, Ordering::Relaxed);
            // The provider forwards every changed reading of a region rather
            // than guessing which ones are the same utterance. The pack has now
            // turned this one into a concrete entry, so the guess is no longer
            // needed: resolving to the clip already recorded for these tracked
            // lines means they were simply read again.
            if recent.is_replay(&detected, &id) {
                // A newly split fragment inherits the resolved utterance even
                // though this re-reading must not restart its audio.
                recent.remember_lines(&detected, &id);
                group.keep_companion(&id);
                stats.replays_suppressed.fetch_add(1, Ordering::Relaxed);
                tracing::trace!(
                    subtitle_id = ?id,
                    detected = %detected.text,
                    fuzzy_score = gr_core::round2(fuzzy_score),
                    "re-reading of an already played subtitle"
                );
                return;
            }
            // The lifetime/last-clip check above only covers a line that never
            // left the screen. This is the supplemental OCR guard: the entry
            // belongs to the most recent spoken group and is being resolved
            // again after a new occurrence. Remember the line as well, so the
            // line lifetime keeps suppressing it after a mixed group advances.
            if group.suppresses(&id) {
                recent.remember_lines(&detected, &id);
                group.keep_companion(&id);
                stats
                    .returning_replays_suppressed
                    .fetch_add(1, Ordering::Relaxed);
                tracing::trace!(
                    subtitle_id = ?id,
                    detected = %detected.text,
                    fuzzy_score = gr_core::round2(fuzzy_score),
                    "returning subtitle not replayed"
                );
                return;
            }
            recent.record(&detected, id.clone());
            // The detection *and* what it resolved to. Without both sides the
            // only mis-match evidence in a session log is the audio the user
            // heard, which is why this bug class was invisible for so long.
            // TRACE per the level policy: per-detection noise that would
            // otherwise dominate shipped-session log volume; the user-facing
            // one-line-per-clip log is the DEBUG `clip played` event emitted
            // after `engine.play` succeeds below.
            tracing::trace!(
                subtitle_id = ?id,
                detected = %detected.text,
                matched = %text,
                fuzzy_score = gr_core::round2(fuzzy_score),
                "subtitle matched"
            );
            // `pump_queue_ms` is the provider→pump handoff only: time spent in
            // the session's detection channel after the provider emitted. It
            // deliberately excludes OCR compute and debounce, which are already
            // inside the `captured_at`→`emitted_at` span, so the queue metric
            // cannot double-count them. HOOK/dev-injection carry neither
            // timestamp and keep the field at `0.0` (not applicable).
            let pump_queue_ms = detection_queue_ms(&detected, recv_at);

            let clip_start = Instant::now();
            match pack.read_clip(&id).await {
                Ok(bytes) => {
                    let clip_read_ms = clip_start.elapsed().as_secs_f64() * 1000.0;
                    let clip = AudioClip {
                        id: id.clone(),
                        bytes,
                    };
                    let play_start = Instant::now();
                    match engine.play(clip).await {
                        Err(e) => {
                            tracing::warn!(subtitle_id = ?id, error = %e, "play failed");
                        }
                        Ok(PlaybackInfo { speed }) => {
                            // `play` resolves before the sink drains, but it is the
                            // cleanest available "audio started" anchor (see Decision 1).
                            // `captured_at` is the candidate's first recognition tick,
                            // so this includes its OCR compute and debounce wait.
                            let playback_started_at = Instant::now();
                            let engine_play_ms = play_start.elapsed().as_secs_f64() * 1000.0;
                            let e2e_ms = detected.captured_at.map(|t| {
                                playback_started_at
                                    .saturating_duration_since(t)
                                    .as_secs_f64()
                                    * 1000.0
                            });

                            let e2e_ns = (e2e_ms.unwrap_or_default() * 1_000_000.0) as u64;
                            stats
                                .clip_read_ns_sum
                                .fetch_add((clip_read_ms * 1_000_000.0) as u64, Ordering::Relaxed);
                            stats.engine_play_ns_sum.fetch_add(
                                (engine_play_ms * 1_000_000.0) as u64,
                                Ordering::Relaxed,
                            );
                            stats.e2e_ns_sum.fetch_add(e2e_ns, Ordering::Relaxed);
                            stats.peak_e2e_ns.fetch_max(e2e_ns, Ordering::Relaxed);

                            // The one end-to-end perf log: fires only here, on an
                            // actual detect+play, never per capture tick. `source` is
                            // logged so a HOOK line's all-zero OCR-stage/`e2e_ms`
                            // fields (no capture timestamp, no OCR stages) are
                            // self-explanatory. `total_compute_ms` is every measured
                            // stage summed; `debounce_ms` starts where the OCR stages
                            // end, so the remaining gap between
                            // `total_compute_ms + debounce_ms` and `e2e_ms` is the
                            // provider→pump queue and scheduling, never an overlap.
                            let total_compute_ms = detected.capture_ms
                                + detected.preprocess_ms
                                + detected.detect_ms
                                + detected.recognize_ms
                                + fuzzy_ms
                                + clip_read_ms
                                + engine_play_ms;
                            tracing::debug!(
                                source = ?source,
                                roi = ?detected.roi_name,
                                capture_ms = gr_core::round2(detected.capture_ms),
                                preprocess_ms = gr_core::round2(detected.preprocess_ms),
                                detect_ms = gr_core::round2(detected.detect_ms),
                                recognize_ms = gr_core::round2(detected.recognize_ms),
                                debounce_ms = gr_core::round2(detected.debounce_ms),
                                fuzzy_ms = gr_core::round2(fuzzy_ms),
                                fuzzy_score = gr_core::round2(fuzzy_score),
                                clip_read_ms = gr_core::round2(clip_read_ms),
                                engine_play_ms = gr_core::round2(engine_play_ms),
                                pump_queue_ms = gr_core::round2(pump_queue_ms),
                                total_compute_ms = gr_core::round2(total_compute_ms),
                                e2e_ms = gr_core::round2(e2e_ms.unwrap_or_default()),
                                "session pump perf"
                            );

                            // Only an engine-accepted clip advances the most
                            // recent spoken group; read failures and rejected
                            // playback leave it intact.
                            group.accept(&id);
                            events.clip_played(id, text, speed, e2e_ms);
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!(subtitle_id = ?id, error = %e, "clip read failed");
                    events.provider_error(e.to_string());
                }
            }
        }
    }
}

#[cfg(test)]
mod pump_metrics_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Mutex;

    use gr_core::{
        CaptureTargetInfo, Name, OcrSettings, Preset, RoiGeometry, RoiPreset, RoiRect, RoiSpec,
        SubtitleEntry, SubtitleId, TtsEngine, Version, VoicePackId,
    };
    use gr_ocr::{
        MockDetector, MockRecognizer, OcrProviderDeps, OcrResult, OcrSubtitleProvider,
        OcrSubtitleProviderAdapter, RecognizedText, ScreenCapture, TextRecognizer,
    };
    use image::{DynamicImage, Rgba, RgbaImage};
    use parking_lot::Mutex as PlMutex;
    use tokio::sync::{broadcast, RwLock};

    struct SingleClipPack {
        subtitles: SubtitlesFile,
    }

    #[async_trait::async_trait]
    impl LoadedVoicePack for SingleClipPack {
        fn voice_pack_id(&self) -> VoicePackId {
            VoicePackId::new()
        }

        fn subtitles(&self) -> &SubtitlesFile {
            &self.subtitles
        }

        async fn read_clip(&self, _id: &SubtitleId) -> Result<Vec<u8>, SessionError> {
            Ok(vec![1, 2, 3])
        }
    }

    struct SingleClipLoader {
        subtitles: SubtitlesFile,
    }

    #[async_trait::async_trait]
    impl VoicePackLoader for SingleClipLoader {
        async fn load(&self, _pack: &VoicePack) -> Result<Arc<dyn LoadedVoicePack>, SessionError> {
            Ok(Arc::new(SingleClipPack {
                subtitles: self.subtitles.clone(),
            }))
        }
    }

    struct FakeEngine;

    #[async_trait::async_trait]
    impl AudioEngine for FakeEngine {
        async fn init(&self) -> Result<(), SessionError> {
            Ok(())
        }

        async fn play(&self, _clip: AudioClip) -> Result<PlaybackInfo, SessionError> {
            Ok(PlaybackInfo { speed: 1.0 })
        }

        async fn skip(&self) -> Result<(), SessionError> {
            Ok(())
        }

        async fn shutdown(&self) {}
    }

    /// Records the pump's received detection (with its provider timing) and
    /// records the latency delivered with the playback event.
    struct RecordingEvents {
        detections: Mutex<Vec<(DetectedSubtitle, Instant)>>,
        played: mpsc::UnboundedSender<Option<f64>>,
    }

    impl SessionEventSink for RecordingEvents {
        fn status_changed(&self, _status: SessionStatus) {}
        fn subtitle_detected(&self, detected: DetectedSubtitle) {
            self.detections
                .lock()
                .expect("test mutex")
                .push((detected, Instant::now()));
        }
        fn clip_played(&self, _id: SubtitleId, _text: String, _speed: f32, e2e_ms: Option<f64>) {
            let _ = self.played.send(e2e_ms);
        }
        fn provider_error(&self, _message: String) {}
    }

    /// The production OCR provider's capture seam: a fixed strip every tick.
    /// The mock detector returns its own text-like crop, so two consecutive
    /// ticks match the crop-signature gate and B arrives as `Unchanged`.
    #[derive(Debug)]
    struct StripCapture;

    impl ScreenCapture for StripCapture {
        fn target_info(
            &self,
            target: &CaptureTarget,
        ) -> Result<CaptureTargetInfo, gr_ocr::OcrError> {
            Ok(CaptureTargetInfo {
                target: target.clone(),
                width: 64,
                height: 16,
            })
        }

        fn capture_full_target(
            &self,
            _info: &CaptureTargetInfo,
        ) -> Result<DynamicImage, gr_ocr::OcrError> {
            unreachable!("the test only uses batched ROI capture")
        }

        fn capture_target_regions(
            &self,
            _info: &CaptureTargetInfo,
            specs: &[RoiSpec],
        ) -> Result<Vec<DynamicImage>, gr_ocr::OcrError> {
            Ok((0..specs.len())
                .map(|_| {
                    DynamicImage::ImageRgba8(RgbaImage::from_pixel(64, 16, Rgba([20, 20, 20, 255])))
                })
                .collect())
        }
    }

    /// Counts actual recognition passes, so the test proves B skipped OCR
    /// (the `Unchanged` payload) rather than merely producing the same text.
    #[derive(Debug)]
    struct CountingRecognizer {
        inner: MockRecognizer,
        calls: Arc<AtomicUsize>,
    }

    impl TextRecognizer for CountingRecognizer {
        fn recognize(&self, crops: &[&DynamicImage]) -> OcrResult<Vec<RecognizedText>> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.inner.recognize(crops)
        }

        fn is_loaded(&self) -> bool {
            self.inner.is_loaded()
        }
    }

    fn entry(id: &str, text: &str) -> SubtitleEntry {
        SubtitleEntry {
            id: SubtitleId::new(id),
            text: text.to_owned(),
            texts: Default::default(),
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

    fn stage_sum(detected: &DetectedSubtitle) -> f64 {
        detected.capture_ms + detected.preprocess_ms + detected.detect_ms + detected.recognize_ms
    }

    fn elapsed_ms(start: Instant, end: Instant) -> f64 {
        end.saturating_duration_since(start).as_secs_f64() * 1000.0
    }

    /// The required emission→playback regression: production OCR recognizes A,
    /// an actual `Unchanged` B emits the candidate, and the real `GameSession`
    /// pump plays it. `e2e_ms` must cover A→playback, including the disjoint
    /// post-recognition `debounce_ms` **and** A's OCR stage costs. The queue is
    /// measured only from the provider→pump handoff.
    #[tokio::test]
    async fn production_ocr_a_to_unchanged_b_playback_covers_disjoint_debounce_and_stages() {
        let recognition_calls = Arc::new(AtomicUsize::new(0));
        let settings = OcrSettings {
            capture_interval: 100,
            stable_frames: 1,
            adaptive_capture: false,
            hold_skip_detection: false,
            min_text_length: 1,
            confidence_threshold: 0.5,
            ..OcrSettings::default()
        };
        let (status_tx, _) = broadcast::channel(4);
        let provider = Arc::new(OcrSubtitleProvider::new(OcrProviderDeps {
            capture: Arc::new(StripCapture),
            detector: Arc::new(PlMutex::new(Some(Box::new(MockDetector::with_crop_count(
                1,
            ))))),
            recognizer: Arc::new(PlMutex::new(Some(Box::new(CountingRecognizer {
                inner: MockRecognizer::new(vec![RecognizedText {
                    text: "hello there".to_owned(),
                    confidence: 0.9,
                }]),
                calls: Arc::clone(&recognition_calls),
            })))),
            settings: Arc::new(RwLock::new(settings)),
            status_tx,
        }));
        provider
            .activate(Preset {
                rois: vec![RoiPreset {
                    name: "dialog".to_owned(),
                    rect: RoiRect {
                        x: 0.0,
                        y: 0.0,
                        width: 1.0,
                        height: 1.0,
                    },
                    geometry: RoiGeometry::Stretch,
                    preprocessing: Vec::new(),
                    signal_detection: None,
                    center_line_filter: None,
                    line_appearance: None,
                    strip_speaker_prefix: false,
                    multi_line: None,
                    speaker_label: None,
                }],
            })
            .await;

        let (played_tx, mut played_rx) = mpsc::unbounded_channel();
        let recording = Arc::new(RecordingEvents {
            detections: Mutex::new(Vec::new()),
            played: played_tx,
        });
        let events: Arc<dyn SessionEventSink> = recording.clone();
        let deps = SessionDeps {
            loader: Arc::new(SingleClipLoader {
                subtitles: SubtitlesFile::from_entries(vec![entry("s1", "hello there")]),
            }),
            engine: Arc::new(FakeEngine),
            provider: Arc::new(OcrSubtitleProviderAdapter::new(provider)),
            events: Arc::clone(&events),
            source: SubtitleSource::Ocr,
            capture_target: CaptureTarget::Primary,
            matching: MatchingMode::WholeText,
            suppress_last_subtitle_replay: false,
            session_id: SessionId::new(),
        };
        let session = GameSession::start(sample_pack(), deps)
            .await
            .expect("session starts");

        let reported_e2e_ms = tokio::time::timeout(Duration::from_secs(5), played_rx.recv())
            .await
            .expect("production OCR clip should play")
            .expect("event sink alive")
            .expect("OCR clip should have measured latency");

        let (detected, pump_seen_at) = {
            let guard = recording.detections.lock().expect("test mutex");
            guard
                .last()
                .cloned()
                .expect("one detection reached the pump")
        };
        let e2e_ms = session.pump_stats.e2e_ns_sum.load(Ordering::Relaxed) as f64 / 1_000_000.0;
        assert!((reported_e2e_ms - e2e_ms).abs() < 0.000_002);
        let captured_at = detected.captured_at.expect("OCR capture anchor");
        let emitted_at = detected.emitted_at.expect("OCR emission stamp");
        let stages = stage_sum(&detected);
        let provider_span_ms = elapsed_ms(captured_at, emitted_at);
        let queue_proxy_ms = elapsed_ms(emitted_at, pump_seen_at);

        assert_eq!(detected.text, "hello there");
        assert!(detected.first_reading);
        assert_eq!(
            recognition_calls.load(Ordering::Relaxed),
            1,
            "B must arrive as `Unchanged` and skip recognition"
        );
        assert!(
            detected.debounce_ms >= 50.0,
            "the A→unchanged-B capture interval must be a real stabilization wait, got {}ms",
            detected.debounce_ms
        );
        assert!(
            stages > 0.0,
            "the emitted candidate must carry A's measured OCR stages"
        );
        assert!(
            provider_span_ms + 0.5 >= detected.debounce_ms + stages,
            "provider span {provider_span_ms}ms must cover debounce {}ms + A stages {stages}ms",
            detected.debounce_ms
        );
        assert!(
            e2e_ms + 0.5 >= detected.debounce_ms + stages,
            "e2e {e2e_ms}ms must cover debounce {}ms + A stages {stages}ms",
            detected.debounce_ms
        );
        assert!(
            e2e_ms + 0.5 >= provider_span_ms,
            "e2e {e2e_ms}ms must cover the complete provider span {provider_span_ms}ms"
        );
        assert!(
            queue_proxy_ms < detected.debounce_ms,
            "the pump queue ({queue_proxy_ms}ms) must be the provider→pump handoff only, \
             not the OCR/debounce interval ({}ms)",
            detected.debounce_ms
        );

        session.stop().await;
    }

    #[test]
    fn detection_queue_starts_at_the_emission_handoff_not_the_capture_anchor() {
        let now = Instant::now();
        let detected = DetectedSubtitle {
            captured_at: Some(now - Duration::from_millis(120)),
            emitted_at: Some(now - Duration::from_millis(5)),
            capture_ms: 4.0,
            preprocess_ms: 2.0,
            detect_ms: 8.0,
            recognize_ms: 12.0,
            debounce_ms: 89.0,
            ..DetectedSubtitle::new("hello there".to_owned(), 1.0)
        };
        let queue_ms = detection_queue_ms(&detected, now);
        assert!(
            (4.0..10.0).contains(&queue_ms),
            "queue must start at `emitted_at`, not the capture anchor: {queue_ms}"
        );
    }

    #[tokio::test]
    async fn hook_detections_keep_queue_and_e2e_not_applicable() {
        let detected = DetectedSubtitle::new("hello there".to_owned(), 1.0);
        assert_eq!(detection_queue_ms(&detected, Instant::now()), 0.0);

        let pack: Arc<dyn LoadedVoicePack> = Arc::new(SingleClipPack {
            subtitles: SubtitlesFile::from_entries(vec![]),
        });
        let engine: Arc<dyn AudioEngine> = Arc::new(FakeEngine);
        let (played, mut playback) = mpsc::unbounded_channel();
        let events: Arc<dyn SessionEventSink> = Arc::new(RecordingEvents {
            detections: Mutex::new(Vec::new()),
            played,
        });
        let stats = Arc::new(PumpStats::default());
        let mut group = SpokenGroup::new(false).begin();
        handle_outcome(
            detected,
            Instant::now(),
            MatchResult {
                outcome: MatchOutcome::Match {
                    id: SubtitleId::new("s1"),
                    text: "hello there".to_owned(),
                },
                fuzzy_ms: 0.0,
                fuzzy_score: 1.0,
            },
            &pack,
            &engine,
            &events,
            SubtitleSource::Hook,
            &stats,
            &mut RecentPlay::default(),
            &mut group,
        )
        .await;

        assert_eq!(stats.e2e_ns_sum.load(Ordering::Relaxed), 0);
        assert_eq!(stats.peak_e2e_ns.load(Ordering::Relaxed), 0);
        assert_eq!(playback.try_recv().expect("played event"), None);
    }
}
