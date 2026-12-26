# AGENTS.md

`gr-ocr` — OCR-based subtitle source. Implements `gr_core::SubtitleProvider` so the session can consume subtitles captured from screen regions via OCR. Depends on `gr-core` (types) and the platform `ScreenCapture` adapter from `gr-os-windows`.

## The engine

`TextDetector` / `TextRecognizer` in `src/engine.rs` are the seam. One production implementation satisfies them, behind the `mnn` feature:

| Impl | Stack | Models |
| --- | --- | --- |
| `GrDetector` / `GrRecognizer` (`src/engine.rs`) | our own `gr-ocr-engine` over `gr-ocr-mnn` | `resources/ocr-models/` — `model.json` + `det.mnn` + `rec.mnn` + `keys.txt` |

Without `mnn` the crate still builds and its tests run against `MockDetector` / `MockRecognizer`.

**The two halves are independent.** `GrDetector::load` reads only `det.mnn`; `GrRecognizer::load` reads only `rec.mnn` + `keys.txt`. Separate weights, separate MNN backends, separate runtimes — nothing is shared, so the detector in the pre-inference gate task can never block the recognizer in the inference task. `engine_v2::tests` pins that each loads without the other.

### Replacing `ocr-rs`

`gr-ocr` used to call the `ocr-rs` crate. It is gone: dependency, `MnnDetector` / `MnnRecognizer`, `src/rec_input.rs` (its width bucketing existed only to blunt `ocr-rs`'s per-call reshape; `gr-ocr-engine` buckets internally), the root `[profile.dev.package]` entry, and the `deny.toml` RUSTSEC-2026-0192 exception — which turned out to be reachable *only* through `ocr-rs`, so `ttf-parser` left the graph entirely with it.

The shipped `resources/ocr-models/` is now the 142-entry Polish and English slice (see `gr-ocr-engine/AGENTS.md`); the numbers below are the historical engine-vs-engine comparison on the full 18,708-entry weights. The weights did not change at the time of that comparison. `resources/ocr-models/` was already PP-OCRv6 small at fp16 — the charset is byte-identical to a fresh conversion (18,708 entries, differing only in line endings) and the model files are within 0.06%. Older docs in this repo called it "PP-OCRv5"; that was wrong. So the numbers below are engine-versus-engine on identical weights, not a model upgrade:

| | mean | p95 | peak RSS | CER |
| --- | --- | --- | --- | --- |
| `ocr-rs`, production defaults | 54.26 ms | 61.32 ms | 85.8 MB | 0.0120 |
| `ocr-rs`, best of 109 swept configs | 40.22 ms | 44.54 ms | 88.0 MB | 0.0120 |
| **`gr-ocr-engine`, shipped defaults** | **25.10 ms** | **34.27 ms** | **82.8 MB** | **0.0000** |

The accuracy gap was `ocr-rs` driving v6 weights with pre-v6 postprocessing: `unclip_ratio` 1.5 and `score_threshold` 0.5 against the 1.4 / 0.45 PP-OCRv6 publishes, plus box scores hardcoded to `1.0` so `box_thresh` never filtered anything.

## Status

Phases B + D implemented. The three-task pipeline (`capture → preprocess+gate → inference`) is wired end-to-end. Detection and recognition are **two independent single-instance models**: the `TextDetector` and `TextRecognizer` traits each have a `Mock*` impl for tests (always compiled) and an `Mnn*` impl for production (compiled only with `--features mnn`). The detector lives in the pre-inference gate task (its empty result drops the frame); the recognizer lives in the inference task. `MnnDetector::load(models_dir)` resolves `det.mnn`; `MnnRecognizer::load(models_dir)` resolves `rec.mnn` + `keys.txt`. The composition root shares one detector + one recognizer `Arc` slot across the provider and the dev preview, so each model loads at most once.

## File layout

`src/lib.rs` is the module map only — `mod` declarations and `pub use` re-exports. Logic is split by concern, one type (or tightly related group) per file. No file in the crate exceeds ~600 lines; god-modules are not allowed.

### Foundation

- `src/types.rs` — `OcrTextLine { text, confidence, bbox? }`, `OcrError` (hand-written `Display`, no `thiserror`).
- `src/settings.rs` — re-export of `OcrSettings` from `gr-core`. Private `PipelineSettings` projection used internally.
- `src/capture.rs` — `pub trait ScreenCapture: Send + Sync + Debug` has three target-generic operations: `target_info(&CaptureTarget) -> CaptureTargetInfo` resolves fresh physical dimensions, `capture_full_target(&CaptureTargetInfo)` captures the full surface, and `capture_target_regions(&CaptureTargetInfo, &[RoiSpec])` performs one ordered batched capture for primary monitors, named monitors, or windows. Target routing is owned by the concrete adapter, not split into monitor/window methods. `NoopCapture` returns `OcrError::CaptureUnavailable` for all three. `log_session_diagnostics(&CaptureTargetInfo)` is an optional hook (default: nothing) the provider calls once per OCR session start inside the session span; platform adapters log `DEBUG` facts there and skip the work when DEBUG is off. The optional `session_capture()` hook returns a task-scoped adapter. The default `None` reuses the app-wide adapter.
- `src/sdr_colors.rs` — `SdrColors` / `SdrColorMap` / `RuleColors`: colour reading for tone-mapped HDR captures. The tone map keeps SDR white below 255 because recognition needs highlights apart from the text, but presets are authored on SDR screenshots where that white is 255. So **detection and recognition read the capture; every colour rule (signal gate, hold profile, speaker colour, line appearance) reads `rule_colors(crop, roi)`**. `ScreenCapture::sdr_colors(&info)` supplies the maps after a capture (default `None`: the image already carries SDR colours), `RawRoiJob.sdr_colors` carries them, and `OcrPipeline::recognize_capture` is the preview's entry point. The reference map (display SDR white) is tried first and is exact for SDR content; when the ROI's signals fail under it, the alternative paper whites are tried in order, because a game's HDR text brightness is not reported by Windows. A frame no map fits keeps the reference and is rejected as before. The cost is one extra gate scan per alternative on HDR frames without a subtitle; SDR captures pay nothing. A new colour rule must read this image too. A change of paper white logs one debug line.
- `src/engine.rs` — two single-purpose model traits, kept separate so det and rec can live in different pipeline stages:
  - `pub trait TextDetector: Send + Debug` — `detect(&DynamicImage) -> Result<Vec<DetectedCrop>, OcrError>` where `DetectedCrop { image, bbox: [f64; 4] }`. An empty vec means "no text" and the pre-inference gate drops the frame.
  - `pub trait TextRecognizer: Send + Debug` — `recognize(&[&DynamicImage]) -> Result<Vec<RecognizedText>, OcrError>` where `RecognizedText { text, confidence }` (one per input crop).
  - `MockDetector { crops, loaded }` / `MockRecognizer { texts, loaded }` for tests (`unloaded()` returns `EngineNotLoaded`; `MockDetector::with_crop_count(n)` pairs with an `n`-text recognizer). `MnnDetector` / `MnnRecognizer` (gated on `feature = "mnn"`) wrap `ocr_rs::DetModel` / `ocr_rs::RecModel` directly — no bundled `ocr_rs::OcrEngine`. All three load-time knobs funnel through private helpers so neither `load` open-codes defaults: `inference_config()` returns `ocr_rs::InferenceConfig` pinned to `Backend::CPU`; `det_options()` returns `ocr_rs::DetOptions::default()` and is passed via `DetModel::from_file(&det, Some(inference_config))?.with_options(det_options)`; `rec_options()` returns `ocr_rs::RecOptions::default()` and is wired into the recognizer load the same way (no per-profile tuning yet — re-tuning per `OcrQualityProfile` is a future extension once we have benchmarks to justify the additional branching); `MnnDetector` filters by `DET_MIN_SCORE = 0.95` and maps `TextBox.rect` → `bbox`; the recognizer resolves `rec.mnn` + `keys.txt`. The composition root calls `MnnDetector::load` / `MnnRecognizer::load` on first use; models are singletons (reload-on-profile-change is out of scope). `engine::join_crops` moves recognition strings into their matching boxes. The public `lines_from` wrapper supports borrowed results. Timings are not a trait concern — callers wrap `detect` / `recognize` in `Instant::now()` where they need `det_ms` / `rec_ms`.
- `src/benchmark.rs` — re-runnable OCR engine benchmark framework. Sweeps a `Vec<EngineConfig>` over a set of `BenchImage`s (typically the `tweaks/gta3de/` image set with ground-truth `.txt` sidecars) against the real MNN engine and reports per-iteration timings, process CPU usage, peak RSS, and character error rate (when ground truth is present). Pure logic, no Tauri / I/O coupling. Public types: `EngineConfig { name, thread_count?, max_side_len?, score_threshold?, batch_size?, enable_batch?, target_height? }` (every field `Option`); `GridLevel { Ofat, Quick, Full }` (the three grid shapes `BenchConfig::grid` produces); `BenchImage { name, source_path, prepared, ground_truth? }`; `BenchConfig { images, configs, warmup, iterations, models_dir }`; `BenchIteration { total_ms, det_ms, rec_ms, cpu_pct, rss_mb, virtual_mb, detected_lines, cer?, similarity? }`; `ImageBenchResult { image, iterations, mean_total_ms, p95_total_ms, … mean_cer?, mean_similarity? }`; `BenchResult { config, per_image, grand_mean_total_ms, … , error? }`; `BenchSummary { configs, baseline?, started_at, finished_at, images, models_dir }`; `AggregatedRow { name, change, mean_total_ms, p95_total_ms, peak_rss_mb, mean_cer?, speedup_vs_baseline?, rss_delta_vs_baseline_mb?, cer_delta_vs_baseline?, error? }`. Grid shapes: `Ofat` (one knob at a time, 14 configs incl. baseline, the production default), `Quick` (3 × 2 × 3 × 2 × 2 = 72 combos +1 baseline = 73 — drops the always-wasteful `max_side_len=960` axis), `Full` (3 × 3 × 3 × 2 × 2 = 108 combos +1 baseline = 109 — every combination of every axis). None of the three sweep `thread_count=1`, `batch_size=1`, `enable_batch=false`, `target_height=64`, or `max_side_len=320` — each is either strictly slower (single-threaded, unbatched, a taller recognizer input), measurably worse on CER (`max_side_len=320` downscales the detector's input enough to blur box boundaries and clip characters — the recognizer still gets a full-resolution crop, but a less precise box), or has simply never won a sweep, so they're excluded from the built-in grids (still legal `EngineConfig` values via `--custom`). All grids prepend the baseline config (`name: "baseline"`) so `find_best_without_loss` always has an anchor and the `speedup_vs_baseline` column is non-NaN. `load_dataset(dir)` reads one `*.png`-bearing directory; `load_datasets(&[PathBuf])` reads many and prefixes every image name with its source directory's basename (for cross-game aggregation). `run_sweep(cfg)` / `run_sweep_with_progress(cfg, on_step)` (gated on `feature = "mnn"`) drive the sweep. Only a `thread_count` change reloads the MNN engines (`DetModel`/`RecModel::from_file`) — every other `EngineConfig` knob is applied to the already-loaded model via `MnnDetector`/`MnnRecognizer::set_options`, which is a plain field write with no engine rebuild. Process CPU% and peak RSS are sampled once per image (not per iteration) via `sysinfo::System` — `sysinfo` has no per-PID-only query on Windows, so refresh_processes() is a full-system snapshot regardless of PID filter, and one-per-image is the granularity that keeps the sweep from being dominated by that syscall. `validate(cfg)` rejects obviously-broken values (e.g. `thread_count=0`, `max_side_len > 4096`) before the engine sees them. `write_csv(&summary, path)` / `write_markdown(&summary, path)` / `write_json(&summary, path)` write the per-iteration CSV, the aggregated Markdown report, and the structured JSON artifact respectively. `BenchSummary::aggregated()` returns rows sorted by `mean_total_ms` ascending; `BenchSummary::pareto_frontier()` returns the non-dominated frontier (each row is either the fastest or the most accurate of the surviving configs); `BenchSummary::find_best_without_loss(baseline, cer_tolerance)` returns the fastest config whose `mean_cer` is ≤ `baseline_cer × (1 + tolerance)` (defaults to the baseline itself when nothing else qualifies, falls back to the first config when the named baseline isn't present). `default_baseline(summary)` resolves the baseline name when none was tagged.
- `src/preprocess.rs` — `ImagePreprocessor` trait + `IdentityPipeline` / `GrayscalePipeline` / `AutoUpscalePipeline` / `BinarizePipeline`. `Pipeline { steps }` chains them; `Pipeline::from_steps(&[PreprocessingStep])` builds a pipeline from `gr_core::PreprocessingStep` values.

### Gate performance and recovery

- `frame_diff/signal_profile.rs` measures a raw ROI once after the signal mask passes. Only a single legacy RGB signal on RGBA8 may use the specialized scan. Compare all 64 row and 64 column bins plus total ink against the general rule. Reuse the measurement after detection, never refresh the anchor on a hold. The live task moves the job name between stages and borrows existing gate keys. The inference cache owns accepted lines and lends them to both fresh and unchanged ticks.
- Dropping a changed crop job invalidates both anchors for that ROI. Recognition errors also clear cached readings and timings so queued unchanged jobs cannot confirm old text. Preserve the debouncer and line lifetimes. Preview retries the same crop after an error. Regressions live in `preprocess_task/tests.rs`, `inference_task/timing_regression.rs` and `pipeline/tests/recognition_dropout.rs`.
- Run `cargo test --release -p gr-ocr --lib benchmark_signal_checks -- --ignored --nocapture` for the real GTA III and Metro Exodus signal timings. The engine KPI does not include these gates.

### Gates

- `src/signal_mask/` — Stage-1 gate: counts pixels whose RGB falls within `tolerance` of any/all `SubtitleSignal`s. Skipped entirely when the ROI's `signal_detection` is `None`. `mod.rs` dispatches: an `is_legacy()` config runs `legacy.rs` (one legacy colour uses a scalar counter for both combinators); one using `min_ratio` / `max_ratio` / `exclude` or a signal colour model / outline runs `extended.rs` (`passes_fast` with early exits for the floor and a ceiling crossing); one with `variants` runs `variants.rs` (`Terms::compile` turns each term into a `u64` signal bitmask and its floor/ceiling in px; per pixel the hit set is matched against every term; `passes_fast` exits early once an uncapped variant meets all its floors and no signal has a ceiling, and fails early once a signal ceiling is crossed or every variant is dead through a crossed term ceiling). `evaluate(img, cfg) -> SignalEvaluation { per_signal, union, variants: Vec<VariantEvaluation { terms: Vec<TermEvaluation { count, floor, ceiling }> }>, excluded, total, floor, ceilings, verdict: SignalVerdict { Pass, BelowFloor, AboveCeiling { signal }, NoVariant } }` (signal ceilings are checked first, then variants — `NoVariant` when none holds — else the legacy floor) is the full-scan diagnostic used by the preset editor and the gate's debug log; `tests_extended.rs` and `tests_variants.rs` pin `passes_fast` == `evaluate`; `count()` with variants returns the union. Excluded colours are removed before any signal counts. `pixels.rs` (`Pixels::scan` / `hits`) is the one per-pixel loop both `extended.rs` and `evaluate.rs` use: a pixel counts for a signal when `SubtitleSignal::matches` holds and, with an `outline`, some other pixel within `radius` **inside the crop** is an outline pixel — the neighbour read happens only for pixels that already match, so the rule costs nothing on presets that do not use it. Exclusions are colour-only. `speaker_color` calls the same `SubtitleSignal::matches` (no outline), so R/G/B tolerance works there too. `pub(crate) is_ink(cfg, r, g, b)` (a signal's colour model matches and no exclusion does; the outline rule is not applied there — hold compares ink fingerprints, and an outline-only miss would only shrink them) is what the hold gate's `InkRule::Signal` uses, so hold never anchors on pixels the mask ignores. `tests/signal_mask_vectors.rs` runs `tests/fixtures/signal_mask_vectors.json`, the vectors shared with the preset editor's TS mirror (`src/lib/components/preset-editor/signal-mask.ts`); extend the JSON, not one side, when the semantics change. Run by **both** the sync pipeline and the live provider's preprocess task (on the raw crop, before preprocessing) so a cheap colour test drops non-subtitle frames before detection. `count_per_signal(img, cfg) -> Vec<u32>` returns one count per configured signal (in order) and is combinator-independent; it powers the per-row pixel-count badges in the preset creator. `count` continues to apply the combinator (`Any` = union, `All` = bottleneck min).
- `src/frame_diff.rs` — **ink fingerprints**, the "is this the same text?" primitive both change gates share. An `InkProfile` is a column histogram, a row histogram and a total of *ink* pixels; an `InkAnchor` pairs one with the luma threshold and polarity it was taken at. Ink is the **minority class** either side of an Otsu threshold, which makes it correct for `grayscale` and `grayscale + invert` ROI pipelines alike without knowing which one ran. `anchor_of(img)` / `InkAnchor::matches(img)` drive the hold gate; `crop_signature` / `crop_signatures_match` (quantized bbox + per-crop `InkProfile`) drive the recognition skip.
  - **Why not mean luma.** This replaced a 16×16 block-average luma thumbnail (`FrameHash`). Block means are exactly what a moving game background perturbs, so a subtitle held over gameplay blew the change budget every frame and both models re-ran for as long as the text was up — the CPU spike this gate exists to prevent. Binarizing and counting strokes is stable under a background that moves *behind* the glyphs.
  - **Two ways to define ink, because a crop and an ROI are different problems.** Otsu only describes the *text* when the region is text-dominated, which is true of a detected crop and false of a whole ROI. Measured on the real frames (`examples/ink_probe.rs`), broken-sword's ROI is 1343x278 of live scene with a continuous luma spread (p10 115 … p90 236); Otsu splits *that*, calling 27% of the pixels ink, so the fingerprint tracks the scene and the gate can never fire. `anchor_of` (Otsu) is therefore for **crops only**; `signal_anchor_of` counts pixels matching the ROI's `SubtitleSignal`s and is the only whole-ROI fingerprint, because a subtitle's colour is the one thing about it that a moving scene does not perturb.
  - **Otsu returns the midpoint of the tied plateau, not its first value.** A crop is strongly bimodal, so every threshold in the empty gap between the clusters partitions identically and scores identically; taking the first leaves it flush against the background cluster, where any brightening crosses it and reads as a flood of new ink. A real bug, pinned by `the_same_text_over_a_moving_background_is_still_a_match`.
  - **Every ambiguity means "changed".** No anchor, no signal config, a dimension mismatch, an ink split too close to 50/50, or too little ink to discriminate all report changed, so a gate can only lose its saving, never skip a real change.
  - **The crop tolerances are tight, and measured.** On real crops (`examples/crop_probe.rs`) the profile shift from pixel noise *overlaps* the shift from a changed word — on `call-of-duty-2/1#0`, +/-10 luma of noise moves the ink total by 448 against 418 for blanking a tenth of the line. Anti-aliased glyphs put too many pixels near the threshold. No tolerance separates the two, so the crop gate is tuned to the safe end and is close to an exact-match test on real data. `tests/crop_signature_real_crops.rs` pins both that fact and the direction of the trade.
- `src/gate_state.rs` — `RoiGateState` (per-ROI: `crop_sig`, the detection-output fingerprint of the last recognized frame; `hold`, the whole-ROI subtitle-colour `InkAnchor` of the raw crop the last real detection ran on, `None` for an ROI with no signal config; `held_skips`, the hold gate's consecutive-skip streak) with `clear_anchors` (drop all three when there is no subtitle). Both anchors are only ever written on ticks that actually ran detection — a hold-skip deliberately leaves them alone, because refreshing from a skipped tick would let the reference drift one tolerance at a time until it no longer described the text the pipeline believes is on screen.
- `src/gate_stats.rs` — `GateStats` — per-session tally of pipeline drop-gate outcomes, logged once on graceful shutdown so the operator can see which gate discards the most frames / subtitles. All counters are best-effort (`Relaxed`) and never affect control flow — they exist purely to diagnose missed subtitles. Covers `signal_mask_fail`, `detection_empty`, `crop_sig_unchanged`, `hold_skipped` (ticks the hold gate answered from its anchor, skipping *both* models — read against the tick count, this is the CPU it saved), `hold_redetects` (the forced-detection backstop firing; roughly `hold_skipped / budget`), `line_gate_dropped`, `emission_dedup_suppressed`, `emitted`, `line_tracker_held` (multi-line ROIs: on-screen lines already emitted, summed per frame — how much the tracker is saving), `capture_backoffs`. `log_window(previous)` logs a window's **deltas** on the stage-perf sampler's 15s tick and returns the new snapshot: the hit rates are only useful while a subtitle is actually on screen, which a shutdown-only summary cannot show without stopping the game.
- `src/cadence.rs` — `CaptureCadence` (adaptive capture interval: backs off the global capture ticker when every ROI has been quiet for `backoff_after_quiet_ticks × roi_count` quiet jobs, snaps back to base on activity) + the private `next_interval` doubling helper and its cadence tests. It also carries the early confirmation request (`request_confirmation` / `confirmation_requested`, one stored `Notify` permit) and `CONFIRMATION_GAP` (30 ms).
- `src/gates.rs` — three gates, in the order a frame meets them, and the **single source of truth** for gating so the sync `OcrPipeline` and the async provider's preprocess task can never drift. Re-exports `RoiGateState`, `GateStats`, `CaptureCadence`.
  1. `pre_detect_gate` — signal-mask only. Below the floor (`min_signal_pixels`, or `min_ratio` of the crop) or a signal above its `max_ratio` → NoText, clearing the anchors so a reappearing subtitle always re-detects; otherwise → Proceed. Keep grayscale conversion in preprocessing so a held frame never allocates luma.
  2. `hold_gate(state, profile, max_skips, stats)` — on the **raw crop**, before preprocessing. The ROI's subtitle-coloured pixels unchanged, in the same places, from the frame the last real detection ran on ⇒ skip preprocessing, **detection and recognition**, and replay the cache. Raw rather than prepared because the signals are RGB and grayscale would destroy them; skipping preprocessing too is the side effect. `max_skips == 0` disables it (what the dev preview passes, and what `hold_skip_detection = false` collapses to); once the budget is spent a real detection is forced. `hold_anchor(crop, signal_cfg)` builds the anchor and returns `None` for an ROI with no signal config — such an ROI simply never holds and keeps paying for detection every tick.
  3. `post_detect_gate(state, hold, crops, stats)` — crop-signature gate, skipping recognition when the detector's boxes and their ink are unchanged. Also installs the `hold` anchor the caller took from this tick's raw crop, since it runs on exactly the ticks that ran detection.

  **Why gating cannot cost a subtitle.** Sampling cadence is not part of any gate: the capture ticker runs at `capture_interval` regardless, so every frame examined without these gates is still examined with them. A gate only changes *how* "did anything change?" is answered — a pixel scan instead of a model pass — so there is no window in which a subtitle can appear and vanish unobserved. That leaves one failure mode, "the cheap check missed a real change", closed by three properties: the hold check covers the **whole ROI** rather than the last frame's text boxes (so a second speaker's line, or a new wrapped line, breaks it — a box-only check would be blind to exactly that); every ambiguity answers "changed"; and a first appearance is unreachable, because the anchors only exist once a real detection has run. `tests/hold_gate_real_frames.rs` asserts the saving and the no-miss properties over the same real corpus, because tolerances tuned for one quietly break the other.

  **What this actually buys, per preset.** The hold gate needs `signal_detection`, so today only `tweaks/gta3de` gets it — where it holds through a *complete* replacement of every non-subtitle pixel and still rejects a different subtitle. The other two presets configure no subtitle colour, so they get only the crop-signature gate, which on real anti-aliased crops is close to exact-match. Giving a preset a signal colour is therefore the single highest-value tuning step for OCR CPU, and it also switches on the signal-mask `NoText` gate for the (much more common) frames with no subtitle at all.

### Debounce

- `src/fsm.rs` — 5-state `SubtitleFsm` (`Idle` → `Candidate` → `Stable` → `Active` → `Cooling` → `Idle`). Default config: similarity 0.85, stable 1 frame, disappear 5 frames. Returns `FsmTransition::{None, Emit, Clear, Replace}`. With `stable_frames == 0` (the production default) a different line replacing the one on screen returns `Replace` — retire the previous candidate *and* emit on the same frame — so back-to-back subtitles do not wait one extra capture interval (~250 ms) for confirmation; with `stable_frames > 0` a replacement still returns `Clear` and emits once the new candidate settles. Consumers use `FsmTransition::emits()` / `retires_previous()`; the inference task resets the joined-mode `candidate_timings` anchor on `retires_previous()`, which `timing_regression.rs` pins for the back-to-back case. `FsmConfig::typewriter: bool` (default `false`): when enabled, a frame that fuzzy-extends `[..prev_len]` of the live `current` text is treated as growth (`current` is replaced with the grown text, the FSM counts the frame as a confirming one, and emits once the candidate stabilizes) instead of churning Clear on every revealed frame. Non-typewriter behavior is byte-identical to the pre-config FSM.
- `src/emission_gate.rs` — Stage-8 ring (capacity `EMISSION_RING_CAP = 4`) inside `EMISSION_RING_WINDOW_MS = 2_000` ms. `EmissionGate::new(similarity_threshold, typewriter)`; a new emission is a dup of a ring entry when their similarity (`text_similarity::similarity_gte`) `>= emission_similarity`, OR the shorter is a _leading prefix_ of the longer covering `>= 50 %` of its length (OCR partial-read). A shorter line merely contained _inside_ a distinct longer line (e.g. "Dobrze." within "Całkiem dobrze.") is not a dup. In typewriter mode, an emission that fuzzy-extends a live ring entry updates it in place and passes through; repeats and unrelated text still go through the normal similarity / prefix-window check.
- `src/text_similarity.rs` — shared `pub(crate) similarity(a, b) -> f64` + `similarity_gte(a, b, threshold)` (cutoff-aware) + `is_prefix_extension(prev, cur, threshold)` (cur strictly longer AND `cur[..prev_len]` fuzzy-matches prev above threshold). All three are rapidfuzz Indel ratio `0.0..=1.0`, used by both `fsm.rs` (Stage 7) and `emission_gate.rs` (Stage 8) so the two stages can never drift.
- `src/debouncer.rs` — `SubtitleDebouncer::new(emission_similarity, stable_frames, typewriter)` bundles the per-ROI FSM map + per-ROI line-tracker map + emission ring behind `fsm_transition` / `track` / `gate_emit` (timed separately by the sync pipeline) and `decide` (used by the async inference task). The async provider and the dev preview share this struct so debounce cannot drift. The constructor flag wires typewriter behavior through both stages. `track(roi, lines, &MultiLineTracking)` is Stage 7's multi-line variant; `track_with_timing` carries the recognizing tick's `RecognitionTiming` so a confirmation/flush reports the original occurrence. A tracker is allocated only for ROIs that opted in, so a joined-mode ROI never touches that map. `tracked_held()` reports the on-screen lines already emitted (fed to `GateStats::line_tracker_held`).
- `src/line_tracker.rs` — `RoiLineTracker` + `TrackedEmission { lines }`, Stage 7 for an ROI with `gr_core::MultiLineTracking`. Follows each visual line across frames **by text similarity rather than by position** (`text_similarity::similarity_gte`, plus `is_prefix_extension` so a truncated OCR read completing updates the same line in place instead of counting as new) — the on-screen set reorders constantly as lines come and go, so an index-based tracker would replay a line every time it moved. Per frame: claim → age the unclaimed (`missing += 1`, dropped past `forget_frames`) → group the not-yet-emitted lines into maximal **on-screen-contiguous** runs → release each run whose oldest member has outlived `coalesce_frames`. Grouping *before* gating is load-bearing: OCR usually reveals the second half of a word-wrapped line a frame after the first, so gating per line would release the first half alone and leave the second to follow as a separate, unmatchable utterance. `MAX_TRACKED_LINES = 16` bounds the state (off-screen lines are evicted first). Each tracked line remembers the full `RecognitionTiming` packet of the tick that first recognized its current reading (`observe_with_timing` carries it from the live inference task; `observe`/`observe_at` use an unmeasured packet for preview/tests). A changed reading of an already-published line starts a fresh packet, while re-reading or confirming a still-pending one keeps the original, so the emitted stage costs, capture anchor and `debounce_ms` start all describe the same occurrence. `TrackedEmission.first_seen` and `TrackedEmission.timing.captured_at` are the earliest such capture among the not-yet-published lines the run carries, and `TrackedEmission.timing` is that same tick's packet — a run anchored to a new speaker's line never inherits a long-published companion's much older timing or a later confirmation tick's stages. Pending-short flushes on replacement/disappearance carry the withheld line's stored packet, so they cannot report zeros after `NoText` drops the ROI-wide cache. Tracked emissions carry line lifetimes directly to session playback history; joined emissions retain the shared `EmissionGate` ring.

### Multi-line ROIs

A ROI opts in via `gr_core::RoiPreset::multi_line`, and that single field picks
Stage 7's mode in both the live inference task and the sync dev preview:

- **`None` (default)** — the historical path: every kept line is joined into one
  string, fed to the per-ROI `SubtitleFsm`, and emitted with `lines: []`. Byte
  identical to before this feature existed; the existing test suite is the guard.
- **`Some(config)`** — `sort_reading_order` → `SubtitleDebouncer::track` → one
  emission per settled run. `DetectedSubtitle.text` is the run's join and
  `DetectedSubtitle.lines` carries its individual lines, which is what lets the
  session pump fall back to `gr_core::segment_lines` when the pack does not
  recognise the join. Both modes then go through the same `gate_emit` ring.

**The sync dev preview is deliberately stateless for tracking.** A preview frame
is a *still, not a stream*: the operator re-runs it after every pipeline edit and
clicks `Czytaj OCR` repeatedly, so `OcrPipeline::debounce_timed` builds a fresh
`RoiLineTracker` per call and feeds the frame `max(coalesce_frames, 1) + 1` times, and
skips the 2 s emission ring. Carrying that state between invocations (as the
cached `OcrPipeline` does for the joined FSM, for continuous mode) made the
reported utterance count depend on how often the operator had clicked and on what
the detector produced during earlier edits — which surfaced as the editor
miscounting a wrapped line. The consequence is that the preview reports **exactly
one run** for a fresh frame: every line is new and contiguous. That is the honest
answer, because whether that run is one utterance or several is decided later by
`gr_core::segment_lines` against the pack, which the editor has no access to.
Grouping still goes through the one `RoiLineTracker::observe` the session uses,
so the part that must not drift cannot.

The `last_rec` replay cache holds `Vec<OcrTextLine>` rather than a joined string,
because an `Unchanged` tick must keep tracked lines alive (their `missing`
counters reset) and the joined FSM only needs the concatenation of the same data.

**Matching-strategy pairing:** a multi-line ROI wants `MatchStrategy::wholetext`.
`startswith` was built for subtitles word-wrapped across successive *pages*, and
its 30 s active window deliberately suppresses later detections as
`MatchOutcome::Continuation` — which is exactly what swallowed the second
speaker's line before this feature existed.

### Preview outputs

- `src/preview.rs` — `PreviewTimings { capture_ms, preprocess_ms, phash_ms, ocr_det_ms, ocr_rec_ms, engine_ms, fsm_ms, emission_ms, total_ms, fuzzy_ms, clip_read_ms, engine_play_ms, e2e_ms }` (`engine_ms == ocr_det_ms + ocr_rec_ms` is exposed twice; `ocr_det_ms` + `ocr_rec_ms` are split for the dev preview. `fuzzy_ms` / `clip_read_ms` / `engine_play_ms` / `e2e_ms` are **session-pump** timings that the sync pipeline never runs — they stay `0.0` here and do **not** join the `total_ms` sum). `PreviewTimings::early_exit`, `recognition_skipped`, `full` are the three constructors used by the sync pipeline. Also `PreviewImages { preprocessed, det_crops }` (intermediate images filled progressively as the pipeline advances; production passes `None` → no cloning, dev preview passes `Some` to collect Stage-2 + Stage-4a outputs) and `RecognizeOutcome { lines, recognized_raw, rejected_text?, rejected_confidence?, rejected_reason?, diagnostics, signal_evaluation?, timings }` (`lines` is one entry per **emission** — for a multi-line ROI that is a whole run carrying its joined text, so the preview shows exactly what the live session would hand the pack). `diagnostics` is a `FrameDiagnostics` (`src/preview_diagnostics.rs`): the `FrameVerdict` naming the stage that decided the frame (signal mask, no detection, all crops filtered, all lines rejected, emitted, awaiting `stable_frames` confirmation via `SubtitleDebouncer::fsm_status`, already emitted, emission-ring duplicate, no transition) — always filled, it is cheap — plus, only when preview images were requested, a `LineDiagnostic` with a `LineVerdict` (and the threshold it missed) for **every** detected line in reading order, including lines the appearance/colour rules removed before recognition (all of them are read in one batch on the preview path; `recognize_one` still reads only the first). A crop-signature replay reports the previous recognition's line verdicts with `recognition_replayed`. `signal_evaluation` is the full signal-mask scan, preview only.
- `src/line_filter.rs` — also `sort_reading_order(&mut [OcrTextLine])` (top to bottom by `bbox[1]`, then left to right; lines without a bbox keep their relative order and sort last). Run **only** on the multi-line path, and **after** the gates so the rejected-line sample still reports the first failure in the order the gates saw it. Joined mode never calls it, so its output is byte-identical to before. Multi-line tracking needs it because run grouping and playback order are both defined by what is above what, and the detector's emission order carries no such guarantee.
- `src/line_filter.rs` — `filter_lines_by_gates(lines, &PipelineSettings, &RoiPreset, image_w) -> FilteredLines { kept, rejected? }` — center-line spatial gate → row-fragment merge → Stage 5 speaker-label text rules (`RoiPreset::speaker_label_rules`: inline prefix per line, then `line_filter/name_line.rs` folds a separate top name line into the next line's `text_unstripped`) → Stage 6 length + confidence gates, evaluated in one pass; every rejected line is reported with its cause, and the live inference task logs each at debug level. The single source of truth shared by the dev preview and the live inference task. `FilteredLines { kept, rejected: Vec<RejectedLine> }` (every rejection in gate order; `first_rejected()` is the old single sample) / `RejectedLine { text, confidence, bbox, reason }` / `RejectReason { CenterLine, TooShort, LowConfidence, SpeakerColor }` are its output types; the reason rides the IPC boundary so the preset editor can name the gate that dropped a line. **`image_w` must be the width of the preprocessed image detection ran on** — see `center_line_filter.rs`.
- `src/center_line_filter.rs` — `keep(bbox?, &CenterLineFilter, image_w) -> bool`, the spatial predicate behind the `gr-core::CenterLineFilter` bands. A line survives if it overlaps any enabled band, using gr1's inclusive rule `bbox_left <= band_right && bbox_right >= band_left`. **Coordinate space:** bboxes come from `DetectedCrop`, produced from the image *after* the ROI's preprocessing, so `image_w` is the prepared image's width — never the ROI's on-screen width, which would mis-scale every band on a ROI carrying a `Resize`/`Scale` step. Keeps the line when the filter is inactive, the bbox is missing, or `image_w <= 0`.

### Pipeline

- `src/pipeline.rs` — `OcrPipeline { detector, recognizer, debouncer, settings, gate_state, stats, last_rec }`. Runs the same shared gate functions as the live path, with **no hold gate**: a preview frame is a still the operator re-runs after every pipeline edit, so it must always show what detection really reads rather than a replayed cache. (That is `hold_gate` with a `max_skips` of 0, which is a no-op, so the call is simply omitted; `post_detect_gate` still maintains the anchor so both paths keep the same state shape.) `recognize_one(roi, crop)` runs Stages 1–8 synchronously and is the wrapper that calls `recognize_one_with_timings`. `recognize_one_with_timings` returns a `RecognizeOutcome` carrying the per-stage wall-clock durations consumed by the dev preview. Tests use `MockDetector` / `MockRecognizer` / counting wrappers.
- `src/pipeline_cache.rs` — `PipelineCache` (process-global dev tool cache keyed by `PipelineKey { preset_id, roi_name, settings_fingerprint }`). `get_or_create(key, build)` returns an `Arc<Mutex<OcrPipeline>>` that survives across calls so per-ROI FSM + emission state is reused in continuous mode. The fingerprint is an FNV-1a mix of the four settings fields plus an FNV mix of the `MatchStrategy` discriminant; strategy switches therefore evict the cached debouncer so a stale instance never silently misses typewriter reveals. No LRU eviction (out of scope). Re-exported at the crate root.

### Async provider

- `src/capture_task.rs` — `run_capture_task` + `SharedCaptureList = Arc<Mutex<Arc<[(String, RoiSpec)]>>>`. Sleep-per-iteration (not `interval`) so adaptive cadence is re-read before every tick; a confirmation request cuts the wait to `CONFIRMATION_GAP` after the previous capture; capture runs under `spawn_blocking`, calls `capture_target_regions` exactly once for every target kind, then zips ordered images back to ROI names. Latest-wins via `raw_tx.try_send`. Each tick takes one monotonic `Instant` before capture; it rides `RawRoiJob`/`CookedRoiJob` to the inference task as the frame's capture time. The blocking capture call enters the caller's span (`Span::current().in_scope`), because the blocking pool does not inherit it; without that, backend session creation, tier demotion and frame-stall events never reach the per-session log. `capture_task/span_tests.rs` pins this. Create the scoped capture handle lazily on the first active tick and share its `Arc` with `spawn_blocking`. An empty ROI list releases it. Cancellation must leave an outstanding read alive until it returns. See `capture_task/lifetime_tests.rs`.
- `src/preprocess_task.rs` — `run_preprocess_task` (preprocess-and-gate task body) + `PreprocessTaskDeps` (bundles pipelines, gate state, detector slot, preset map, cadence, cooked channel, shutdown, stats). Every surviving tick sends a `CookedRoiJob` (never a silent drop); the `send_cooked` helper handles `try_send` failure logging.
- `src/recognition_timing.rs` — `RecognitionTiming { captured_at, recognized_at, capture_ms, preprocess_ms, detect_ms, recognize_ms }`: one recognition tick's monotonic packet. `recognized_at` is stamped after the stages complete, so the session's `debounce_ms` (emission − `recognized_at`) is disjoint from the reported stage costs and `e2e_ms >= debounce_ms + stages`. `RecognitionTiming::unmeasured` preserves the capture anchor with zero costs for the sync preview/tests.
- `src/inference_task.rs` — `run_inference_task` (inference task body) + per-ROI `last_stage_timings: HashMap<String, RecognitionTiming>` from the tick that last actually recognized, so an eventual emit — possibly several `Unchanged` ticks later — reports real costs instead of zeros + `emitted_stage_fields` (pure helper mapping `Option<RecognitionTiming>` + `emitted_at` to the five `DetectedSubtitle` timing fields; `debounce_ms = emitted_at − recognized_at`). A joined ROI additionally keeps `candidate_timings`: the **first** recognizing tick of the current FSM candidate. It is replaced on `FsmTransition::Clear` (a different line starts a new candidate) and dropped on `NoText`/unreadable frames, but left alone when OCR merely re-reads the same pending candidate, so `captured_at`, the stages and `debounce_ms` cannot rewind. `src/inference_task/timing_regression.rs` drives the real task over its channels with real scripted waits to pin A→B disjoint debounce, re-read stability, replacement/clear/unreadable isolation, separate tracked-line anchors, short confirmation, pending-short replacement and disappearance flushes, and grouped-run timing.
- `src/provider.rs` — `OcrSubtitleProvider` orchestrates the three tokio tasks and implements `gr_core::OverlayRoiSource`; `active_specs()` snapshots the activate-time `(name, RoiSpec)` capture list and becomes empty on `deactivate`. Holds `capture`, `detector`, `recognizer`, `settings`, `status_tx`, `shutdown_tx`, plus activate-time-resolved `active_preset`, `pipelines`, `rois`, `capture_list`, `gate_state`, `capture_target`, `capture_info`. Public surface: `new(deps)`, `status()`, `subscribe()`, `update_settings(settings)`, `set_settings(settings)`, async `target_info_for(target)` (runs `ScreenCapture::target_info` on the blocking pool — a capture card opens the device there, and the app's two async workers must stay free for commands such as `stop_session`), `set_capture_target(target, info)`, `capture_target()`, `activate(preset)` / `activate_with_target(preset, target)`, `deactivate()`, `update_roi_rect(name, rect, geometry)`, `run(sink)`, `shutdown()`. `run` logs `info!("OCR capture started", capture_target, width, height, roi_count)`, then calls `ScreenCapture::log_session_diagnostics` once on the blocking pool inside the session span. Only the capture task and the 15 s sampler are spawned with `.in_current_span()` (`tokio::spawn` does not inherit spans): capture-backend events and the rolling windows reach the per-session log, while preprocess/inference stay out of it because their developer-mode diagnostics fire per frame and would swamp the file players send. Activation stores `(name, roi.spec())` and seeds `capture_info` by resolving the actual requested target, with zero dimensions only as the fail-soft pre-prepare fallback. `update_roi_rect` is the live-session counterpart to `activate_with_target` — the overlay's interactive ROI-edit mode (`gr-tauri`'s `roi_edit` module) calls it after a drag commits, so the running capture region moves without a session restart: it mutates the named ROI inside `active_preset` in place, then re-derives `rois`/`capture_list`/`capture_specs` from that preset exactly like `activate_with_target` does — same derivation, minus the pipeline/gate-state/capture-target resets a fresh activation needs — and drops the ROI's hold-gate ink fingerprint (`gate_state.remove`) since it described pixels under the *old* rect. `run`:
  - **Capture task** — sleep-per-iteration + `select!` shutdown so adaptive cadence is re-read before every tick. Per tick, inside `spawn_blocking`, exactly one `capture_target_regions(&info, &specs)` call runs against the shared capture engine for primary, named-monitor, and window targets alike. `RoiSpec::to_pixels` is the common projection; the concrete adapter derives the session key from `info.target`, so non-primary monitors cannot accidentally reuse the constructor-time primary key. Returned images remain in spec order, are zipped to ROI names, and are forwarded as latest-wins `RawRoiJob`s.
  - **Preprocess-and-gate task** — `raw_rx.recv()`. Per-ROI preset data (`Arc<RoiPreset>` map + compiled pipelines) is resolved once at activate-time, so the per-frame cost is a map lookup + `Arc` clone (no preset lock, no `signal_detection` clone). Gate: signal-mask gate (when the ROI configures `signal_detection`; below the floor or above a signal's ceiling ⇒ `NoText` and the crop-signature anchor is dropped so a reappearing identical subtitle always re-detects). Survivors then meet the **hold gate** on the still-raw crop — "does the ROI still carry the same subtitle-coloured pixels, in the same places, as the frame detection last ran on?", a sub-millisecond scan whose match sends `CookedPayload::Unchanged` and skips preprocessing and both models. That is what stops a subtitle held for 5-10 s from paying full price on every tick. Otherwise the same raw profile becomes eligible for anchoring. Move the crop into preprocessing, or use `Pipeline::input_from` if colour rules still need the original pixels. Follow with **detection** (owned here; `spawn_blocking`, single-threaded model) → crop-signature gate. The crop-signature gate skips recognition (sends `CookedPayload::Unchanged`) when the detector's output matches the previous frame — same text over a moving background. `cooked_tx.try_send(CookedRoiJob { name, payload, prepared_w, captured_at, capture_ms, preprocess_ms, detect_ms })` — the `*_ms` fields thread each stage's timing forward so the inference task can log all stages in one line (the tasks no longer log per-stage). `prepared_w` is read off the prepared image *before* it moves into the detection closure and carries the bbox coordinate space forward to the inference task's center-line gate; the early `NoText` sends pass `0`, which the gate treats as "cannot evaluate".
  - **Inference task** — `cooked_rx.recv()`. Owns the recognizer + a `SubtitleDebouncer`. Runs `recognizer.recognize` under `spawn_blocking`, then the shared Stage 5–8 tail — `filter_lines_by_gates` (strip + per-line gates), join, `SubtitleDebouncer::decide` (FSM + emission gate) — then, only on an actual `Emit` + passed dedup gate, `sink.emit(DetectedSubtitle { … roi_name, captured_at, capture_ms, preprocess_ms, detect_ms, recognize_ms, debounce_ms })`. There is **no per-tick perf log** here — a `last_stage_timings: HashMap<String, RecognitionTiming>` cache (mirroring the existing `last_rec` text cache) remembers the stage costs from the tick that actually ran recognition, keyed by ROI, so that when the FSM eventually emits (possibly several `Unchanged` ticks later, once the candidate stabilizes) the real costs are attached instead of that tick's own zeros. A second per-ROI `candidate_timings` cache holds the **first** recognizing tick of the joined FSM candidate; `debounce_ms` starts at that tick's `recognized_at` and ends at `emitted_at`, so it is disjoint from the stage costs, and re-reading the same pending candidate does not reset it. A tracked multi-line run instead carries `TrackedEmission.timing` from the same earliest pending occurrence as `TrackedEmission.first_seen`. `sink.emit` also stamps `emitted_at`, the provider→pump handoff used for the session's queue metric. All of it surfaces in the **one** `debug!("session pump perf", …)` line the session pump logs per detect+play (`gr-session/AGENTS.md`), not here — this crate only threads the numbers through `DetectedSubtitle`. The capture task's monotonic `Instant` is threaded through `RawRoiJob`/`CookedRoiJob` unchanged, so nothing is reconstructed from epoch milliseconds. Because det and rec are separate model instances in separate tasks, detection of frame N+1 can overlap recognition of frame N.
  - Shutdown: `watch::Sender<bool>` shared by all three tasks. `shutdown()` flips the bit; `run()` joins the tasks.
  - Phase E wiring: `activate(preset)` is a `Primary` shortcut around `activate_with_target(preset, target)`; `set_capture_target(target, info)` and `capture_target()` give the session a way to pin the target at start time (via `SubtitleProvider::prepare` on the adapter, called by `GameSession::start`).

### Adapter

- `src/lib.rs` — module map + `OcrSubtitleProviderAdapter` implementing `gr_core::SubtitleProvider`. `prepare` resolves fresh `CaptureTargetInfo` via `inner.target_info_for(capture_target)` and surfaces failures as `SessionError::CaptureTargetInvalid` before pinning the target/info pair. `stop()` flips the provider shutdown watch.

## Public API

```rust
use gr_ocr::{
    NoopCapture, MockDetector, MockRecognizer, OcrSubtitleProvider, OcrProviderDeps,
    ProviderStatus, OcrSubtitleProviderAdapter, OcrError, OcrTextLine,
    SharedDetector, SharedRecognizer,
};
use gr_ocr::capture::ScreenCapture;

let (status_tx, _) = tokio::sync::broadcast::channel(16);
let detector: SharedDetector =
    Arc::new(parking_lot::Mutex::new(Some(Box::new(MockDetector::with_crop_count(1)))));
let recognizer: SharedRecognizer =
    Arc::new(parking_lot::Mutex::new(Some(Box::new(MockRecognizer::new(vec![])))));
let settings = Arc::new(tokio::sync::RwLock::new(gr_core::OcrSettings::default()));
let capture: Arc<dyn ScreenCapture> = Arc::new(NoopCapture);

let provider = OcrSubtitleProvider::new(OcrProviderDeps {
    capture,
    detector,
    recognizer,
    settings,
    status_tx,
});
provider.activate(preset).await;
let adapter = OcrSubtitleProviderAdapter::new(Arc::new(provider));
adapter.run(sink).await?;
```

### Benchmark framework

```rust
use gr_ocr::{
    load_datasets, run_sweep, build_summary, write_csv, write_json, write_markdown,
    BenchConfig, EngineConfig, GridLevel,
};

// Load tweaks/gta3de/ images (with sibling *.txt ground-truth).
let images = load_datasets(&[PathBuf::from("tweaks/gta3de/")])?;

// 433-config full grid (every combination of every axis, incl. baseline).
let configs = BenchConfig::grid(&EngineConfig::baseline(), GridLevel::Full);

let results = run_sweep(BenchConfig {
    images: images.clone(),
    configs,
    warmup: 3,
    iterations: 20,
    models_dir: "resources/ocr-models".into(),
});
let summary = build_summary(
    results,
    &images,
    "2026-01-01T00:00:00Z".into(),
    "2026-01-01T00:01:00Z".into(),
    Some("resources/ocr-models".into()),
);
write_csv(&summary, "target/run.csv")?;
write_markdown(&summary, "target/run.md")?;
write_json(&summary, "target/run.json")?;

// Identifies the Pareto frontier and the best performer whose CER does
// not regress beyond the tolerance.
let pareto = summary.pareto_frontier();
let best = summary.find_best_without_loss("baseline", 0.05); // 5% CER slack
```

The `run_sweep` API is gated on `feature = "mnn"` (it constructs `MnnDetector` /
`MnnRecognizer` internals); the data types + `load_datasets` / `validate` /
`write_csv` / `write_json` / `write_markdown` are always available so the
dev UI can consume the framework without the heavy `mnn` build.

### CLI runner (the primary benchmark tool)

`cargo run --release -p gr-ocr --example ocr_bench --features mnn -- [FLAGS]`

Flags:
- `--images <dir>` (single dataset, legacy) or `--datasets <dir1,dir2,...` (multi-game)
- `--mode ofat|quick|full` — 14 / 73 / 109 configs respectively. None sweep `thread_count=1`, `batch_size=1`, `enable_batch=false`, `target_height=64`, or `max_side_len=320` — still legal values via `--custom`.
- `--custom <json>` — replace the sweep with a JSON Vec<EngineConfig>
- `--iter <n>` / `--warmup <n>` — iterations per (combo, image) / warmup before measurement
- `--out <dir>` — output directory (default `target/ocr-bench/`)
- `--tolerance <0.0..1.0>` — relative CER tolerance for "best without accuracy loss"
- `--baseline <name>` — which config is the baseline (default `"baseline"`)
- `--print-top <n>` — how many top performers to print at the end
- `--quiet` — suppress per-combo progress lines

Output to `<out>/run-<timestamp>.{csv,md,json}` plus stdout progress + top-N +
Pareto frontier + best-without-loss winner. Multi-dataset support is in place;
loading each game's tweaks directory and prepending its basename to image
names lets the same sweep aggregate across games for a single best config.

## Engine load extension

`MnnDetector` and `MnnRecognizer` expose `load_with_options(models_dir,
InferenceConfig, DetOptions | RecOptions)` in addition to the
production-default `load(models_dir)`. The benchmark framework is the only
consumer; production callers continue to use `load`. `MnnRecognizer` stores
`rec_options.target_height` as a `MnnRecognizer::target_height` field so
the `recognize` impl reads it per call rather than the load-time `rec_options()`
helper, which makes `target_height` sweep-able without reloading the model.
`thread_count`, `max_side_len`, `score_threshold`, `batch_size`, and
`enable_batch` DO require a model reload per change (oc-rs only honors them
at `from_file` time).

## Runners

- `examples/ocr_bench.rs` — CLI runner. `cargo run -p gr-ocr --example
  ocr_bench --features mnn -- --images <dir> --out <dir> --iter <n> --warmup <n>
  [--custom <json>]`. Default image set is `tweaks/gta3de/`; default output
  dir is `target/ocr-bench/`. Resolves models the same way the dev preview
  does (`resources/ocr-models/` checked from the workspace root).
- `tests/benchmark_smoke.rs` — 14 unit tests that exercise `load_dataset`,
  `validate`, `EngineConfig::default_ofat`, `write_csv`, `write_markdown`,
  `BenchSummary::aggregated`, and the tweaks dataset loader. No MNN
  dependency (always compiled, works with or without `--features mnn`).
- `crates/gr-tauri/src/commands/dev_preview/ocr_bench.rs` — Tauri command
  `dev_ocr_bench` consumed by the dev UI at `/developer/ocr-bench`. Wraps
  the same `run_sweep` core in `spawn_blocking`; emits `OcrBenchProgress`
  events for the UI progress bar; surfaces errors via `DevError` (no
  `SessionActive` collision — the command refuses to run while a session is
  active).

## Dependency notes

- `image = "0.25"` (with `png` feature) — used for `DynamicImage`,
  `RgbaImage`, `GrayImage`, `FilterType`. The `png` feature is enabled
  everywhere (not just `mnn`) because `load_dataset` decodes the
  tweaks PNGs.
- `serde = "1"` and `serde_json = "1"` — JSON for preset parsing + report
  serialization.
- `tokio = "1"` — used for `mpsc`, `watch`, `broadcast`, `RwLock`,
  `time::interval`, `task::spawn_blocking`.
- `parking_lot = "0.12"` — used for the engine mutex (inside
  `OcrSubtitleProvider`) and for `Mutex` wrappers around non-`Send` capture
  handles when needed.
- `specta = "=2.0.0-rc.25"` — pinned to match `gr-core`.
- `uuid = "1"` — reserved for future pipeline-trace ids; not yet wired
  through the public surface.
- `rapidfuzz = "0.5"` — Indel ratio similarity shared by FSM and emission
  gate.
- `sysinfo = "0.32"` (optional, behind `feature = "mnn"`) — process CPU% +
  RSS sampling in the benchmark driver. Only linked when the benchmark is
  compiled, so the default build stays slim.
- `png = "0.17"` (dev-dep) — used by the smoke test to write a 1×1 PNG
  when it needs a real file on disk for `image::open`.
- `ocr-rs = "2.3.2"` (optional, behind `feature = "mnn"`) — wraps the
  MNN runtime used by `MnnDetector` / `MnnRecognizer`. With no
  `mnn-static` / `mnn-dynamic` / `build-mnn-from-source` feature set,
  ocr-rs downloads its own lean prebuild from `zibo-chen/MNN-Prebuilds` on
  first build (CPU only — no GPU backends). Pulls in `bindgen`, `cmake`,
  and `cc` at build time, so the workspace default build stays slim. Build
  with `cargo build -p gr-ocr --features mnn` (slow first build) and
  `cargo test -p gr-ocr --features mnn` for the integration tests.

The `mnn` Cargo feature is declared and wired: `[features] mnn = ["dep:ocr-rs"]`. `MnnDetector::load(models_dir)` and `MnnRecognizer::load(models_dir)` are the only entry points that touch `ocr_rs`. Model files are expected at `<models_dir>/det.mnn`, `<models_dir>/rec.mnn`, `<models_dir>/keys.txt`. The composition root in `gr-tauri` resolves `models_dir` to `<resource_dir>/ocr-models/` (production) or `CARGO_MANIFEST_DIR/../../resources/ocr-models/` (`#[cfg(debug_assertions)]` dev path) and lazy-loads both models into the shared singleton slots on first use.

## Platform-specific capture

`gr-ocr` defines `ScreenCapture` (Send + Sync + Debug) but does **not** implement platform capture. The Windows implementation lives in `gr-os-windows::capture::WindowsCapture`; its trait methods resolve target info and derive the `SessionKey` from each call's `CaptureTargetInfo.target`, then project `RoiSpec` batches with the same live geometry passed to `engine.capture_resolved_rois`. The constructor's key/dimensions remain only for direct `capture_full()` preview/picker use. The engine's tier ladder (WGC → DXGI → GDI) handles backend selection, persistent sessions, idle reaping, target-gone detection, tier demotion on failure, and D3D device-lost rebuilds behind the trait. Each Windows OCR task holds one lease for its current engine key and releases it on target change or task exit. Unscoped preview calls use autonomous idle expiry.

## Adding a new pipeline stage

1. Add the variant to `gr_core::PreprocessingStep` (`crates/gr-core/src/preprocessing_step.rs`).
2. Add the `ImagePreprocessor` impl in `gr-ocr/src/preprocess.rs`.
3. Map the variant in `Pipeline::from_steps`.

## Adding a new gate stage

1. Add the new counter to `GateStats` in `gr-ocr/src/gate_stats.rs` (so it shows up in the session summary *and* the rolling window).
2. Add the stage logic to the relevant gate in `gr-ocr/src/gates.rs` (so the sync `OcrPipeline` and the async provider share it).
3. Add a unit test in `gates.rs::tests` exercising both the pass and the skip path.
4. Make sure any new "NoText" verdict clears the `RoiGateState` anchors via `state.clear_anchors()`.
5. Make it disable-able from `OcrSettings`, and make every ambiguous case answer "changed". A gate that can skip a real change is not worth the CPU it saves — see the no-miss argument in `gates.rs`.

## Logging

The provider emits `tracing::debug!` for detection/recognition failures and per-ROI errors. The capture task never logs per tick: dropped ROI jobs (latest-wins) and failed captures are counted in `StagePerf` (`dropped_jobs`, `failed_captures` in the `ocr stage perf (rolling window)` line), and a failure run logs only its first error and a `capture recovered` line with `failed_ticks`. The two 15 s rolling windows (`ocr stage perf`, `ocr gate stats`) are `debug!` (developer mode); the shutdown summary stays `info!`. The session log must stay small over hours of play: log once per state change or per window, never per frame, in anything that runs inside the session span. Besides that, plus `tracing::info!` for engine-load state changes. `MnnDetector::load` / `MnnRecognizer::load` each emit a `tracing::info!(?models_dir, …, "loading …")` line that surfaces the resolved paths when troubleshooting missing-model errors. `GateStats::log_summary` emits one `tracing::info!("ocr gate stats (session summary)", …)` line on graceful shutdown. Add `RUST_LOG=gr_ocr=debug` for verbose output.

Every `pre_detect_gate` verdict emits its own `tracing::debug!` with `roi` + `decision = "<gate name>"` plus the gate-specific context so a missed subtitle can be traced to the exact gate that dropped the frame — not just the session summary counter. The `signal_mask_fail` NoText path logs at this level.

## Multi-line identity and replay regression guards

The tracker reserves all exact text matches across a frame before claiming fuzzy matches. This prevents a similar earlier row from stealing the identity of a line that moved upward. Each tracked line owns an allocation-identity token (`Arc<()>`), carried in `TrackedEmission.line_lifetimes` and forwarded by the live inference task into `DetectedSubtitle`. Tokens survive OCR changes, vertical movement and the forget grace window; forgetting or clearing creates a fresh identity. The session uses these tokens to suppress replays independently for every visible line, including mixed new/re-read runs. Regression tests cover similar rows moving upward at forget windows 1/5/60, reservation before fuzzy matching, and lifetime expiry.

## Recognition dropouts versus disappearance

Detected crops with no accepted recognition are inconclusive, not NoText: both pipelines discard the recognition replay cache but leave debounce history intact. Signal-mask failures and genuinely empty detections still age the disappearance window. A changed FSM candidate that had already published retains history across short empty streaks, and a returning multi-line reading can fuzzy-claim its lifetime within the forget grace; changed readings still reach the pack, so a different resolved entry plays. Exact matches retain whole-frame priority.

The live multi-line path bypasses the text/time emission ring: tracker lifetimes and the session arbitrate duplicates. Joined mode clears its ROI ring on a first reading after confirmed disappearance, allowing immediate identical greetings. Tests in inference_task/dropout_tests.rs exercise both modes with unreadable crops, detector misses and repeated greetings; pipeline/tests/recognition_dropout.rs guards the synchronous path. No additional text-memory timeout is introduced.

## Speaker labels

Text rules (colon, bracket, custom templates, separate name line) run in `filter_lines_by_gates` and always keep the pre-strip reading in `OcrTextLine::text_unstripped`; the session arbitrates against the pack. The name-line fold runs **before** the length gate, so a short name such as `Ai` reaches the session's pre-strip reading instead of being reported as too short. A legacy ROI (`strip_speaker_prefix: true`, no `speaker_label`) runs only the unchanged colon rule.

The colour rule (`src/speaker_color.rs`, `split_by_color`) runs on detected crops **before recognition**, right after the center-line crop gate, in both `preprocess_task.rs` and the preview `pipeline.rs`. It reads the **raw** capture (preprocessing destroys colour): the live task keeps the raw crop alive only when the ROI has an active colour rule. Boxes are scaled from preprocessed to raw space by the width/height ratio — exact for every step but `rotate`, which `RoiPreset::validate` rejects in combination. A line is dropped when `keep` colours cover less than `min_ratio` of its box, or when `drop` colours reach `min_ratio` and outnumber dialogue pixels. With `trim_inline_labels`, a leading label-coloured run (≥ half the line height wide, ending before 60% of the width) is cut from the crop image and box at the midpoint of the gap before the first dialogue column; label-coloured columns within `height/6` of the first dialogue glyph are its anti-aliasing and are ignored. Dropped crops never reach recognition in the live path; the preview recognizes the first one to report `SpeakerColor` with its text.

## Line appearance

`src/line_appearance.rs` evaluates `RoiPreset.line_appearance` on detected crops **before recognition**, after the center-line crop gate and before the speaker colour rule, in both `preprocess_task.rs` (`split_by_appearance`) and the preview `pipeline.rs` (which recognizes the first dropped crop to report `RejectReason::LineAppearance`). Like the speaker colour rule it reads the raw crop (kept alive when `RoiPreset::needs_raw_colors`), with boxes mapped through the shared `src/line_pixels.rs` helpers (`Region`, `border_median`, `is_ink`, `matches_any`, `raw_scale`). Conditions in order: letter height as a share of the ROI, background, then the share of ink pixels (differing from the ring median by more than 64 on a channel) matching a text colour. The background condition passes when at least half (`BACKGROUND_MIN_SHARE`) of the box's non-ink pixels match a box colour, and a pixel matching a box colour never counts as ink. It does not compare one ring colour: a detector box pads its text, and with the text near the edge of a tight, often translucent subtitle box the ring lands on the scene (a `55/55/78` backdrop over a dark street read `57/53/60`, and a red wall would read red). Between the glyphs the box stays the majority, while text painted straight on the scene has none of it. Everything is relative to the line's own background and the ROI height, so resolution and HDR/SDR exposure shifts do not move the verdict; capture always hands over 8-bit SDR (Windows tone-maps HDR itself, Linux compositors do it before the portal stream). `inspect_boxes` returns a `LineMeasurement { ink_color, ink_share, background, height_ratio }` per box for the preset editor's "Ucz z tej linii" (`background` is the median of the non-ink pixels, the colour between the glyphs; `ink_color` is the average of the most populated 16-level RGB bin; `ink_share` is counted within `LEARN_INK_TOLERANCE` = 48, the tolerance the editor gives a learned colour). Unit tests (`src/line_appearance/tests.rs`) cover a plate beside boxed subtitles, outlined unboxed subtitles on a bright scene, height, 1×/2× resolution, a 15% dimmer capture, a padded box past a tight subtitle box on a dark street and a solid red room (each with a control proving the old ring colour fails there). **Letter height** (`src/line_appearance/text_height.rs`) is measured on the ink, never on the detector box: DB's unclip pads a box by `area × ratio / perimeter` (more for a long sentence than a short word), the box is the axis-aligned bound of a min-area rectangle (a long line fitted 1.5° off gains ~25 px), and the ROI edge clamps it, so identical letters straddled a learned range. The row profile of the box's ink (minus the emptiest row, which removes scene texture present in every row) is searched for its densest row inside the middle half of the ink mass, then grown while rows hold at least half the median non-empty core density. Padding, tilt and clamping add only empty rows; accents, descenders and the few ascenders of a lowercase line fall below the bar; two lines merged into one box measure as one line. A solid ink block of N rows measures exactly N, so editor pixel heights stay exact; a box without ink falls back to its own height. `tests/letter_height.rs` pins this with a control per scenario proving the box ruler failed it (short word vs long tilted sentence, ROI-edge clamp, accents/descenders, merged lines, striped scene, larger/smaller text still dropped). `examples/preset_probe.rs` prints each raw line's measurement and verdict — use it on real screenshots before shipping a profile.

## Thresholds authored in pixels

The preset editor shows area floors/ceilings and line heights in pixels of the author's screenshot and stores shares (midpoint encoding, see `src/lib/components/preset-editor/AGENTS.md` **Thresholds in pixels**). The runtime is unchanged; these tests pin that the stored share means exactly the typed pixels to the real gates:

- `tests/pixel_share_vectors.rs` — `tests/fixtures/pixel_share_vectors.json` (shared with `tests/frontend/pixel-share.test.ts`) through `floor_pixels`/`ceiling_pixels`, `MaskTerm`, `signal_mask::passes_fast`/`evaluate` at N−1/N/N+1, and heights through `split_by_appearance`. `tests/editor_encoding/` is the Rust replica of the editor's encoder.
- `tests/pixel_share_sweep.rs` — every height 1..=1440 (+2160, 4320) and a range of ROI areas, with a negative control proving the naive `N/size` encoding loses pixels.
- `tests/pixel_thresholds.rs` — boundaries on one synthetic crop: mask floor, colour ceiling, variant terms, and line height (white letter blocks in boxes padded 12 px, also under a 2× rescale).
- `tests/resolution_invariance.rs` — one preset authored at 1080p decides the same at 720p … 4K and 21:9 for a growing and a fixed-size interface; negative controls show `with_resolution` failing on a fixed interface and `Stretch` failing at 21:9.
- `tests/real_frames_resolution.rs` (`--features mnn`) — `tweaks/metro-exodus` and `tweaks/mafia-2` frames resampled with Lanczos to 720p/1440p/4K read text matching the ground truth as well as at native, and painted-out frames read nothing.

## Detector fragments and speaker-prefix stripping

`line_filter/row_fragments.rs` assembles horizontally disjoint crops whose vertical overlap is at least half the taller box, in left-to-right order, after spatial filtering and before speaker-prefix stripping. This keeps a mid-sentence fragment such as `filtr!` from being stripped as a speaker label and avoids creating new tracked lifetimes solely because one visual row split into boxes. Confidence is character-count weighted; the bounding box is the union. Vertically separate rows and crops without geometry remain separate. Tests reproduce the ANNA readings from session afd75fbc and preserve separate greetings.

## Metro Exodus image regression

`line_tracker/emission.rs` retains the original emission group of each visual line. When a reading changes, its currently visible group companions travel with it as context; otherwise a stable wrapped tail (Metro's `Geigera.`) vanished from every later emission even while OCR kept reading it. Ordinary re-readings never fabricate missing context or bypass coalescing. Short candidates awaiting confirmation retain their observed contiguous run; replacement or disappearance flushes that pending run with its observed companions, so one-capture captions and wrapped replies are not lost. Lines first emitted separately stay separate. Playback identity remains per line, not per group. `line_tracker/tests/reread_context.rs` and the live inference test in `inference_task/dropout_tests.rs` cover this distinction. TRACE `OCR lines before filtering and tracking` records the actual OCR output so emitted subsets cannot be mistaken for detector failures.

`cargo test -p gr-ocr --features mnn --test metro_exodus_pipeline` runs both images in `tweaks/metro-exodus` through the real production models and synchronous pipeline, including signal/spatial/confidence gates. It requires complete wrapped dialogue, removes speaker labels according to the preset, and checks matching against the `.txt` references at the session's 0.85 threshold. It does not validate the contents of an installed voice pack or cross-frame tracking. Keep this preset's RGB input: grayscale, inversion and 2x upscaling did not improve these samples.

`cargo run -p gr-ocr --features mnn --example preset_probe -- <dataset> [preset.json] [subtitles.json]` reports projected ROI geometry, signal counts, raw OCR boxes/confidence, final emissions, rejection reason and reference-text match score. With an installed subtitle index it also reports the nearest actual entry and its score, including misses below 0.85. Unlike `engine_bench`, it applies the actual preset preprocessing and production gates; use it to diagnose preset failures rather than interpreting engine-only CER as a live-pipeline result. Findings for the supplied Metro pack are recorded in `tweaks/metro-exodus/README.md`.

## Synthetic subtitle tracking regressions

`tests/subtitle_tracking.rs` feeds synthetic recognized lines through production line gates, reading-order sorting, `RoiLineTracker`, and StartsWith segmentation. It guards independent stacked speakers with foreign text between them, short captions beside foreign text, repeated unchanged frames, and rejection of low-confidence captions. These tests require no model weights, screenshots, presets, or game-specific fixtures. Cross-frame playback ownership is covered in `gr-session/tests/multiline_replay/`.

## Identity across clipped OCR readings

`line_tracker/claim.rs` retains line identity when recognition clips either end or adds punctuation noise. Existing raw-text similarity and prefix growth remain the fast path; the fallback uses `gr_core::subtitle_fragment_range` with the pack's normalization. Substantial clipping requires `FREE_ALIGN_MIN_CHARS`; shorter normalized readings must start at zero and retain comparable alphanumeric lengths at the configured similarity threshold. This prevents a short greeting after a longer prefix-related reply from inheriting the old greeting history. Exact matches retain whole-frame priority, and absence still expires tokens through the configured forget window. Changed readings are emitted for pack resolution, so a different entry can play on the same lifetime. TRACE `OCR line identity retained after a partial or noisy reading` records recovery decisions. The synthetic tracker-to-session tests are in `gr-session/tests/multiline_replay/ocr_flicker.rs`.

A tracked line retains one preceding distinct raw reading across consecutive frames that pass full-text Indel similarity. Unchanged frames do not overwrite it. When the latest reading fails, this reference can retain identity only when the line was visible in the preceding frame and the latest/incoming lengths remain comparable at the configured threshold. Prefix-only growth and fragment-only recovery clear the reference, preventing an old short greeting from reclaiming identity after a longer reply. This prevents multiple glyph errors in one frame from poisoning the reference and replaying a corrected caption; the threshold remains unchanged. `line_tracker/tests/reading_drift.rs` pins identity through the logged glyph variants and repeated damaged frames. `gr-session/tests/multiline_replay/ocr_flicker/reading_drift.rs` verifies one playback, a distinct reply, and a fresh repeat after disappearance in both OCR matching modes.

## Short boxed OCR candidates

`line_tracker/short_reading.rs` confirms live readings below `FREE_ALIGN_MIN_CHARS` alphanumeric characters for one extra capture when a valid detector box is available. The preview feeds a second cached tracker frame and accumulates ready runs, so a still image stays deterministic. One-word repeated-glyph variants can retain the stronger reading only when box-edge drift fits the configured similarity tolerance and significant punctuation agrees; periods/ellipsis are allowed to flicker, but questions, exclamations and quotes retain pack authority. TRACE `weaker short OCR glyph variant retains the confirmed caption` records these decisions. Text without geometry retains the original behavior. The confirming frame is requested early: after a tracked frame, the inference task asks `CaptureCadence::request_confirmation` while `RoiLineTracker::awaiting_confirmation` is true (unemitted, present, `seen == 1`, short and boxed; never with `coalesce_frames > 0`). The capture task then takes the next frame `CONFIRMATION_GAP` (30 ms) after the previous capture instead of a full `capture_interval` later. On a still caption that frame is usually crop-signature `Unchanged`, so it costs one capture and no OCR. Before this, short captions waited one whole interval (about 250 ms by default), which was the whole of their latency above about 100 ms. Only the timing changed; the confirmation rules did not. `line_tracker/tests/awaiting_confirmation.rs` and `inference_task/confirmation_request.rs` pin the trigger.

`line_tracker/pending_short.rs` publishes a pending observed run before a different candidate replaces it or when it disappears (with `coalesce_frames == 0`). The replacement check runs before any frame row is mutated, preserving the original complete caption even when both a long companion and its short tail change. Contiguous wrapped rows and their observed group companions remain together, so a single-capture caption is neither lost nor reordered. Configured coalescing windows retain their original policy. Keep `gr-session/tests/multiline_replay/ocr_flicker/short_noise.rs` and its boundary tests passing: glyph-count flicker must play one clip, while quote-backs, independent greetings, single-capture wrapped captions and real replies must remain playable.
