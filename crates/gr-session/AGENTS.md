# AGENTS.md

`gr-session` — the live game-session mediator. Owns the producer/pump task pair that wires a `SubtitleProvider` to an `AudioEngine`, and emits `SessionStatus` events to a `SessionEventSink`. Depends on `gr-core` only; the session is generic over the ports defined there so it has no platform, I/O, or Tauri coupling.

## File layout

`src/lib.rs` is a module map only. Logic is split by concern:

- `src/game_session.rs` — `SessionDeps`, `GameSession`, plus the private `ChannelDetectionSink`, `run_producer`, and `run_pump` task bodies. Splits further when this file grows past ~150 lines.
- `src/game_session/spoken_group.rs` — the most-recent spoken group used by the OCR replay guard. `SpokenGroup::begin` snapshots the group for one detection, `SpokenGroupTxn::suppresses` checks each resolved segment against that snapshot, `accept` records only an engine-accepted clip, and `commit` advances only when something was accepted. Matching companions from a mixed group are retained; absence, an unmatched reading, a failed clip read, and rejected playback never clear the group.

## Ports consumed

`SessionDeps` is the composition root's contract — every field is `Arc<dyn …>` so the session has no concrete adapter imports:

- `loader: Arc<dyn VoicePackLoader>` — used once at `start` to materialize the `LoadedVoicePack`.
- `engine: Arc<dyn AudioEngine>` — `init` / `shutdown` are called by the session, `play` by the pump task, and `GameSession::set_volume` forwards live volume changes through the port without coupling the session to the concrete audio worker.
- `provider: Arc<dyn SubtitleProvider>` — `run` is invoked by the producer task; implementations that return `SessionError::Unimplemented(_)` or `SessionError::ProviderError { .. }` are treated as non-fatal (the session stays alive so `dev_emit_subtitle` still works). `prepare(&CaptureTarget)` is called once between audio init and producer spawn so providers can pin session-level context (Phase E — `OcrSubtitleProviderAdapter::prepare` resolves and stores the capture target; HOOK providers use the default no-op).
- `events: Arc<dyn SessionEventSink>` — receives `SessionStatus` transitions and any error reports. The composition root also uses this to emit `SessionStarted { session_id, log_path }` before the session is spawned (so the UI can resolve the log file even before the first status event arrives) and `SessionEnded { session_id }` from `GameSession::stop`.
- `capture_target: CaptureTarget` (Phase E) — defaults to `Primary`. Forwarded to `provider.prepare(...)` for OCR sessions; HOOK sessions ignore it.
- `matching: gr_core::MatchingMode` — session-resolved matching mode (`Exact`, `WholeText`, `StartsWith`, or `Typewriter`). The composition root resolves `(source, layered pack settings)` → `MatchingMode` and hands the result to the session — see `gr-tauri::commands::session::resolve_matching_mode`; there is no global opt-out gate. For OCR it derives from the merged `OcrSettings.match_strategy` (`WholeText` default) via `MatchingMode::for_ocr`, and `Typewriter` carries the merged `capture_interval` so the matcher's idle-finalize window follows the capture tick; for HOOK it defaults to `Exact` unless the layered `PackHookOverrides::match_strategy` opts into `WholeText`/`StartsWith`. `MatchingMode` is plain Rust — it only crosses the `gr-tauri → gr-session` boundary.
- Pack entry indices refer to original subtitle order across all matching modes. The length-sorted search rows stay internal to `gr-core`. Use `texts: Default::default()` for single-language subtitle fixtures.
- `suppress_last_subtitle_replay: bool` — the persisted `SystemSettings::suppress_last_subtitle_replay`, read once at session start. The pump combines it with `source == SubtitleSource::Ocr` and keeps a session-local `SpokenGroup`; HOOK sessions never engage it because their event stream has no disappearance signal. See "Playback history for simultaneous speakers" below for the exact group semantics.
- `session_id: gr_core::SessionId` — minted by the composition root at `start_session` time. Used as the `session_id` field on the session span (`tracing::info_span!("session", session_id = %id, …)`) so the per-session log writer in `gr-logging` can route every event emitted inside the session to the correct JSONL file. Also forwarded to the UI through `SessionEventSink` so a freshly-built webview can re-hydrate the structured log viewer via `read_session_log`.

The session is the only place where these ports meet; `gr-library`, `gr-audio`, `gr-ocr`, `gr-hook` never see each other.

## Voice pack selection

`GameSession::start(voice_pack, deps)` takes an already-resolved `VoicePack`. The voice-pack-for-preset resolution lives in `gr-tauri::commands::session::resolve_voice_pack`:

1. If the caller passed an explicit `VoicePackId`, use it.
2. Otherwise call `VoicePackRepository::find_for_game(preset.game_id)`:
   - one match → use it;
   - zero → `SessionError::VoicePackNotFoundForGame { game_id }`;
   - several → `SessionError::AmbiguousVoicePack { game_id, candidates }` (UI surfaces the picker).

## Multi-line detections

`StartsWith` detections carrying line lifetimes go directly through
`gr_core::segment_lines_starts_with`, including single tracked lines. Each
candidate run must fit inside its matched pack utterance; a prefix match must
not consume another speaker's trailing text. Partial and wrapped runs are
resolved independently, then `RecentPlay` suppresses repeats per lifetime.
`game_session/partial_progress.rs` also tracks the furthest fragment start per
ROI and resolved entry for 30 seconds (at most 32 recent utterances). A fragment
advancing within that entry is a continuation even with a new visual-line
identity; its lifetime inherits replay history. Re-reading a known opening
cannot rewind progress, while a fresh repeat of the opening still plays.
This preserves independent speakers and fixes the logged Metro cases where a
noisy wrapped tail scored below its prefix or arrived as a separate detection.
`tests/multiline_replay/logged_pages.rs` pins the 15087/16282 repeats from session
37c978fd-78bb-4eb3-9097-7ca021e93cff and guards fresh repeats and ROI isolation.
Forward fragment transitions log their normalized offsets at TRACE.
The global StartsWith active-entry window remains for sources without tokens.
`tests/multiline_replay/starts_with.rs` covers growing/interleaved speakers,
mixed grouped and separate readings (the A/B/B replay regression), wrapped
fragments, and identical greetings on fresh lifetimes.

For the other modes, a detection from an ROI with `gr_core::MultiLineTracking` enabled carries
`DetectedSubtitle.lines` — the visual lines its `text` was joined from. When
`lines.len() > 1`, `run_pump` runs the ordinary `matcher.on_text` on the joined
`text` first, and only on `MatchOutcome::NoMatch` falls through to
`play_segments`:

1. `gr_core::segment_lines(subtitles, &lines, MATCH_SIMILARITY)` splits the
   detection into the runs the **pack** recognises. The pack is the arbiter
   precisely because nothing about the pixels distinguishes a word-wrapped line
   from two speakers reliably across games — so there is no punctuation rule and
   no pixel-gap threshold anywhere in this path.
2. Each hit is replayed through the existing `handle_outcome` with a synthesized
   `MatchResult::Match`, so clip read, `engine.play`, `PumpStats`,
   `events.clip_played`, and the `session pump perf` log are all reused
   untouched. The whole-detection scan plus the one segmentation pass is
   attributed to the **first** segment's `fuzzy_ms`; later segments report
   `0.0`, because no further pack scan ran for them.
3. If segmentation finds nothing either, the original `NoMatch` is reported as a
   plain miss so `unmatched` stays truthful.

Clips queue sequentially in the audio thread, so the
segments play in reading order. `PumpStats::segmented` counts detections that
took this path and appears in the `session pack-match summary` line; a count
near zero on a `multi_line` ROI means its lines are reaching the pack already
joined, i.e. the tracker is coalescing more than it should.

Sources that carry no breakdown — HOOK, dev injection, and every joined-mode ROI
— leave `lines` empty and can never enter this path.

## DetectedSubtitle

`gr_core::DetectedSubtitle` carries `text`, `lines` (the per-line breakdown; empty for every source except a `multi_line` ROI — see above), `confidence`, an optional `roi_name: Option<String>`, an optional `captured_at: Option<Instant>`, an optional `emitted_at: Option<Instant>`, and the OCR-stage costs `capture_ms`/`preprocess_ms`/`detect_ms`/`recognize_ms`/`debounce_ms` (all `f64`, default `0.0`). Existing call sites (the dev-injection path, the HOOK pipe) construct via `DetectedSubtitle::new(text, confidence)` which leaves all of these at their zero/`None` defaults. The OCR provider populates all of them (`roi_name` per ROI; `captured_at` is the **first recognizing tick of the emitted candidate** — a re-read of the same pending candidate does not move it, while a replacement candidate, a clear or an unreadable frame starts a new anchor; `emitted_at` is stamped immediately before `sink.emit`; the stage costs are that same tick's costs, and `debounce_ms` starts when *that tick's recognition completed* and ends at `emitted_at` — for a tracked run the same packet travels with the earliest pending line, including a confirmation or pending-short flush — see `gr-ocr/AGENTS.md`) so the pump can log one complete end-to-end picture. The stage costs and `debounce_ms` are therefore disjoint and `e2e_ms >= debounce_ms + stage costs`.

## Pump performance metrics

There is exactly **one** performance log for the whole capture→audio-start path: `run_pump` times the post-OCR stages per emitted subtitle and, only when a clip actually plays (never on every capture tick), logs `debug!("session pump perf", …)` with `source`, `roi`, `capture_ms`, `preprocess_ms`, `detect_ms`, `recognize_ms`, `debounce_ms` (all read off `detected`, the OCR-side costs — see `gr-core`'s `DetectedSubtitle` doc), `fuzzy_ms`, `fuzzy_score`, `clip_read_ms`, `engine_play_ms`, `pump_queue_ms`, `total_compute_ms` (every measured stage summed, a convenience number), and `e2e_ms`. `fuzzy_ms`/`fuzzy_score` are populated only on the OCR fuzzy-scan path (via `SubtitlesFile::find_by_text_fuzzy_with_score`); an OCR cache-hit reports `fuzzy_ms = 0.0` / `fuzzy_score = 1.0`, and HOOK reports the OCR-stage fields, `fuzzy_ms`/`fuzzy_score`, `e2e_ms`, and `pump_queue_ms` all as `0.0` (no provider timestamps, no OCR stages ran) — self-explanatory alongside the logged `source`. `e2e_ms` runs from `detected.captured_at` — the capture of the frame that **first recognized the emitted candidate**, including its OCR compute and `debounce_ms` wait — to `Instant::now()` immediately after `engine.play` resolves (Decision 1 — `play` returns before the sink drains, but it is the cleanest available "audio started" point). `pump_queue_ms` is the only queue the session owns: the provider→pump channel handoff, measured from `detected.emitted_at` to the pump's receive, deliberately excluding OCR compute/debounce so the queue and the OCR stages never double-count. `e2e_ms` covers `total_compute_ms` (the candidate's stage costs) plus the disjoint `debounce_ms` plus `pump_queue_ms` and scheduling/fuzzy/clip/play costs. `pump_stats` also exposes the pump's private aggregate to the crate's production OCR regression test, which drives a real A→`Unchanged` B emission into actual playback and asserts `e2e_ms >= debounce_ms + OCR stages`. The private `PumpStats` aggregates the pump-side costs as `AtomicU64` nanosecond sums plus `fetch_max` peaks (`fuzzy`, `e2e`); `stop` folds them into the `session pack-match summary` log line alongside `matched`/`unmatched`/`continuations`/`segmented`, plus `replays_suppressed` and `returning_replays_suppressed` (the latter is the new most-recent-group guard).

## Lifecycle

Failed audio initialization or capture-target preparation shuts down the audio
engine and emits `Stopped` before returning the original startup error. No
producer/pump tasks are started on that path. Keep `tests/startup_failure/mod.rs`
passing: a busy capture card must not strand the UI in `InitializingAudio`.

`GameSession::skip` forwards to `AudioEngine::skip`, the clip queue owner's port. It never stops capture, clears the matcher, or changes line-lifetime playback history. `tests/skip/mod.rs` verifies forwarding, continued Listening, no shutdown and no replay of the skipped reading; the concrete queue and DSP interruption tests live in gr-audio.

`GameSession::start(voice_pack, deps)` runs the ordered pipeline and returns the live session. Each step emits a `SessionStatus`:

1. `LoadingVoicePack` → `loader.load(&voice_pack)` → keep the returned `Arc<dyn LoadedVoicePack>` alive for the session lifetime (dropping it closes the zip handle).
2. `InitializingAudio` → `engine.init()`.
3. Build the detection `mpsc::unbounded_channel` and a `ChannelDetectionSink` adapter for the provider.
4. Build a `tracing::info_span!("session", session_id = %session_id, voice_pack_id, source)` and `.instrument(...)` both the pump and the producer futures so every `tracing` event emitted inside the session (status transitions, detections, plays, provider errors, OCR/HOOK internals, audio engine events) inherits the `session_id` field. `gr-logging::SessionLayer` keys off this field to route events into the per-session JSONL file.
5. Spawn `run_pump` (detections → matcher → clip lookup → `engine.play`). The matcher is `gr_core::build_matcher(matching, MATCH_SIMILARITY)` and the loop is a `tokio::select!` between `rx.recv()` and `sleep_until(matcher.poll_deadline())` (plain `recv().await` when there is no pending typewriter deadline). `MatchOutcome::Pending` folds `fuzzy_ms` into stats and logs `typewriter pending` without bumping `matched`/`unmatched`; `NoMatch` is line-granular; `Continuation { id }` (only `StartsWith` produces it — the detection is a later wrapped page of the clip already playing) bumps `continuations` and logs `continuation of playing subtitle` **without playing anything**; `Match` logs `subtitle matched` (detection text + resolved id + pack text — the only place a wrong match is visible in a log) and runs the read_clip → play → `session pump perf` pipeline (deadline-fired matches reconstruct the `DetectedSubtitle` from the matcher's `FrameMeta` so the perf log stays truthful). The `MATCH_SIMILARITY` const (0.85) is the fuzzy threshold shared by OCR's `WholeText` mode and HOOK packs that opt into `WholeText` via `PackHookOverrides`; `Exact` ignores it.
6. Spawn `run_producer` (provider into the channel).

`stop` calls `provider.stop()` first and joins the producer within `PROVIDER_STOP_TIMEOUT`, aborting only as a fallback; then aborts the pump handle, calls `engine.shutdown()`, emits `SessionEnded` on the event sink, and drops `_pack` so the underlying archive handle closes and the loaded memory is freed. Both OCR and HOOK implement the cooperative `stop`, so the timeout path should not normally be reached — for HOOK it also matters *how* it stops: returning from `run` closes the named pipe deterministically, which is what lets the in-game runtime notice the session ended and reattach on the next one. The composition root owns the `SessionLogGuard` separately and drops it after `stop` returns so the per-session JSONL file is finalised last.

## Tests

Integration tests live in `tests/integration.rs` and drive `GameSession` with mock implementations of every port. Add new behaviour tests there — the session has no I/O of its own, so unit tests against `game_session.rs` are usually unnecessary if the integration suite covers the path. `tests/replay_suppression/mod.rs` covers the persisted last-subtitle guard end to end (disappearance/reappearance, fuzzy equivalent, off, mixed separate speakers, group advance, reset, unmatched text, failed playback, HOOK exclusion, and a typewriter deadline match). Exception: the production latency regression in `game_session.rs::pump_metrics_tests` needs the private `PumpStats` aggregate and drives the actual `gr_ocr::OcrSubtitleProvider` (capture→preprocess→detect→inference) A→`Unchanged` B into real playback; it asserts `e2e_ms >= debounce_ms + OCR stages`, that B skipped recognition, and that the queue proxy is only the provider→pump handoff.

## Logging

The playback callback carries the same capture-to-engine latency used in the
pump metrics. The session transcript records it as `e2e_ms` when the captured
frame supplied a timestamp. HOOK and test injection omit the measurement.

Operational session events are emitted via `tracing` per the level policy in `gr-logging/AGENTS.md`:

- `debug!` — `subtitle matcher built` once per session (resolved `MatchingMode` + matcher config, e.g. the typewriter idle window).
- `info!` — lifecycle only: status transitions (`SessionStatus` flips), the `session pack-match summary` line on `stop`, the final `session stopped`. Never per-clip.
- Transcript (`info!` on `gr_logging::TRANSCRIPT_TARGET`, emitted by `TauriEventSink`, not by this crate): `subtitle detected { text, confidence, roi }` per detection that reaches the pump and `clip played { subtitle_id, text, speed, e2e_ms? }` per successfully accepted clip. They are the session page's "Napisy" tab, so they must reach the session log at release defaults; `gr-logging` keeps them out of the global daily log. The message strings are the viewer's row keys — rename them together with `src/lib/components/session-log/transcript.ts`.
- `trace!` — per-detection detail that would otherwise dominate shipped-session log volume: `subtitle received`, `subtitle matched` / `not in pack` / `continuation of playing subtitle` / `re-reading of an already played subtitle` / `returning subtitle not replayed`, `typewriter pending`, `multi-line detection segmented`, `speaker-prefix strip overruled by the pack`, `most recent spoken group updated`, `detection channel full`, `session pump perf` (with the per-stage timings).
- `warn!` — `play failed`, `clip read failed`, `provider did not stop within timeout`.

`TauriEventSink` mirrors a parallel `source = "tauri-event-sink"` timeline.

## Adding a new session concern

1. Add a new `src/<concern>.rs` file and declare it in `src/lib.rs`.
2. If the change introduces a new port, add the trait to `gr-core` first (this crate must not depend on anything concrete).
3. If the change alters `SessionStatus`, update `gr-core` and regenerate TypeScript bindings with `bun run bindings` at the workspace root.

## Playback history for simultaneous speakers

`src/game_session/recent_play.rs` keeps every resolved clip per tracked visual-line lifetime (`Weak<()>` allocation identity). Once a detection resolves to one pack entry, any contributing lifetime already resolved to that entry anchors a re-reading. New fragment lifetimes are remembered even when the replay is suppressed; independently segmented replies are checked separately. This works after another speaker plays and does not depend on row position or a timer. `play_segments` slices the lifetime vector with each segment range; new lines in a mixed re-read run still play. Sources without tokens retain the historical `first_reading` + last-clip behavior. Dead weak entries are pruned on recording. `tests/multiline_replay/mod.rs`, included by the integration suite, covers interleaved speakers, segmented re-readings, new lifetimes, and changed pack entries.

`tests/multiline_replay/quote_back.rs` replays the punctuation flicker from session
`c7d47078-b2f0-409a-a5cc-18c3729eafe0`: entries 133910/133911 must play once each
despite A/B/A/B matches on one lifetime. A fresh lifetime can play A again.

The multi-line replay integration tests also pin identical greetings on distinct lifetimes: both must play even when their pack entry is identical. Recognition-only re-readings reuse a lifetime; fresh appearances do not. Those legacy tests run with `suppress_last_subtitle_replay = false`; the setting-on cases live in `tests/replay_suppression/mod.rs` and intentionally turn a repeat of the most recent spoken entry quiet.

### Last-subtitle replay suppression (`SpokenGroup`)

`SystemSettings::suppress_last_subtitle_replay` (default `true`) is composed into `SessionDeps` at session start. `run_pump` enables the guard only for `SubtitleSource::Ocr`; HOOK events never report disappearance, so their behaviour is byte-identical regardless of the setting.

The guard runs **after** `RecentPlay::is_replay` misses. That keeps the existing tracked-line lifetime history authoritative: a line that never left the screen is handled there, and only a new occurrence (a fresh tracked lifetime, or a `first_reading` joined-mode emission) can reach the group check. The resolved pack entry id is what the group stores, so the existing matcher threshold decides equivalence — there is no second raw-text fuzzy comparison.

Semantics, pinned by `game_session/spoken_group.rs` unit tests and `tests/replay_suppression/mod.rs`:

- One group is processed per detection. `SpokenGroup::begin` snapshots the group **before** any segment of a multi-line breakdown is handled, so segments from the same frame cannot influence each other.
- Ordinary detections contribute at most one entry; a `play_segments` detection contributes the set of entries that actually resolved from its lines (the separate-speakers set).
- A segment whose id is in the snapshot is suppressed, remembered for its visual lifetime, and retained as a companion; a different id is allowed to play.
- `commit` replaces the group with `retained companions + engine-accepted entries` only when at least one clip was accepted. If a mixed group has a returning companion and a new line, the new line plays and the companion stays in the group. If only a companion returned, the previous group is untouched.
- Read/play failures, absence, and `NoMatch` accept nothing and therefore never clear or advance the group. A successful different entry replaces the old group, so a later genuine repeat of an older entry is playable again.
- The group lives in the pump task, so `GameSession::start` gives every session an empty group.

`handle_outcome` receives the transaction from every match path — the ordinary `on_text` result, each `play_segments` segment (including StartsWith partial segmentation), and the typewriter `on_deadline` reconstruction — so a deferred matcher outcome cannot bypass the guard. `replays_suppressed` counts still-visible lifetime re-readings; `returning_replays_suppressed` counts the new group guard and appears in `session pack-match summary`.

`subtitle received` TRACE includes ROI, `first_reading`, visual `lines`, and tracked-line count so split-box replays can be distinguished from new appearances. The Metro/ANNA regression exercises pack restoration of a mistakenly stripped `filtr!` fragment and inheritance of playback history by newly seen fragments.

`tests/multiline_replay/joined_pages.rs` covers synthetic joined-mode StartsWith pages: foreign trailing tokens must not play a coincidental short entry, and a page extending a shared pack prefix selects the complete utterance.

`tests/multiline_replay/hud_lines.rs` covers tracked captions beside foreign text and two simultaneous speakers, including a foreign line between their replies.

Tracked StartsWith fragments are resolved statelessly by the pack, so the last page of a long line can land on a shorter unrelated entry that contains it (`przy bramie.` → `Stój przy bramie i obserwuj wszystkie przejścia…`). `PartialProgress::claim` in `game_session/partial_progress/claim.rs` (via `RecentPlay::claimed_by_playing`, called from `play_segments` before `continues_partial`) lets an utterance still being read in the same ROI claim such a fragment as a `Continuation`: it must align ahead of the reading cursor (or be a re-reading of a lifetime already remembered for that utterance) and carry the same proof as the joined matcher (`gr_core::FREE_ALIGN_MIN_CHARS` chars, or sit within `ANCHOR_SLACK_CHARS` of the reading frontier / on the page on screen). It never claims the resolved entry's known lifetimes or forward progress, or when the fragment is that entry's whole line, except for the narrowly proven final-page cases below. An older resolved-entry reading without current ownership does not block a newer utterance's claim; the regression covers playing the decoy and advancing its cursor before the long line. Claim tests also pin expiry, ROI isolation, and fresh lifetimes behind the cursor. `tests/multiline_replay/tail_fragment.rs` uses synthetic utterances and a shared short tail to pin continuation ownership and prior-decoy playback.

## OCR replay regression checks

`tests/multiline_replay/ocr_flicker.rs` feeds actual `gr_ocr::RoiLineTracker` emissions into `GameSession` using generic synthetic captions. It pins clipping at either end, punctuation/glyph flicker, prefix-related real replies (including short → long → short without blank frames), quote-backs, simultaneous identical greetings, and identical greetings after confirmed disappearance in StartsWith and WholeText modes — all with `suppress_last_subtitle_replay` off, so the tracker/history contracts stay isolated from the new user setting. `gr-ocr` is a test-only dependency; production session ports remain independent of the adapter. No global text/time blacklist is used; the most-recent spoken group is a separate OCR-only, user-disableable layer with its own tests (see above). The child `ocr_flicker/reading_drift.rs` replays consecutive OCR glyph variants through the real tracker, including an unmatchable reading before correction; the clip must play once, a different reply must play, and the same question after disappearance must play again.

`partial_progress/claim.rs` may claim a noisy whole-entry match only when it finishes an unfinished utterance at the very next normalized word (at most one separator beyond the frontier). Corrected readings retain that ownership only on a known tail lifetime at the same cursor and frontier; an exact new short reply without proven page progress, a fully read utterance or a jump over unread words still receives pack resolution. `partial_progress/tests/noisy_tail.rs` and `tests/multiline_replay/ocr_flicker/short_noise.rs` pin these decisions, including the logged last-word/short-entry collision.

`PartialProgress` also permits an exact whole-entry tail when a preceding distinct page has already advanced that utterance, and the tail starts at the next normalized word and completes the unfinished text. A first observation in the middle is not page progression; a fresh opening resets the proof. This fixes final pages such as `Nieważne.` selecting a standalone entry after the complete clip already played. Expiry, ROI isolation, unread-word gaps and fresh replies after completion retain pack authority. `partial_progress/tests/exact_tail.rs` and `tests/multiline_replay/ocr_flicker/short_noise/exact_tail.rs` cover these boundaries and replay the logged pages through the actual OCR tracker. The ownership TRACE includes `confirmed_page_progress`.
Two-page utterances can repeat a word from the opening on their final page (for example `Rany, to niesamowite – dziwne, ale` followed by `niesamowite!`). `PartialProgress::claim` accepts an exact standalone-entry collision only when a whole-word occurrence lies strictly before the consumed page frontier and another occurrence is the next unread phrase, completing the unfinished utterance. `gr_core::subtitle_phrase_range_in` supplies bounded, exact word evidence; `nie` inside `wybornie` is not proof. The TRACE reports `repeated_final_page`. Keep `partial_progress/tests/repeated_tail.rs` and `tests/multiline_replay/ocr_flicker/short_noise/repeated_tail.rs` passing: logged pages play once, corrected readings keep ownership, unread gaps/ROI/expiry stay isolated, and fresh replies after completion still play.
