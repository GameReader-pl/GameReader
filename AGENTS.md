# AGENTS.md

## Always Read First

- **CONSTITUTION.md** — core design principles and clean code standards
- **@docs/rust-style-guide.md** — Rust style guide; read and always follow it when writing or reviewing Rust code
- **PRODUCT.md** — what GameReader is, its surfaces and who uses each one
- **DESIGN.md** — visual direction of the pack generator ("Instrument bench"); read before touching `src/lib/components/pack-builder/`

## License and public docs

- First-party code is **PolyForm Noncommercial 1.0.0** (`LICENSE`, with its `Required Notice:` line). It is source-available, not open source, so do not call it "open source" in UI copy or docs. New crates set `license = "PolyForm-Noncommercial-1.0.0"`.
- Never add `libayatana-appindicator` (Tauri's Linux tray backend, `tauri/tray-icon` on Linux): it needs the GPL-3.0-only `libayatana-indicator`, which the app's license cannot be combined with.
- The legal notice exists in three copies that must stay identical in meaning: `resources/legal_notice.txt`, `src/lib/components/onboarding-wizard.svelte` and `src/routes/info/+page.svelte`.
- `README.md` is for players and first-time visitors. Developer detail belongs in `docs/development.md`, contribution rules in `CONTRIBUTING.md`, bundled third-party licenses in `docs/third-party.md`.

## Always do at the end

Based on your changes:

- Update all related AGENTS.md files.
- Add any logs with the appropriate log level if you think they are worth adding.
- If your change touched the public API surface (any `pub` item, trait signature, `pub use` re-export, or `///` doc comment), regenerate `cargo doc --workspace --no-deps` from the repo root and resolve every warning. In `gr-core` missing rustdoc is a hard error — see `crates/gr-core/AGENTS.md`.
- Before completing Rust edits run `cargo fmt --all` (pinned toolchain, see `rust-toolchain.toml`); before completing frontend edits run `bun run test:coverage`.

## Rust crate rules

- `src/lib.rs` is a module map only — `mod` declarations and `pub use` re-exports. **Never put code in `lib.rs`.**
- Each type, each public operation, and each concern lives in its own file under `src/`. Split further when a file grows past ~150 lines or mixes more than one concern.
- `impl` blocks for the same type may be split across sibling files when their methods belong to different concerns (e.g. `library.rs` for persistence, `import.rs` for the import flow).
- If you want to add new dependency make sure you add latest version.
- The workspace denies `unsafe_code` and clippy `correctness`/`suspicious` (`[workspace.lints]` in the root `Cargo.toml`). Crates that genuinely need `unsafe` opt out locally with a justification.

## Crate layout

Most crates have their own `AGENTS.md` — read it before changing the crate.

- `crates/gr-core` — pure domain types and allocation-free subtitle matcher state. No I/O. Defines the `SettingsRepository` / `VoicePackRepository` traits (static dispatch), `MatchStrategy` (`wholetext` default / `typewriter`), `HookMatchStrategy` (`exact` default / `wholetext`), the session-resolved `MatchingMode`, and the session ports (`VoicePackLoader`, `LoadedVoicePack`, `AudioEngine`, `SubtitleProvider`, `DetectionSink`, `SessionEventSink`, `AudioDucking`, consumed via `Arc<dyn …>`). `AGENTS.md` documents the voice pack manifest contract, matching indexes, and settings types contract.
- `crates/gr-db` — persistence for application settings and voice pack metadata, backed by the bundled-SQLite JSON document store (`gamereader.sqlite3` under the existing `AppStorage::data_dir()`). Startup removes the old SurrealKV store through a crash-safe, allowlisted reset before seeding SQLite. Legacy database rows are intentionally discarded, but sessions, duck journals, hook runtime files and pack archives stay on disk. All queries/schema/reset live here; `gr-core` stays free of I/O concerns.
- `crates/gr-library` — voice pack persistence + import use case (generic over `VoicePackRepository`) and `ZipVoicePackLoader`, which opens a pack's archive for a session. I/O lives here, not in `gr-core` or `gr-tauri`. Importing reads `manifest.json` (with required `id`, optional `locale`/`description`, and `requirements`), `settings.json` (validated as `VoicePackSettings`), `preset.json`, `plugin.dll`, and the `images/` folder per [`gr_core::pack_layout`].
- `crates/gr-repository` — network side of pack repositories: `ReqwestCatalogFetcher` (repository catalogs) and `ReqwestArtifactDownloader` (pack artifacts, with progress). Implements the fetch/download ports; `gr-tauri` composes it with `gr-library`/`gr-db`.
- `crates/gr-opus` — Ogg/Opus encode + decode over vendored libopus (`modules/libopus`, built by `build.rs`), standardized on 48 kHz mono. Shared by the authoring tool (`gr-devtools`) and the runtime (`gr-audio`) so both use the same codec path.
- `crates/gr-devtools` — developer-only tooling for building and validating voice packs. `pack_validate::validate_pack_dir_with_progress` decodes every `audio/*.ogg` clip in-process via **`symphonia`** (pure Rust, statically linked — no external tool, no Dev Settings configuration) so the wizard catches codec/stream damage a header sniff cannot see; the header-only `validate_pack_dir` (deep pass off) is reserved for the build-time layout guard and unit tests with synthetic Ogg fixtures. Audio import uses `pack_authoring::plan_audio_import` for ID or natural-filename-order pairing against saved subtitle rows, with a bounded preview and fingerprint checked before writes. `pack_authoring::clips` copies `.opus` unchanged unless silence processing is selected; other formats decode via `symphonia`, resample to mono 48 kHz with the pure-Rust `rubato` FFT resampler, and encode through `gr-opus`. Silence processing defaults on for non-Opus and off for Opus; see `crates/gr-devtools/AGENTS.md` and `src/lib/components/pack-builder/AGENTS.md`. `pack_validate` also keeps the folder allowlist and per-entry header sniff for `settings.json`; `pack_builder::build_pack_from_dir` streams the folder into a zip and reports the blake3 hash + size; `pack_authoring` owns wizard folder I/O for `manifest.json`/`settings.json`. The `Generator voicepacka` wizard under `src/routes/developer/pack-builder` is the only consumer. The build command returns the hash directly — there is no separate hashing command.
- `crates/gr-logging` — structured `tracing`-based logging: file-rotated logs under `<app_log_dir>`, per-session JSONL logs under `<app_data_dir>/gamereader/sessions/<id>/session-<id>.log.jsonl` (every `tracing` event emitted inside a `session_id` span is routed to the matching file via `SessionLayer`), panic hook, live developer-mode log-level reload. Initialized first thing in `gr-tauri::run` so setup failures are observable.
- `crates/gr-session` — live game-session mediator: wires a `SubtitleProvider` to an `AudioEngine` over `gr-core` ports and emits `SessionStatus` to a `SessionEventSink`. No platform/I/O/Tauri coupling.
- `crates/gr-update` — Tauri-free app self-update state machine (`AppUpdater`) over the `gr_core::app_update` ports. Checks on its own, downloads and installs only on request. Sources: `gr-tauri` (`tauri-plugin-updater`, NSIS installs) and `gr-os-windows` (Microsoft Store). See `crates/gr-update/AGENTS.md` and `docs/releasing.md`.
- `crates/gr-overlay` — Tauri-free overlay orchestrator. Owns session-only visibility, scene construction, target tracking, content-setting reactions, and transient volume OSD presentation over `gr-core` ports.
- `crates/gr-overlay-external` — dedicated-thread egui presenter (winit + egui-winit + egui_glow + glutin / glutin-winit) for the external overlay mode. Owns the click-through `overlay` window on a separate OS thread; no Tauri webview, no overlay policy lives here. On Linux the window is X11 override-redirect (no WM focus/decorations), click-through via XShape, and re-raised above the game. Native X11 uses it directly; Wayland uses it through XWayland when `gr-os` reports a reachable X display, with winit forced onto its X11 backend (`new_with_xwayland(true)`). If neither is available the overlay is not constructed and the capability reason is surfaced.
- `crates/gr-audio` — concrete `AudioEngine`: `rodio` playback + `sonic-rs-sys` pitch-preserving time-stretch + output-device routing/preference + `AudioDucking`.
- `crates/gr-ocr` — OCR `SubtitleProvider`: capture → preprocess → inference → line tracking/filtering → emission gates, driven by `gr-ocr-engine` (enabled by `--features mnn`; `gr-tauri` enables it by default). Hosts the re-runnable OCR engine benchmark framework in `src/benchmark.rs` — sweeps `EngineConfig { thread_count, max_side_len, score_threshold, batch_size, enable_batch, target_height }` across the `tweaks/` datasets with ground-truth `.txt` sidecars. Three grid shapes via `GridLevel { Ofat, Quick, Full }`; the framework also computes a Pareto frontier + best-without-accuracy-loss winner at a configurable CER tolerance. CLI runner is the primary tool: `cargo run --release -p gr-ocr --example ocr_bench --features mnn -- --mode full --datasets <dirs...>` (or `bun run bench:ocr:full`). Other examples: `preset_probe`, `crop_probe`, `ink_probe`.
- `crates/gr-ocr-engine` — our own detect→recognize pipeline over PaddleOCR's PP-OCR family, in RapidOCR's architecture. Both halves of what is usually hardcoded are swappable: inference goes through the `InferenceBackend` trait (MNN impl behind `--features mnn`; everything else is backend-agnostic and unit-testable against `MockBackend`), and models are described by a `model.json` `ModelManifest` beside the weights carrying normalization, thresholds, geometry, and bucket tables. See `crates/gr-ocr-engine/AGENTS.md`.
- `crates/gr-ocr-mnn` — safe Rust bindings for MNN's CPU inference path, vendored from `modules/MNN` (tag `3.6.2`) via CMake plus a hand-written C ABI shim. Knows nothing about OCR. Built around shape-pinned sessions in a bounded `SessionPool`, which is what keeps MNN's arena from ratcheting. Two MNN behaviours it deliberately works around (shared runtimes, `releaseModel`) are documented in `crates/gr-ocr-mnn/AGENTS.md` — read it before touching that crate.
- `crates/gr-hook` — game-hook `SubtitleProvider` host adapter. See `crates/gr-hook/AGENTS.md` for the architecture; the supporting crates are `gr-hook-abi`, `gr-hook-ipc`, `gr-hook-runtime-{core,x64,x86}`, `gr-hook-injector-{core,x64,x86}`, `gr-hook-plugins-core` and `xtask`, each with its own `AGENTS.md`.
- `crates/gr-hook-plugins-x64/*` — 64-bit game plugins: `forever-ago` (Unity Mono, built on `gr-hook-plugins-core::game_engines::unity_mono`: detours one JIT-compiled managed method and emits every displayed line — no deduplication, no polling), `dispatch` (UE 4.27: centre subtitles through a wildcarded-signature funnel, cutscene lines spoken on their section's progress event so a Sequencer update that crosses several slices cannot replay a conversation; portrait cards through UE4 reflection in `game_engines::ue4`), `well-dweller` (Well Dweller YYC: finds the Scribble entry and caller names through `game_engines::gms2`, then uses the runtime detour service; see its `AGENTS.md` for the update compatibility boundary), plus `red-dead-redemption-2` and `hogwarts-legacy`. Each plugin crate has an `AGENTS.md` and a `manifest.json`.
- `crates/gr-hook-plugins-x86/*` — 32-bit plugins: Unity Mono games (Leisure Suit Larry: Wet Dreams Dry Twice, Wet Dreams Don't Dry, Trüberbrook) on `unity_mono`, and `a-new-beginning-final-cut` (Visionaire Studio 3.7.1: supplies only the `anb.exe` RVAs/globals; speech + movie subtitle capture lives in `game_engines::vis3`). See `crates/gr-hook-plugins-x86/AGENTS.md`.
- `crates/gr-os` — the single platform facade `gr-tauri` calls: capabilities, `ScreenCapture` construction, target/thumbnail discovery, audio ducking, packaged-storage detection, overlay geometry and the portal selection commands. Target `cfg` selection lives here and in the adapter crates, never in Tauri command bodies. Other targets get explicit unsupported stubs.
- `crates/gr-os-windows` — Windows-only OS integrations (Microsoft Store package detection via `package_local_state_dir`, consumed by `gr-tauri`'s `AppStorage`; WASAPI `AudioDucking`, scoped to the session's capture target via `gr_core::DuckingScope`; screen capture, which captures HDR displays as FP16 and tone-maps them so OCR does not see highlights clamped at SDR white; Media Foundation capture-card capture for `CaptureTarget::Device`); `cfg`-gated with a no-op fallback so the workspace builds everywhere. Exposes `capabilities()` for the facade. See `crates/gr-os-windows/AGENTS.md` for COM lifetime, DXGI frame draining, thumbnail buffer ownership and row conversion tests. Resolve live desktop geometry once per successful capture and keep small ROI batches inline. Live OCR and picker reads share per-target leases. Keep the WGC frame alive through readback and release the session when the last lease ends.
- `crates/gr-os-linux` — Linux portal adapter. Owns the XDG ScreenCast session, its PipeWire remote FD and a dedicated bounded latest-frame consumer thread; converts stride-aware packed RGBA/RGBx/BGRx/BGRA/RGB/BGR/YUY2 to RGBA and exposes the process-wide authorized stream to `ScreenCapture`. Selection is user-triggered, replacing a selection closes the old session, and revocation/stopped streams surface as errors. Also owns the XDG `GlobalShortcuts` backend for Wayland and the session/XWayland detection that gates the overlay. The overlay is an X11 override-redirect window: native X11 uses it directly, Wayland uses XWayland when a real X11 connection succeeds. `--socket=fallback-x11` is not enough in Flatpak because it is withheld when Wayland is present; the shipped manifest grants `--socket=x11`. Hooks, capture cards and ducking report unsupported. See `docs/linux.md` and `crates/gr-os-linux/AGENTS.md`.
- `crates/gr-rapidfuzz` — pure-Rust port of vendored `rapidfuzz-cpp` v3.3.3 (fuzz scorers and edit distances). `gr-core` and `gr-ocr` use this in place of the upstream `rapidfuzz = "0.5"` crate. No runtime dependencies; `#![forbid(unsafe_code)]`.
- `crates/xtask` — build orchestration (`build-hook`, `build-plugins`, `pack-plugin`); see `crates/xtask/AGENTS.md`.
- `crates/gr-tauri` — Tauri commands and plugin registration. Thin composition root that delegates to `gr-library`/`gr-repository`/`gr-db` and assembles the session adapters (`gr-session` + `gr-audio` + `gr-ocr`/`gr-hook` + `gr-os` + `gr-overlay*`). Generates TypeScript bindings and events via `tauri-specta`.

```
gr-core     →  traits + domain types + errors + session ports (no I/O)
   ▲
gr-db         →  SqlSettingsRepository, SqlVoicePackRepository         (impl repo traits)
gr-library    →  VoicePackLibrary<R>, ZipVoicePackLoader               (voice pack I/O)
gr-repository →  catalog fetcher + artifact downloader                 (network I/O)
gr-audio / gr-ocr / gr-hook / gr-rapidfuzz  →  session-port adapters / utilities
gr-os-windows / gr-os-linux  →  platform adapters behind gr-os
gr-opus     →  libopus encode/decode shared by gr-audio and gr-devtools
gr-ocr-mnn  →  safe MNN bindings (vendored, CPU-only, no OCR concepts)
   ▲
gr-ocr-engine  →  detect → recognize over PP-OCR; backend- and model-agnostic
   ▲
gr-ocr      →  consumes it as TextDetector / TextRecognizer
gr-overlay  →  overlay policy over OverlayPresenter / TargetGeometry / OverlayRoiSource
   ▲
gr-overlay-external  →  dedicated-thread egui OverlayPresenter (winit + egui_glow)
   ▲
gr-update   →  AppUpdater: check → download → install over UpdateSource / InstallGate / UpdateStatusSink
   ▲
gr-session  →  GameSession: mediates SubtitleProvider → AudioEngine over gr-core ports (Arc<dyn …>)
   ▲
gr-tauri    →  composition root: repo/lib per call + session commands & tauri-specta events; manages Database + SharedSession
```

## OCR performance checks

- The live signal and hold checks run on the raw crop before grayscale. Keep the single-colour fast path identical to the general RGB rule in every histogram bin. A dropped crop job or a recognition error must force fresh OCR for that ROI without resetting subtitle lifetimes. See `crates/gr-ocr/AGENTS.md` for the release timing diagnostic and queue recovery regressions.

- Keep `gr-session/tests/multiline_replay/ocr_flicker.rs` passing when changing OCR identity or playback history. Clipped/noisy readings must not restart a clip; separate identical greetings and fresh appearances must remain playable while `suppress_last_subtitle_replay` is off (the legacy regression suite runs it off). With the setting on, the new `gr-session/tests/replay_suppression/mod.rs` contract intentionally suppresses a new occurrence of the most recently spoken pack entry. Its `ocr_flicker/reading_drift.rs` child pins correction after consecutive glyph errors that temporarily fail pack matching. The `ocr_flicker/short_noise.rs` child also guards repeated-glyph variants with confidence/box evidence and noisy final-word collisions, including single-capture wrapped captions and punctuation-distinct replies.

- Matching tolerates what OCR really does and nothing else. Lost diacritics, spaces and lookalike shapes (`ł`/`t`, `ą`/`q`) are cheap; every word must still agree with at most one wrong letter (or one swapped pair) and no wrong digit, and only a long line may lose one run of words. Keep `gr-core/tests/ocr_noise.rs` and `gr-session/tests/garbled_readings/` passing, and do not raise tolerance by lowering the 0.85 threshold. See `crates/gr-core/AGENTS.md` (OCR noise).

- Generic continuation regressions live in `gr-core/tests/continuation_pages.rs` and `gr-session/tests/multiline_replay/tail_fragment.rs`. Tail trimming must preserve complete new pack lines, and an older decoy reading must not block the current utterance from claiming its last page. `gr-ocr/tests/subtitle_tracking.rs` covers production gates, reading order, tracking, and segmentation with synthetic lines and no model or game-fixture dependency.

- Tracked-line playback remembers all resolved entries for that lifetime. Keep `gr-session/tests/multiline_replay/quote_back.rs` passing: OCR punctuation flicker between a spoken line and its ironic quote-back must play each clip once, while a fresh appearance remains playable.

- With separate speaker lines enabled, `startswith` uses pack-based partial segmentation before playback; deduplication is per tracked line lifetime. Keep `gr-session/tests/multiline_replay/starts_with.rs` passing when changing matching or grouping so growing mixed-speaker captions cannot replay a clip or hide a reply.
- Later pages can acquire new tracker identities: StartsWith also remembers progress within each resolved utterance per ROI. Keep `gr-session/tests/multiline_replay/logged_pages.rs` passing; a fresh repeat of an opening must still play, while a later fragment of a recent utterance must not restart its clip. Keep `gr-session/tests/multiline_replay/ocr_flicker/short_noise/exact_tail.rs` passing too: an exact standalone-entry match at the end of proven pages belongs to the unfinished utterance, while a fresh short reply after completion still plays. The sibling `short_noise/repeated_tail.rs` covers repeated final words in two-page utterances; only exact whole-word evidence from the consumed page can establish that continuation.

- `bun run kpi:ocr` benchmarks the four-game KPI corpus (`gta3de`, `broken-sword-shadow-of-the-templars-reforged`, `call-of-duty-2`, `mafia-2`) at production's four-thread CPU budget; the baseline records the corpus, so changing that list fails the gate instead of being compared. Re-record with `bun run kpi:ocr:record` after an understood change. The shipped OCR set has 142 dictionary entries and 144 CTC classes for Polish and English on MNN 3.6.2. The current measurements are in `crates/gr-ocr-engine/kpi/baseline.json`.
- Preserve CPU headroom for the running game: evaluate code optimizations at the same worker count, model weights, thresholds, and recognition buckets. Linux MNN builds omit AVX512 by default because its int8 kernels misdecode Polish diacritics on AMD Zen 4/GCC 15; AVX2 is the correct Linux default (`GR_MNN_AVX512=1` only for diagnostics).
- Short tracked lines (fewer than `FREE_ALIGN_MIN_CHARS` alphanumeric characters, boxed) need a second reading. The inference task requests that frame early through `CaptureCadence::request_confirmation`, so it arrives 30 ms after the first capture instead of one `capture_interval` later. Do not turn this back into a tick-bound wait; it was the cause of 250–500 ms short-caption latency. See `crates/gr-ocr/AGENTS.md` (Short boxed OCR candidates).
- Recognition scheduling and CTC search changes must preserve text and confidence. See `crates/gr-ocr-engine/AGENTS.md` and its real-model recognition schedule regression test.

### Speaker labels

`RoiPreset.speaker_label` (optional) removes speaker names without a names file: built-in `colon_prefix` / `bracket_prefix` / `name_line`, author `{name}` templates, and a per-line colour rule evaluated on the raw capture before recognition. Text rules only propose a strip — the pre-strip reading travels to the session and `resolve_speaker_strip` lets the pack decide. Presets without the field keep the legacy `strip_speaker_prefix` meaning exactly (colon rule only); writers keep that boolean equal to "colon pattern on" for older apps. See `crates/gr-core/AGENTS.md`, `crates/gr-ocr/AGENTS.md` (Speaker labels) and the preset editor's **Dialogi** section.

### Line appearance

`RoiPreset.line_appearance` (optional) drops detected lines that do not look like subtitle text, such as a licence plate inside the ROI, before recognition: text colour (share of ink matching), optional background colour, optional height as a share of the ROI. All measurements are relative to the line's own background and the ROI height, so a profile holds across resolutions and HDR/SDR (capture is 8-bit SDR on both platforms; see `docs/linux.md` HDR desktops). Authors learn it in the preset editor with **To jest napis** beside a read line, while **Zbędny tekst** is open. Heights (like mask floors/ceilings) are edited in pixels of the author's screenshot and stored as shares; see the preset-editor AGENTS.md **Thresholds in pixels**.

### ROI interface size

`RoiGeometry::Anchored.ui_scale` (optional, `with_resolution` default | `fixed`) covers games whose UI keeps its pixel size at every resolution: `fixed` keeps the reference crop size around the anchor, so pixel-authored thresholds stay exact. Unset presets serialize and project byte for byte; older apps ignore the field. The preset editor's **Ramka** sets it, offers **Zakotwicz** for Stretch areas (which do not keep shape across aspect ratios), and **Test zrzutów** flags a mismatch from screenshots at two resolutions. See `crates/gr-core/AGENTS.md` and `crates/gr-ocr/AGENTS.md` (Thresholds authored in pixels). See `crates/gr-core/AGENTS.md`, `crates/gr-ocr/AGENTS.md` (Line appearance) and the preset editor's **Filtr wyglądu** section.

### Multi-speaker replay identity

For separate-speaker OCR lines, preserve tracked line lifetimes through detection, deferred matching and segmentation. Row position and the globally last-played clip are not line identities. See the gr-ocr, gr-core and gr-session AGENTS.md regression contracts.

OCR recognition rejection is not subtitle disappearance. Preserve occurrence history through unreadable detected crops and short detector misses; confirmed new occurrences must bypass text-only repeat suppression, including consecutive identical speaker replies. See gr-ocr dropout regression tests. These are tracker-identity contracts; the session-level `SpokenGroup` guard documented above is a separate, user-disableable OCR layer that intentionally quiets a new occurrence of the most recently spoken pack entry.

Detector boxes are not visual-line identities: assemble horizontal fragments before stripping speaker labels. Once the pack resolves a run to one utterance, a known contributing lifetime anchors a replay and newly discovered fragments inherit it; separately segmented speaker replies remain independent.

For Metro Exodus preset diagnostics, use `gr-ocr`'s `preset_probe` example and `metro_exodus_pipeline` real-model regression test. They exercise the preset and production gates against `tweaks/metro-exodus`; engine-only OCR benchmarks do not verify installed-pack matching.

Multi-line re-readings retain currently visible companions from their original emission group. A stable word-wrapped tail must not disappear merely because only the upper row's OCR spelling changed. Per-line playback lifetimes still govern replay suppression; see gr-ocr's live inference context regression.

### Last-subtitle replay suppression

`SystemSettings::suppress_last_subtitle_replay` (global, default `true`, legacy missing-field default `true`) is read once by `gr-tauri` at session start and forwarded to `gr-session`. It is OCR-only: HOOK events do not report disappearance, so their playback is unchanged.

The guard is supplemental to the existing lifetime/history logic. `gr-session/src/game_session/spoken_group.rs` keeps one session-local most-recent spoken group; `run_pump` snapshots it once per detection and compares every resolved segment against that snapshot after `RecentPlay::is_replay` misses. The group stores resolved pack entry ids, so the existing matcher tolerance decides equivalence — never a second raw-text fuzzy comparison. A matching returning companion is suppressed and retained when a mixed group also gets a different entry accepted; a different entry replaces the group; absence, `NoMatch`, clip-read failures and rejected playback never clear it. A new session starts empty. `tests/replay_suppression/mod.rs` covers disappearance/reappearance, fuzzy equivalence, off, mixed separate speakers, genuine new lines, group advance, lifetime retention, reset, unmatched readings, playback failure, HOOK exclusion, and a typewriter deadline match. See `crates/gr-session/AGENTS.md` and `crates/gr-core/AGENTS.md` for the exact semantics.

## Application startup

- Session start reloads the pack author's settings and preset from the installed ZIP through a buffered reader. Keep that read separate from the `.gri` lookup. WholeText and Typewriter share one immutable Indel pattern per scan. StartsWith can return a whole normalized line immediately after active-page handling. See the gr-library, gr-core and gr-rapidfuzz contracts.
- The v5 `.gri` format stores normalized UTF-8 strings and a sorted audio table in checksummed, compressed blocks. Older sidecars rebuild from the installed ZIP on demand and are replaced atomically. The session loader borrows them during decoding and builds a length-ordered index with one-byte codes for up to 255 distinct normalized characters and Unicode scalars for larger alphabets. Always resolve ties by original pack order.

- Session audio-initialization and capture-target preparation failures roll back
  to `Stopped`, shut down audio, and release OCR/provider/pack resources. A busy
  capture card must leave session setup available for retry rather than strand
  the UI in `InitializingAudio` with a Stop button that has no live session.

- The global editable `Pomiń` shortcut defaults to `End`. It skips only the audible clip, immediately advances queued clips, and leaves capture/session/matching history alive. With no current playback it is a no-op. Settings > Shortcuts uses the shared recorder/reset flow; audio-source tests cover queue order, short DSP tails, empty queues, future playback and ducking.
  Its settings row follows the session shortcut and uses the SkipForward icon; this presentation order does not reorder persisted bindings.

- During a session, the persisted `ShowSession` global shortcut (default `Home`) is handled in the native backend even when the game is focused or the main window is not visible (hidden on Linux, destroyed on other platforms). It stops an active session using the shared teardown and opens/focuses `/session`, and never starts an unconfigured session. Native shortcuts hold their keys only during a session and, on Windows, only while the captured game or GameReader is in front; otherwise other programs receive them. Do not register them for the app's lifetime (see `crates/gr-tauri/AGENTS.md`). On Wayland the same action is dispatched from the XDG GlobalShortcuts portal; both paths preserve the one-shot-per-release contract. See `crates/gr-tauri/src/shortcuts/` and its regression tests.
- `/settings/shortcuts` edits the session shortcut using the shared key recorder; reset restores `Home`. Older settings gain the missing action without replacing existing bindings. Frontend regression coverage lives in `tests/frontend/settings-pages.test.ts`.

- There is no splash/loading screen or fixed startup delay. The root layout renders the application immediately; startup is silent — no lifecycle sound assets or chime playback. Only UI clicks and error toasts play SFX, governed by the global SFX settings.
- The native window starts hidden (`visible: false`). The root layout reveals and focuses it after `onMount` + Svelte `tick()`, when the route DOM is mounted. Do not gate this on animation frames (hidden webviews can suspend them), network requests, or fixed timers. The main-window capability grants `core:window:allow-show` and `core:window:allow-set-focus`. This also applies to windows recreated after sessions.
- `src/app.html` includes critical background CSS before `%sveltekit.head%`, using the theme's `--background` once available and `#101113` beforehand. Keep that fallback synchronized with the native `backgroundColor` in `crates/gr-tauri/tauri.conf.json` to avoid a white flash before SPA initialization.
- The main window starts at `session` directly, bypassing the root page's client-side redirect. Recreated windows inherit this URL from the same Tauri configuration; explicit tray navigation can override it.
- The session page reuses settings already loaded (or being loaded) by the global navigation instead of issuing another settings request on mount.

## Tauri ↔ TypeScript bindings

TypeScript bindings for Tauri commands live in `src/lib/bindings.ts` and are generated by `tauri-specta` (built into the `gr-tauri` crate).

- **Regenerate** after adding, renaming, or changing the signature of any `#[tauri::command]` or any type that flows into one: `bun run bindings` (runs the `export-bindings` example of `gr-tauri`).
- The generated file is **committed** so the project builds from a fresh clone without needing cargo first.
- It is excluded from prettier and eslint (`.prettierignore`, `eslint.config.js`) because its formatting is owned by `tauri-specta`.
- New Tauri command types in `gr-core` must `#[derive(specta::Type)]` to be visible in the generated bindings.
- `tauri-specta` is pinned to `2.0.0-rc.25` and forbids exporting BigInt-style integers (`u64`, `i64`, `usize`, etc.). Use smaller integer types for fields exposed to the frontend, or — when the domain genuinely needs the wider integer — keep the Rust type and annotate the field with `#[specta(type = u32)]` so it exports as a JS `number` (e.g. `VoicePack.zip_size_bytes`, which stays `u64` for multi-GB packs).
- Events use `#[derive(tauri_specta::Event)]` + `Serialize` + `specta::Type`, are registered via `collect_events![...]` in `bindings.rs`, mounted with `builder.mount_events(app)` in `lib.rs`, and consumed on the frontend through the generated `events` object.
- Types that never cross a Tauri command boundary (e.g. the catalog `EntryMeta` / `VoicePackEntry` / `PresetEntry` / `PluginEntry` consumed by the in-app `Generator voicepacka` wizard's index-metadata step) still need `#[derive(specta::Type)]` to be exposed to the frontend; wire them up via `Builder::typ::<T>()` in `crates/gr-tauri/src/bindings.rs`.

## Building the installer

Keep the development version synchronized in `package.json`, both root entries in `package-lock.json`, `crates/gr-tauri/Cargo.toml`, `crates/gr-tauri/tauri.conf.json`, the root `Cargo.lock` entry for `gr-tauri`, and `sonar.projectVersion` in both Sonar properties files. The pushed stable tag supplies the release version. Only disposable build checkouts use `bin/check-release.ps1 -Tag vX.Y.Z -Stamp`.

Pushing a new stable `vX.Y.Z` tag in `GameReader-pl/GameReader` publishes automatically using the tag-restricted `Production` environment for Windows signing. See `docs/releasing.md`. Keep a unique `## [X.Y.Z] - YYYY-MM-DD` section in `CHANGELOG.md` on the selected commit (see [Changelog](#changelog)). `bin/release-notes.ps1` supplies Markdown for GitHub and plain text for NSIS. Use `bin/test-release.ps1` with Minisign to rehearse without publishing.

Use `bin/test-nsis-update.ps1` on x64 Windows to build two signed NSIS installers and serve the newer one over loopback. Give the test build its own app identity and signing key. Apply version and updater overrides through Tauri’s CLI.

For the first public import only, `bin/new-public-repo.ps1` validates the newest numbered changelog entry and exports a clean merged main tree into a new local repository with a single parentless commit, GitHub noreply identity and the original submodule pins. Never push private branches, tags or history to the public remote. The public checkout owns all subsequent releases.

`bun run tauri build` produces NSIS and MSI installers under `target/release/bundle/nsis/` and `target/release/bundle/msi/`
(`bundle.targets` is `["nsis", "msi"]`; the NSIS installer installs per-machine
into `C:\Program Files\GameReader` by default). The installed executable is `GameReader.exe`
(`mainBinaryName` is set to `GameReader`). The installer window and uninstaller use
`resources/png/icon.ico`.

A Store (MSIX) install stores data in the package's `LocalState` and copies hook payloads out of `WindowsApps` before injection; never derive app file paths from Tauri's `app_data_dir` directly — use `gr-tauri`'s `AppStorage` (see `crates/gr-tauri/AGENTS.md`).

Microsoft Store packaging uses `crates/gr-tauri/tauri.microsoftstore.conf.json` to select MSI and skip the WebView2 bootstrapper, then `crates/gr-tauri/msix/msi-to-msix.ps1` converts the MSI to MSIX. See `crates/gr-tauri/AGENTS.md` for the build commands.

- **Toolchain:** `rust-toolchain.toml` pins Rust `1.98.0` (with `rustfmt` and `clippy`). Bump it deliberately, never to "stable".
- **Targets:** a bundle build cross-compiles for both `x86_64-pc-windows-msvc` and
  `i686-pc-windows-msvc`, because the hook subsystem ships a 32-bit runtime DLL + injector so
  32-bit games can be hooked. `rust-toolchain.toml` lists both under `targets`, so rustup
  installs them automatically — do not add a manual `rustup target add` step. `xtask` still
  pre-checks each triple and names it in the error, for toolchains rustup does not manage.
- `beforeBuildCommand` is `bun run build && bun run hook:build:release`, so every bundle
  rebuilds the frontend **and** re-stages freshly built *release* hook artifacts into
  `target/hook-resources/hook/` (the path `bundle.resources` reads). This is what keeps
  `hook/runtime/gr_hook_runtime_{x64,x86}.dll` and `hook/injectors/gr_hook_injector_{x64,x86}.exe`
  in the installer and prevents shipping stale or debug-built ones. `xtask` hard-errors if an
  expected artifact is missing, so a failed cross-compile fails the bundle.
- Game hook **plugins are deliberately not bundled** — they are data, delivered inside a voice
  pack or installed from a repository (`bun run hook:build-plugins` builds them). See `crates/xtask/AGENTS.md`.
- Nothing dev-only may live in `crates/gr-tauri/src/bin/`: the bundler ships every non-main bin
  of the app package as an "external binary". `export-bindings` is an `examples/` target for
  exactly this reason.

### Changelog

`CHANGELOG.md` follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/) in Polish:

- `## [Niewydane]` stays on top, even when empty. Add player-facing changes there in the same PR as the code. Skip refactors, tests and CI.
- A release moves those entries to `## [X.Y.Z] - YYYY-MM-DD` with the date of the tag. Versions go newest first, each exactly once. A withdrawn version is marked `[WYCOFANA]`.
- Group bullets only under `### Dodane`, `### Zmienione`, `### Zdezaprobowane`, `### Usunięte`, `### Naprawione` and `### Bezpieczeństwo`, in this order and without empty groups. Do not name groups after features or platforms.
- Every version has a link definition at the bottom: `compare/vPREVIOUS...vX.Y.Z` (the first one `releases/tag/vX.Y.Z`), and `[Niewydane]` compares the latest version with `HEAD`.
- Write bullets as plain text for players, without inline Markdown or links: the in-app updater shows them verbatim. Check with `pwsh -File bin/release-notes.ps1 -Version X.Y.Z`.

## Frontend overview

SvelteKit 3 SPA (`adapter-static`) + Svelte 5 runes + Tailwind 4 on Vite 8, UI language Polish. There is no `svelte.config.js`: `kitConfig` in `vite.config.js` holds the SvelteKit options and `vitest.config.ts` reuses it. `src/lib` is imported through the `#lib/*` subpath import in `package.json`, always with the real file name: `#lib/routes.ts`, `#lib/stores/settings.svelte.ts`, `#lib/components/ui/button/index.ts`. Source layout under `src/`:

- `routes/` — `session`, `library` (`available`, `[packId]/settings/*`, `[packId]/roi`; `installed` only redirects to `/session`), `settings/*` (including `settings/repositories`; the old `/repositories` route only redirects there, keeping its query), `developer/*`, `info`. `routes/+page.svelte` only redirects to `/session`.
- `lib/components/` — feature folders (`library`, `session-wizard`, `session-log`, `pack-builder`, `preset-editor`, `live-ocr`, `launcher`, `settings`, `shell`) plus root-level chrome; `ui/` holds the primitives. Folders with an `AGENTS.md` (`pack-builder`, `preset-editor`, `session-wizard`, `ui/menu`) have contracts to read before editing.
- `lib/stores/` — rune stores (`settings`, `session`, `library`, `repositories`, `pack-overrides`, `voice-pack-details`, `install-actions`, `onboarding`, `recent`, `toast`, `ui-overlay`, `platform`, `shortcut-status`, `overlay-status`).
- `lib/bindings.ts` — generated, never hand-edited. `lib/logger.ts` forwards frontend logs to the backend `log_event` command.

The active session monitor gives the transcript the remaining window height.
The session store keeps the most recent log reference and capture label in local
webview storage so setup can reopen “Ostatnia sesja” after a window recreation.
Log rows come from the native JSONL file. Failed reads keep the last successful
tail and expose a retry. See `src/lib/components/session-wizard/AGENTS.md`.
The session transcript records capture-to-audio-queue latency when the native
pump has a capture timestamp. The log viewer discloses it on each played row.

### Official repository and first run

SQLite startup ensures that GameReader Official is enabled before repository
reads and catalog refresh. The backend supplies the `built_in` flag and rejects
protected mutations. Use that flag for repository controls. Refresh remains
available for built-in sources.

First run requires legal consent before the Polish illustrated quick-start.
The finish screen offers a Library link and persists completion. The guide can
be replayed from Informacje without changing first-run or consent state.
Sound and window behavior remain configurable in Settings.

### Preset editor

The preset editor (dev tool, per-pack ROI route and the generator's preset stage) uses a video-editor layout with no steps: the screenshot fills the centre (area always drawable, zoom and pan) with the "is there a subtitle" answer under it; the right inspector shows the read verdict with its repair button, the read lines and one page of settings; a pages bar below switches Ramka, Obraz, Kolor, Zbędny tekst, Dialogi and shows **Test zrzutów** (with its tally) as an inspector page; the thumbnails show each screenshot's verdict. Area edits can be undone, and leaving with unsaved changes asks first (the generator saves them on leaving the stage). Section copy lives in `editor-sections.ts`. See the preset-editor AGENTS.md.

### Live OCR preview

`/developer/live-ocr` (**Podgląd OCR**) is a workbench in the preset editor's layout: the result scrolls on the left, and the right panel holds every input. That panel contains the run buttons with a status lamp and frame count, then Preset/ROI, Źródło (monitor or window) and Progi (four thresholds, applied from the next frame). The page only composes `src/lib/components/live-ocr/`, and all run state lives in `LiveOcrState`. The result shows any command error, the captured and preprocessed ROI at natural aspect, the pre-gate lines (warning when below the confidence threshold), the emitted line, the reject reason, per-stage timing bars and the detection crops. A **Dlaczego** panel names the stage that decided the frame (`PreviewResult.diagnostics.verdict`, `gr_ocr::FrameVerdict`) and lists every detected line with its `LineVerdict`, the measured value against the threshold it missed, and the preset JSON field or workbench threshold to change; the signal-mask wording reuses the preset editor's `signal-verdict.ts`. Wording lives in `live-ocr-diagnostics.ts`. **Historia decyzji** (`live-ocr-history.svelte.ts`, module singleton `liveOcrHistory`, so it survives leaving the page for the app run) keeps the last 100 decisions with verdicts, line verdicts, thresholds, preset/ROI, signal figures and the ROI capture; consecutive identical decisions collapse into one entry with a frame count. It filters emitted/discarded, hides text-less frames by default, and copies the history as JSON (oldest first, without captures). The Monitor source defaults to the system's primary display (`is_primary`), not the first enumerated monitor.

### Platform capabilities

`src/lib/stores/platform.svelte.ts` (`platformStore`) holds the backend's
`get_platform_capabilities` report. The root layout loads it once; gated surfaces
also call `load()` lazily and share the in-flight request. Every flag is `false`
until a successful report, so a pending or failed read never enables an
unsupported action. `platformStore.overlayReason` carries the backend's precise
`external_overlay_reason`; overlay availability and the session setup note render
it instead of guessing from the OS or from `DISPLAY`. `platform-capability-notice.svelte`
renders the pending/error state with a retry action wherever a control is gated
(session/library/settings, including the pack HOOK page). No
frontend code sniffs the OS: `hooks`, `portal`, `directCapture`, `captureDevices`,
`ducking` and `overlay` are the only capability inputs.

`src/lib/stores/shortcut-status.svelte.ts` (`shortcutStatusStore`) owns the
backend's `ShortcutStatus` snapshot: it calls `get_shortcut_status`, listens to
`shortcuts-status-changed`, and exposes `retryRegistration()` for the real
`retry_shortcut_registration` command. `/settings/shortcuts` renders the aggregate
pending/active/partial/failed/unsupported state and one badge per action without
hiding the saved bindings or the shared recorder/reset flow. A pending or failed
status read is shown as unknown, never as support; saved settings are never
rewritten. A failed event subscription is exposed as a recoverable observation
error, and `refresh()`/`retryRegistration()` re-subscribe before loading a fresh
snapshot, so the visible recovery buttons restore live portal updates without a
page remount. `active_trigger` is the portal's user-readable
`trigger_description`, not a canonical accelerator; only a complete,
unambiguous parse of both values can prove a mismatch. Recognized different
triggers say the configured accelerator was not accepted; localized or unknown
formatting shows the reported trigger and says equivalence cannot be proven, so
the UI never invents a rejection from formatting alone.
`ToggleOverlay` and `ToggleRoiEditMode` also name an unavailable overlay from
`platformStore.overlayReason`, including the monitor-only source limitation.

`src/lib/stores/overlay-status.svelte.ts` (`overlayStatusStore`) owns the
operational overlay contract from VUX-45: it calls `get_overlay_status`, listens
to `overlay-status-changed`, and keeps snapshot/listener recovery explicit.
`overlay-runtime-notice.svelte` renders `failed`/`unavailable` reasons in the
session setup and active monitor, including the raw backend diagnostic. A
`failed` + `retry` status offers a real `toggle_overlay` action; the failure
transition clears the controller's visible state and retires the broken
renderer, so the first press recreates and re-shows the overlay instead of
hiding a notice. `failed` +
`select_monitor_source` offers an explicit recovery that stops the session only
when clicked and then opens the portal picker for a monitor source. `unavailable`
renders the reason without an overlay action. A recreated main window hydrates
the retained snapshot on mount, so a failure that happened while the webview did
not exist is still visible. The overlay is never a prerequisite for OCR/audio or
session teardown.

### Routes registry

Both index generators use `src/lib/utils/index-entry.ts` and always emit
`published_at`. A blank field defaults to current UTC time (`YYYY-MM-DDTHH:mm:ssZ`);
explicit timestamps are preserved after trimming.

All SvelteKit route paths used by the frontend live in `src/lib/routes.ts` as a single `ROUTES` const. Components import it via `import { ROUTES } from "#lib/routes.ts"` and use the entries for every `goto(...)`, `href`, and `pathname.startsWith(...)` check. No magic-string route literals are permitted in `src/`. Static entries (e.g. `ROUTES.session = "/session"`) cover fixed paths; query-string variants (e.g. `ROUTES.repositoriesAdd = "/repositories?add=1"`) cover navigation with intent signals; per-pack entries are functions (`ROUTES.libraryPackSettings(id)`). Add a new entry to `routes.ts` (and run `bun run check`) before referencing it from a component.

### Global chrome

`src/routes/+layout.svelte` is the composition root. It mounts `ModeWatcher` (default mode dark) and, in a `h-svh` column: `TitleBar` (which hosts `TopNav`) → scrolling `<main data-route={pathname}>` (with `ScrollHint`, which points at the bottom of whichever pane scrolls) → `StatusBar`. Outside the column: `CommandPalette` (`launcher/`, `Ctrl/Cmd+K`), `ToastHost`, `CursorTooltip` (renders `data-tooltip` attributes) and `OnboardingWizard`. The layout also applies `--ui-scale` from settings, blocks the native context menu, reveals the window (see Application startup), handles tray-driven `navigateRequested` events and plays the click/error SFX.

- `TitleBar` (`--titlebar-height: 2.75rem`, `--chrome` background): one launcher-style bar — wordmark + version, the inline `TopNav`, a drag region and `WindowControls` (Windows-style caption buttons). The theme is chosen in Settings → System ("Motyw"), not in the title bar.
- `TopNav` (`top-nav.svelte`) — rendered inside `TitleBar`; horizontal icon+label nav filling the bar's height, horizontally scrollable with chevron buttons when it overflows. Entries: `Sesja`, `Biblioteka`, `Ustawienia`, dev-only `Programista`, `Informacje` (repositories live under Ustawienia). Each is an `<a>` with `aria-current="page"` when active, a sentence-case 0.8125 rem label with a muted Lucide icon. At compact widths, the version and icons yield space. The narrowest title bar shows the brand mark in place of the wordmark so player labels and window controls fit at 150% scaling. The active item is full-contrast with a 2 px `bg-foreground` underline (no accent, no glow). Active matching: exact for `/session`, `/info`; `/library` or `/library/*` for `Biblioteka`; any `ROUTES.settings` prefix for `Ustawienia`; `/developer/*` for `Programista`. `Programista` renders only when `settingsStore.state.developer.developer_mode === true` (the nav loads settings on mount if needed); the gate is UI-only — `/developer/*` routes stay reachable.
- `StatusBar` (`h-7`, `--chrome` background) — session status dot + label, active voice pack, and the active download's progress (name, bar, bytes, speed). Its status button toggles `nowPlayingRailOpen` from `ui-overlay.svelte.ts`; no rail consumes that store any more.
- `ui-overlay.svelte.ts` also holds `commandPaletteOpen` and `modalOpenCount` (bumped by `Dialog`, `Sheet`, the capture-target picker and the onboarding wizard while it is visible). The command palette cannot open while a modal owns the interaction layer; it closes if one opens above it.
- Section sub-navs: `developer/+layout.svelte` and `library/+layout.svelte` render `shell/section-top-nav.svelte` (underlined text tabs) above their content; `settings/+layout.svelte` renders `shell/section-side-nav.svelte` (a vertical "Ustawienia" list beside a `max-w-3xl` content column). Entries live in each layout's `items`/`navItems` array — append there to add a page. `settings/+layout.svelte` also owns the `onNavigate` + `pagehide` hooks that call `settingsStore.flushAll()` — keep them when editing the file.

### Design system (dark default, light optional)

The app opens **dark** until the user picks a theme in Settings → System ("Motyw": Ciemny / Jasny, via mode-watcher `setMode`); the choice persists in `localStorage` (`mode-watcher-mode`). `src/app.html` paints `<html class="dark">` before the SPA loads and `ModeWatcher` uses `defaultMode="dark"`, but mode-watcher 1.1.0 writes `"system"` to storage when its module loads, which would make a first launch follow the OS theme. `src/lib/theme/default-mode.ts` therefore stores `dark` whenever no explicit `light`/`dark` choice exists, and must stay the **first import** of `src/routes/+layout.svelte` (before `mode-watcher` evaluates). Do not pass a custom `modeStorageKey`: mode-watcher migrates its already-written value into the new key. Regression coverage: `tests/frontend/theme-default-mode.test.ts`. Light tokens live under `:root` and dark under `.dark` in `src/app.css`; keep both complete. Tokens live in `src/app.css` (`:root`, `.dark`, and `@theme inline` for the Tailwind mapping):

- **Direction** — a game-launcher look: neutral graphite surfaces (`#101113` background, `#17181b` panels, `#1f2024` raised, `--chrome` `#0b0c0d` for the title/status bars), hairline borders, one violet accent (`oklch(0.6 0.18 285)`) reserved for the primary action, links and the current selection. No glow (`--shadow-glow` is a transparent no-op kept for old call sites), no grain (`.grain-overlay::after` renders nothing), no decorative gradients, no uppercase micro-labels (`text-caption` is sentence case), no oversized poster headings. The only gradient is the readability fade under cover art. Light mode uses neutral greys with the same structure. `DESIGN.md` lists the token table used by the pack generator.
- **Typography** — self-hosted `@fontsource-variable/geist` + `geist-mono` (no network calls). `text-display-*` are page titles and readouts (28 / 24 / 20 / 18 px), not posters; page titles carry no trailing period.
- **UI scale** — Sesja, Ustawienia and per-pack settings use `--player-sidebar-width`, based on rem and capped by viewport width. Use `text-ui-label` and `text-ui-meta` for their small labels and player readouts so they follow the root scale. The shared class merger recognizes both as font-size utilities alongside text colors.
- **Accent contrast** — use `bg-primary-action` and `hover:bg-primary-action-hover` with `text-primary-foreground` for filled primary actions. Use `text-accent-ink` for small violet text on neutral surfaces. Raw `--accent` still supplies the existing brand and selection color.
- **Motion / radius** — `--ease-out-quart`, `--ease-in-out`, `--duration-fast: 120ms`, `--duration: 160ms`, `--duration-slow: 240ms`; radius scale `--radius-sm: 3px` → `--radius-xl` / `--radius-2xl: 8px` (`--radius-3xl: 10px`), so Tailwind `rounded-*` utilities stay small. Exposed as Tailwind utilities (`transition-base`, `shadow-glow`, `shadow-elevated`, `text-display-2xl`…`text-caption`).
- **Grain overlay** — retired. `.grain-overlay` keeps only its stacking context (`position: relative; isolation: isolate`) so existing markup lays out unchanged; do not reintroduce a texture.

### UI primitives (hand-rolled, no bits-ui)

All primitives in `src/lib/components/ui/` are pure Svelte 5 (runes) implementations; `@floating-ui/dom` provides popover positioning via `autoUpdate` + `flip` + `shift`.

- `button/` — variants `default`, `outline`, `secondary`, `ghost`, `destructive`, `link`; sizes `xs`, `sm`, `default`, `lg`, `icon*`.
- `input/` — sizes `sm|md|lg`. Leading icon, trailing clear, error state with destructive ring.
- `select/` — compound (`Root` / `Trigger` / `Content` / `Item`). Single + multiple via context. Keyboard: Arrow, Home/End, typeahead (500ms buffer), Enter, Escape, Tab. Listbox ARIA. Triggers register and clear their DOM element for positioning and focus restoration.
- `menu/` — dropdown (`Root` / `Trigger` / `Content` / `Item`) used by the Library toolbar and the preset editor. Read `ui/menu/AGENTS.md` before editing.
- `slider/` — single + range, drag + keyboard. Opt-in `commitOnRelease` (see Per-pack settings). Holding Shift while dragging moves one `step` per pointer pixel from the thumb's current value (a wide range on a narrow track otherwise skips values); releasing Shift continues without a jump. `aria-labelledby` and `aria-describedby` are forwarded to the slider thumbs. System and Sound reuse their visible labels for accessible names.
- `switch/`, `label/`, `badge/`, `separator/`, `skeleton/`, `progress/`, `card/` (`elevation={1|2|3}`).
- `dialog/` + `dialog-{content,title,description,header,footer,close}` — centered modal; `sheet/` — slide-in from right. Both use `trapFocus`, body scroll lock, backdrop blur and `portal`, and bump `modalOpenCount` while open.
- `tooltip/`, `popover/` — floating-ui positioned (`popover` takes `portaled` to render in `document.body`, for triggers inside a size container or drag region); `toast/` + `toast-host` — top-right stack fed by `src/lib/stores/toast.svelte.ts` (`info / success / warning / destructive`).
- `virtual-list/` — windowed list used by the pack generator's subtitle and audio tables.

Svelte actions (`src/lib/actions/`): `portal.ts` (mount to `document.body` + `lockBodyScroll`), `trap-focus.ts` (restores focus on destroy), `shortcut.ts` (keyboard binding helper).

### Session page

`src/routes/session/+page.svelte` uses a launcher layout. The scalable left rail lists installed packs in a listbox with a cover thumbnail, game name, OCR/HOOK label and an update indicator. Its sort control defaults to Polish alphabetical order and can use newest-first installation order from `list_voice_packs`. Sorting preserves the selected pack. Above eight packs, the search field filters the current order. Ostatnia sesja, Importuj paczkę ZIP and Przeglądaj paczki głosowe live in the ⋯ (`Więcej`) menu in the list header; focus returns to it after closing the last session. The command palette opens the same dialog; a successful import closes it immediately and confirms with a success toast, while a failure keeps it open with the error and the selected file. The pack list subscribes to the backend `libraryChanged` event (emitted after every install, update, uninstall, import and removal), so a Library download that finishes after the user switched to Sesja appears without remounting; overlapping reloads are revision-guarded.

The stage uses the solid settings background and shows a wrapping game name, author and version, and a cover up to its native 460×215 px. The cover width follows the stage (40% of it, at most 460 px), so resizing never makes it jump. The catalog description sits beside the cover on wide stages and below the cover and Start row on narrower ones. A description longer than four lines collapses to three with a Pokaż więcej toggle (`library/expandable-text.svelte`). The Start row contains Uruchom sesję, a secondary Aktualizuj button when the selected pack has an update, and the OCR/HOOK chooser when both sources are available. Management icons open pack settings or confirm removal. Updates and removal delegate to `myLibraryStore` using the selected `list_library` row. Opcje sesji is rendered as its own row above O voicepacku (six facts in three columns) when subtitle language or portal source selection is available; the language list comes from an on-disk per-pack cache and never shows a previously selected pack's options. Pack requirements appear in Session as a collapsed disclosure (warning icon, "Przed uruchomieniem sesji" and one summary line; the requirement list renders only when expanded).

On Windows, Start opens `session-wizard/capture-target-picker.svelte`; selecting a target starts the session. On portal platforms, the source is chosen beforehand. An explicit navigation selection takes precedence over the remembered session. When there are no installed packs, the stage points to the Library, with the Start controls and portal recovery still available. Active sessions render `SessionMonitor` in place of setup.

A dual-mode pack offers OCR/HOOK only when `hooks_supported`; otherwise it states
that OCR will be used. A HOOK-only pack on a no-hooks platform renders a blocking
Polish explanation and Start stays disabled, including when a HOOK source arrives
through navigation state or session rehydration. Target selection and Start require
a loaded capability report. See `src/lib/components/session-wizard/AGENTS.md`.

The global OCR playback option `Pomijaj powtórki ostatniej kwestii`
(`SystemSettings.suppress_last_subtitle_replay`, default on) is edited only on
`/settings/system`; session setup does not show it. Start awaits
`settingsStore.flushSystem()` before `start_session`, so a debounced system write
queued on Settings lands in the DB first; a failed write restores the last
persisted snapshot, shows an inline error, and blocks the start instead of
silently using the previous value.

### Library

The library is the catalog browser only. `/library` redirects to `/library/available`; `/library/installed` (the former "Moja Biblioteka" tab) redirects to `/session`, where installed packs are listed and managed. `library/+layout.svelte` renders the sticky toolbar with search, source and sort menus, and the refresh icon. The icon refreshes enabled repositories before reloading the current catalog query.

Discover offers clearing search or source filters when there are no matches.
With an unfiltered empty catalog it offers adding a repository. A failed
initial query offers retry, and refresh failures with existing results keep
those results visible beside the error. Clearing a pending search cancels its
debounce and requests the unfiltered catalog once.

The shared toolbar defaults to "Od najnowszych" (repository `published_at`
descending) and offers "Alfabetycznie A-Z". Sorting is applied before pagination
and preserves search/source filters. Equal dates use name and stable
source IDs as tie-breakers; missing or invalid dates sort last. Local imports have
no publication date. Cards show "Nowość" from the backend's `is_new` flag: the
three newest valid publications across enabled repositories, regardless of age
and independent of browse sorting/search/filters; invalid, missing and future
dates never qualify. Install timestamps are not publication metadata. Sort changes
ignore obsolete in-flight responses.

Two stores live in `src/lib/stores/library.svelte.ts`: `discoverStore` ("Odkrywaj",
`/library/available`, `query_discover`) pages through enabled repositories' catalogs and backs
the library page and its toolbar; `myLibraryStore` (`list_library` scope) carries the
install/update/uninstall mutations, busy flags and download progress for installed packs,
which the session screen uses to manage the selected pack. Install/update/uninstall state is computed by the
backend at read time — never stored on catalog rows or mirrored in the frontend.

Voice-pack cards show a persistent `Zainstalowano` badge only in Odkrywaj when
`showInstalledBadge` and `item.installed` are true, including local imports and
both compact/poster variants. The flag defaults to false. It coexists
with `Nowość` and update indicators and follows the existing install/uninstall
state updates without a separate downloaded-state cache.

The catalog uses `catalog-grid.svelte` to mount the responsive rows near the main scroll viewport. It reserves offscreen space and measures the expanded panel so details stay inline. As the viewport approaches the end of the loaded rows, it requests the next page. A failed page offers a retry and an empty continuation ends paging. Paging waits until the current filters match the loaded results. Selecting a card expands `library/game-detail-panel.svelte` inline under its row (no navigation) and pushes the pack to the `recent` store. The panel shows cover art, metadata and one action. Uninstalled packs offer Pobierz and show download progress. Installed packs offer Pokaż paczkę w Sesji. Navigation carries the installed UUID when known, or the repository and entry key just after installation so Sesja can resolve the local pack from its installed catalog snapshot. Requirements, platform compatibility, updates, settings and removal are presented in Sesja.

### Repositories

Manual refreshes share a 10-second cooldown in `repositoriesStore` across single-repository, refresh-all, and Library toolbar actions. Buttons display the remaining wait and stay disabled while a refresh is running. The store guards direct calls too; failed requests still consume the cooldown, and navigating away does not reset it.

`/settings/repositories` ("Repozytoria" in the settings side nav) — page title "Repozytoria" with Add/Refresh buttons and one bordered list with a row per repository (name, badges, URL, last-refreshed, refresh/remove actions, enable switch). Adding a repository opens a `Sheet`; URLs must be `https://`. Built-in rows render the locked `Wbudowane` / `Zawsze włączone` state from `Repository.built_in` with refresh only. Typed `{ code: "built_in", message }` mutation rejections map to Polish copy in `repositoriesStore`; legacy string errors keep the existing translations.

### App updates

`appUpdateStore` mirrors the backend's `AppUpdateStatus`; commands return nothing and their
result arrives as `app-update-status-changed`. The root layout hydrates it. Every surface
renders `currentUpdateView()` (`components/app-update/current-update-view.ts`): the title bar
button (only while there is an update) with its panel, and `settings/app-update-row.svelte`.
It feeds the stores to the pure `describeUpdate(status, usage)`, which owns the Polish copy and
the next allowed action; a new install blocker goes into `AppUsage`. Release notes are rendered
as plain text. `install()` awaits `settingsStore.flushAll()` first, because the installer ends the process.
Installing is disabled during a session and while `unsavedWork` (`stores/unsaved-work.svelte.ts`)
holds an editor: closing the process skips every `beforeNavigate` guard. An editor with its own
unsaved state registers with `$effect(() => (dirty ? unsavedWork.hold() : undefined))`.

### Settings + Developer

`/settings` redirects to `/settings/system`. Sections (see `settings/+layout.svelte`): `System`, `Dźwięk`, `Nakładka`, `Skróty`, `Biblioteka` (data location, `move-library-dialog`), `Repozytoria`, `Programista`. Pages stack `setting-row` rows — one list separated by hairlines (a list container drops its gap via a `:has(> .setting-row)` rule in `app.css`); `setting-icon` is hidden, so a row is title, subtitle and a control slot; numbers (volume %, capture interval ms) are shown in `text-display-lg tabular-nums`. Page headers are a plain title and one-line description, with no eyebrow label. `/settings/sound` keeps only volume, the "Kolejka kwestii" clip-queue limit (`SoundSettings.max_queued_clips`: 1/2/3 or `null` = no limit, default 3, applied from the next session), ducking, sfx and output device; there is no global OCR page or global speed control. `/settings/system` renders `src/lib/components/settings/last-subtitle-replay-toggle.svelte` (no longer shown on `/session`, which still flushes it before Start) for `SystemSettings.suppress_last_subtitle_replay` (Polish label "Pomijaj powtórki ostatniej kwestii", default on, OCR-only, applies from the next session start). When `audio_ducking_supported` is false the ducking switch and mute-level slider are disabled with a concrete explanation while the saved value stays in settings. The `Nakładka` nav entry is hidden when `external_overlay_supported` is false; the direct route remains reachable and disables every control with the reason. Global shortcuts and library/repository surfaces are unchanged.

`/developer/*` is the home for dev tools (`developer/+layout.svelte` `items`: `Generator voicepacka`, `Edytor presetów`, `Podgląd OCR`, `Generator indeksu`). The strip renders on **every** `/developer/*` route, the pack generator included: hiding it there left the top-nav `Programista` entry with no visible submenu and no way back to the other dev tools.

### Per-pack settings

The pack override store clears its cached view while loading (the ROI editor seeds its state once), ignores obsolete load/save responses, and serializes mutations so a save cannot overtake “Przywróć domyślne”. Reset and session startup read author defaults from the installed ZIP. Installing, updating, or deleting a pack clears all user settings and ROI overrides in the database; a failed install transaction preserves existing overrides. Regression coverage lives in `tests/frontend/pack-overrides.test.js`, `crates/gr-library/tests/pack_author_settings/cases.rs`, and the gr-db lifecycle tests.

Pack sound/OCR sliders and global sound/UI-scale sliders use `Slider`'s opt-in `commitOnRelease`: `onValueInput` previews the thumb, setting, and label immediately through the store's `previewSound`/`previewOcr`/`previewSystem` methods without scheduling persistence; `onValueChange` queues the save on release. Keyboard and track-click adjustments preview and commit immediately. Preview/editor sliders retain continuous callbacks. The pack store updates `effective_sound`/`effective_ocr` alongside the draft, so controls never wait for persistence. Explicit `null` resets still resolve through the backend so global fallback values are not duplicated in TypeScript. The global settings store serializes sound/system saves and guards responses by revision to prevent old saves from rewinding a newer input. `flushSystem()` flushes the system debounce and awaits the serialized write, so `/session` can call it before `start_session`; a failed system write restores the last persisted snapshot and sets `systemError`, which the shared replay control renders inline. Interaction/race coverage lives in `tests/frontend/slider.test.ts`, `tests/frontend/settings-sliders.test.js`, and `tests/frontend/pack-overrides.test.js`; `tests/frontend/pack-controls.test.ts` connects the actual quiet-frame page to the slider and store to check preview-before-release behavior.

Everything that is a property of a specific installed pack — speech tempo, OCR capture/quality tuning, HOOK match strategy, ROI regions — is edited per pack, not on the global Settings page.

- `src/routes/library/[packId]/settings/+layout.svelte` shares `SectionSideNav` and the solid content background with app settings. The header mirrors app settings: the "Paczka" back button sits at the right of the sidebar title row (`SectionSideNav`'s `action` snippet) and reselects the same pack; the header is the muted pack name, then the active section's title with "Przywróć domyślne" on its right and a one-line description from the nav item. Pages render flat `setting-row` rows through `PackOverrideField` (`inline` puts a switch beside its label); there are no per-page section cards and no ROI button in the header (the `Regiony ROI` section owns it). Section navigation includes `Dźwięk` (`sound`, always), `Regiony ROI` (`roi`), `Jakość OCR` (`ocr-quality`), `Wydajność` (`ocr-performance`), and `Dopasowanie` (`ocr-match`) for packs with a preset, and `HOOK` (`hook`) for packs with a plugin. The HOOK entry is hidden once a loaded capability report says hooks are unsupported; its direct route still explains the limitation and disables editing while preserving the saved override. The bare `/settings` page redirects to `/sound`. Like app settings, only the content column scrolls: `library/+layout.svelte` gives pack routes a full-width `min-h-0` wrapper (catalog routes keep the `max-w-350` wrapper and scroll `<main>`), so the side nav stays fixed. The layout loads `packOverridesStore`, `voicePackDetailsStore` and `platformStore` once when the subtree mounts, so child pages read a shared view.
- `settings/roi/+page.svelte` is a small in-layout launcher page that links to the fullscreen editor; the editor is `src/routes/library/[packId]/roi/+page@.svelte`, whose `@` resets the layout so it does not inherit the settings chrome. It reuses the `/developer/preset-editor` component (`minimal-preset-editor.svelte`) via props — see `src/lib/components/preset-editor/AGENTS.md`'s "Pure ROI authoring" section — rather than forking it.
- `src/lib/stores/pack-overrides.svelte.ts` (`packOverridesStore`) — loads/writes a pack's `PackSettingsView` (author layer, user layer, both effective values) through the `get_pack_settings_view` / `update_pack_settings_override` / `update_pack_preset_override` / `reset_pack_overrides` Tauri commands. `queueSound` / `queueOcr` patch-and-debounce like `settingsStore`; sending an explicit `null` for a field clears just that field back to the pack-authored value (or the domain default), which is how per-field "reset" buttons work — there is no separate per-field API, only the per-section `reset(section)`.
- Each field's source is shown as a badge (*Domyślne / Z voicepacka / Twoje*) computed from `view.user`/`view.author` (`library/pack-override-field.svelte`).

### Pack generator studio

The desktop pack generator uses an eight-stage studio: a horizontal numbered stepper is the **first** thing on the screen (there is no studio top bar — pack name, folder path and subtitle/clip/coverage totals live inside the stages that own them), then the scrolling stage body, then a full-width readiness strip and the commit bar. Per-stage readiness (settled / busy / blocked / attention) comes from `stage-status.ts`; the strip always says something, because a stage completing must not collapse it and shift the commit bar under the pointer. It never frames a failure ("Nie udało się odczytać klipów") as outstanding work — failures render destructive with no "Do ukończenia etapu" prefix. Visual rules are in `DESIGN.md`; behaviour in `src/lib/components/pack-builder/AGENTS.md`. Audio import has one batch-wide silence checkbox with format-aware defaults; the in-process PCM algorithm trims boundaries and reduces internal pauses without speeding up speech.

## Linux (OCR-only, Flatpak)

A pre-launch `bwrap` error about a missing `/run/user/.../doc/by-app/...` path
requires host document-portal recovery, documented in `docs/linux.md` and the
Docker bundle's generated `INSTALL.txt`. GameReader cannot repair it from
inside the sandbox; do not add filesystem grants or hardcode a user runtime path.

Linux ships only as a Flatpak. Hooks are not supported: `start_session` rejects a
`Hook` source (and a `Device` target) from `gr_os::platform_capabilities()` before
locking the session, loading a pack, resolving a process or extracting a plugin.
The same command rejects a non-portal capture target on Linux; the UI must call
`select_portal_capture_target` first. `get_platform_capabilities` is the only
platform signal the frontend uses — no OS sniffing.

- Source selection is an explicit user action. `select_portal_capture_target`
  opens the ScreenCast picker (`multiple=false`, cursor hidden, no restore token),
  keeps the authorized PipeWire stream alive, and returns an opaque
  `CaptureTarget::Portal { id, name }`. A second selection closes the first.
  `close_portal_capture_target` releases an idle selection; preview/ROI reuse of
  one idle stream never re-prompts. The picker and idle close run inside the
  same native transition as start/stop: they wait for an in-progress transition,
  re-check the live session under it, and keep it across the system picker/close,
  so an idle-admitted selection can never replace a stream an accepted start
  consumed. A session start instead consumes the exact handle: `gr-tauri`'s
  `PortalSessionLifecycle` holds a generation-checked lease for the whole start
  transition, releases it only after `GameSession::stop` has stopped OCR, and
  rolls it back on a failed start. The session admission stays set through that
  shutdown-and-release window, so source mutations cannot slip into the empty
  session slot. Tray/Home/stop therefore release capture even when the main
  webview was destroyed, and a stale stop/rollback can never close a newer
  selection. The released ID is reported
  to the frontend through `PortalCaptureReleased` (`portal-capture-released`);
  the frontend records every released ID for the run, clears only that exact
  consumed target, and never re-enables Start for it. An accepted start drops
  the setup copy immediately, so a mounted or restored setup (including after
  navigation/remount) requires a fresh portal selection, while a newer selected
  ID is untouched. The frontend owns only the idle lifetime: a picker destroyed
  with its system dialog still open closes a late returned handle instead of
  publishing it, and the session page closes an idle selected target when setup
  is left. Cleanup is best-effort and ID-specific, so a stale unmount cannot
  close a newer target; a failed start after setup was left does not duplicate a
  close the native lifecycle already reported.
- The PipeWire consumer is one dedicated thread with one latest-frame slot
  (bounded); conversion honors `stride` and packed RGBA/RGBx/BGRx/BGRA/RGB/BGR/
  YUY2. Unsupported planar formats and malformed buffers are errors, never a
  zero-size success. Revocation/stream errors are surfaced. The first frame must
  arrive within 8 s or selection fails and closes the session.
- Linux reports `audio_ducking_supported = false` (session ducking is a no-op).
  The external overlay is an X11 override-redirect presenter on native X11 or
  XWayland; `external_overlay_supported` is true only when a real X11 transport
  exists, with `external_overlay_reason` otherwise, and session start/stop
  tolerate an absent managed overlay. Operational failures after capability
  selection are retained in `get_overlay_status`/`overlay-status-changed`, not
  treated as capability downgrades. Capture cards remain Windows-only. See
  `docs/linux.md` for the contract and build commands.
- Windows bundle resources are platform-scoped: the base `tauri.conf.json` no
  longer lists `target/hook-resources/hook/`; `tauri.windows.conf.json` adds it
  back, and `tauri.linux.conf.json` sets the frontend build to `npm run build`
  and disables Tauri bundling. Do not reintroduce a missing Windows-only resource
  into the base config — `cargo check` on Linux fails when the build script sees
  an absent resource entry.
- Flatpak sources are checked in under `flatpak/` (`pl.gamereader.GameReader.yml`,
  `cargo-sources.json`, `node-sources.json`, desktop metainfo and icon).
  The manifest builds no tray library: the Linux tray is a StatusNotifierItem
  over D-Bus (`gr-os-linux/src/tray/`), and Tauri's tray is disabled there.
  The manifest runs `cargo build`, not `tauri build`, so it must pass
  `--features tauri/custom-protocol`; without it Tauri compiles in dev mode,
  loads `devUrl` instead of the embedded frontend, and the hidden main window
  is never revealed.
  `package-lock.json` is maintained for the Flatpak/Node build; Bun remains the
  developer package manager. Never generate the npm lock from a
  Bun-populated `node_modules`: npm keeps `resolved`/`integrity` off those
  entries and `flatpak-node-generator` skips them. Regenerate both source lists
  after dependency changes with the commands in `docs/linux.md`, then run
  `python3 bin/check-flatpak-sources.py` (the Flatpak build workflow runs it
  before its bundle step). It rejects missing lockfile crates and
  stale crate archives no longer in `Cargo.lock`, so removing a dependency
  never leaves its vendored source or build cost in the package.
- A shareable Linux test bundle can be built from a Windows checkout with
  Docker Desktop via `pwsh -File flatpak/docker/build.ps1`. The wrapper always
  stages the local working tree (committed plus uncommitted, non-ignored files)
  as a git tree object extracted with `git archive`, keeps the runtime and Cargo target caches in Docker
  volumes, leaves the application source unchanged, and writes
  `target/flatpak/GameReader-<version>-x86_64.flatpak` plus checksum and tester
  instructions. See `flatpak/docker/AGENTS.md` and
  `docs/linux.md`.
- `.github/workflows/linux-quality.yml` runs two parallel jobs (a `lint`/`test` matrix) for native and full PRs, manual CI runs and stable releases.
  Lint covers Linux-supported clippy `--all-targets -D warnings`,
  warning-free rustdoc (`cargo doc --workspace --no-deps` with
  `RUSTDOCFLAGS=-D warnings`). Test covers the OS adapter, the app (`cargo test -p gr-tauri`), the
  remaining workspace crates, the OCR crates with `mnn`, and the Xvfb overlay
  lifecycle test. Every Cargo command passes `--locked`. Clippy and test
  builds produce different artifacts, so splitting them duplicates only the
  setup and native build scripts. Keep the test groups in one job: they share
  test-profile artifacts. Windows hook crates
  are excluded by package name; `gr-hook` itself compiles to its cross-platform
  stub. The job reclaims the runner's unused Android/.NET/GHC/CodeQL trees and
  disables debuginfo (`CARGO_PROFILE_*_DEBUG=0`); the full workspace test build
  otherwise exhausts the runner disk mid-suite, not the timeout.
- `.github/workflows/windows-quality.yml` uses the same split: workspace
  Clippy and rustdoc (`-D warnings`; the only place Windows-only `cfg` code is
  documented) in one job, tests and binding regeneration in the other. Test `gr-os` and the platform adapter
  explicitly with `--include-ignored` on both platforms. This covers the real
  Windows expiry deadlines and the Linux tray under `dbus-run-session`. Run
  `gr-hook-runtime-core` with `--test-threads=1` on Windows to prevent parallel
  test crashes. Run the remaining workspace packages with `--no-fail-fast`. The local
  `bin/rust-quality-gate.ps1 -Only test` covers a smaller set of logic crates.
  Each job stages the debug hook runtime/injector payload
  with `cargo run -p xtask --locked -- build-hook` before compiling, because
  `tauri.windows.conf.json` requires `target/hook-resources/hook/` and a bare
  clippy/test job fails without it. No NASM install is needed: `aws-lc-rs`
  enables `prebuilt-nasm`, and MNN's CMake build uses MSVC's assembler; MSVC
  and CMake are provided by `windows-latest`.
- `bin/measure-memory.py` walks a process tree through `/proc` and reports
  PSS/RSS per process and per role (GameReader, WebKit helper processes,
  flatpak/bwrap). Use it for reproducible Linux memory comparisons; PSS is the
  number to compare because WebKit and the app share pages. The app's own
  `mem_diag` sampler covers the Rust process only.
- The Xvfb step in the Linux job is what makes the winit X11/XIM
  teardown regression real:
  `crates/gr-overlay-external/tests/overlay_lifecycle.rs` drives three
  production `prepare → show → close` cycles and a final `prepare`, so a
  `GLXBadWindow` panic that kills the overlay thread fails the gate
  instead of surfacing as a disconnected-channel notice in the UI.
- The manual Flatpak build in `.github/workflows/flatpak-build.yml`
  links its bundle with `lto=false`
  because thin LTO is 20m08s of a 21m32s warm release build; an on-demand
  packaging validation is not a release candidate. The manifest's inline
  default stays `thin`, so package rehearsals, tagged releases, local `flatpak-builder` runs and Flathub builds
  ship the LTO artifact. The two modes keep separate `flatpak-cargo-*` cache
  entries; do not "unify" the key by dropping the mode from it, because Cargo's
  profile hash covers `lto` and the restore would only rebuild every crate.
  The manifest's cargo command pins `-j 1` and 16 codegen units because a
  private-repo runner has ~8 GB RAM; a single large codegen unit in the
  native/OCR dependency tree otherwise reaches the ceiling and GitHub signals
  the build with SIGTERM. Do not remove these without checking the resource
  samples.
- The Flatpak release `target/` tree lives outside the checkout
  (`/tmp/gamereader-flatpak-cargo-target`) and is bind-mounted into the sandbox,
  because `type: dir` sources are never cached by flatpak-builder and every run
  re-executes the build commands. Only manual and PR builds cache that directory with a key
  over the lockfiles, `Cargo.toml`, `.cargo/config.toml`,
  `rust-toolchain.toml`, the manifest, every `build.rs`, the MNN C++ shim, the
  release LTO mode and the submodule revisions — never the source SHA, so one
  entry serves every commit that keeps the dependency graph. The restore is
  exact-key only: there is deliberately no `restore-keys` fallback, because a
  prefix that drops the submodule/build-input identity can restore a target tree
  with MNN/libopus objects from different native sources. `modules/` keeps its
  checkout/update mtimes too (only `cargo/vendor` is normalized), so a fresh
  checkout or submodule update makes CMake rebuild the native libraries instead
  of trusting zeroed timestamps.
  `bin/check-flatpak-cache.py` enforces both properties and runs the manifest's
  normalization command against a small fixture. It finds the Flatpak build
  workflow at `.github/workflows/flatpak-build.yml` (and accepts a parked copy
  under `.github/disabled-workflows/`) and requires exactly one to exist. The
  workflow's `Check the Flatpak Cargo cache mount` step enforces that it and
  the manifest agree on the host path.

## Build configuration

- Incremental compilation is **disabled for every Cargo profile** (`dev`, `test`, `bench`, `release`, `doc`) in `.cargo/config.toml`. Do not re-enable it — the per-crate `incremental/` trees blow the workspace `target/` past tens of GB on a workspace of this size.
- `[profile.dev.package]` in the root `Cargo.toml` builds the compute-heavy crates (OCR, audio transcode, realtime audio) at `opt-level = 3` even in dev, because Cargo ignores a dependency's own profile and `tauri dev` would otherwise be 5–20x slower than release. Add a hot-path crate there rather than raising the whole dev profile.
- Database startup runs through the dedicated `gr-db` SQLite worker. `.cargo/config.toml` sets `RUST_MIN_STACK = 8 MiB` for tests and `cargo run`; `gr-tauri`'s runtime (`startup_runtime.rs`) builds workers with an explicit 8 MiB `thread_stack_size`, and all startup database work runs as one task in `startup_database::open` on a worker, never on the 1 MiB main thread. Keep both when touching the runtime or `gr-db` startup.
- `gr-db` no longer links SurrealDB. The legacy SurrealKV files are removed on first open by the crash-safe, allowlisted reset in `crates/gr-db/src/sqlite/`; see `crates/gr-db/AGENTS.md`. There is no data migration, exporter/importer or reverse restore.
- `panic = "abort"` is deliberately not set: command handlers rely on `spawn_blocking(...).await` turning a panic into a `JoinError`.

## Modules

Upstream C/C++ sources live in `modules/` as git submodules pinned to a tag, never
copied into the tree — history and provenance stay with upstream, and an update is a
pointer move instead of a 30 MB commit. After a fresh clone run
`git submodule update --init --recursive`; both consuming `build.rs` scripts hard-error
with that instruction when their submodule is empty rather than failing later inside
CMake/`cc`.

- `modules/MNN` — [alibaba/MNN](https://github.com/alibaba/MNN) at `3.6.2` (shallow). Built by `crates/gr-ocr-mnn/build.rs` via CMake, always as a Release CPU-only static lib.
- `modules/libopus` — [xiph/opus](https://github.com/xiph/opus) at `v1.6.1`. Built by `crates/gr-opus/build.rs` via CMake into a static `opus`. A git checkout has no `package_version` file (that one is generated for release tarballs), so libopus's CMake logs a "Could not get package version" warning and stamps version 0 — cosmetic only, since we link the static archive directly and never read its version metadata.
- `modules/rapidfuzz-cpp` — [rapidfuzz-cpp](https://github.com/rapidfuzz/rapidfuzz-cpp) at `v3.3.3-6-gb5830af`. Reference-only: it is **not** wired into any `build.rs`. The active dependency is the pure-Rust port in `crates/gr-rapidfuzz`, which was translated from this pinned source. Keep it so that port can be diffed against its origin; do not wire the C++ into the build without an explicit task.

### Prebuilt native libs

MNN and libopus are the slow part of a cold build and change only when a submodule pointer or one of their `build.rs` files does. The tooling to build and consume prebuilt copies is kept in `bin/`, but **no GitHub workflow uses it**; it is a local/manual optimization.

- **Id** — `bin/native-libs-id.ps1` hashes the two submodule pointers, the two `build.rs` files and the `native-libs-{id,build}.ps1` scripts, so a prebuilt can never match changed sources.
- **Override** — `GR_MNN_PREFIX`, `GR_OPUS_PREFIX` (an install prefix with `lib/`; MNN also `include/`) make each `build.rs` link the prebuilt lib and skip CMake/`cc`. Unset, the crates compile from the submodules exactly as before. The MNN C++ shim is always compiled from source. A wrong prefix fails with the variable named.
- **Build / fetch** — `bin/native-libs-build.ps1` builds both crates for `x86_64-pc-windows-msvc` and harvests the libs from each build script's `out_dir` (CMake flags live only in `build.rs`); `bin/native-libs-fetch.ps1` downloads and checksum-verifies a published `native-libs-<id>` release asset into `target/native-libs/<id>/<triple>/` and exports the two variables (needs `gh`). Only the x64 triple is relevant: the i686 hook runtime/injector link none of these crates.

## Quality gates and CI

- `.github/workflows/ci.yml` runs for every PR. Require only `PR checks` on main. Keep the workflow unfiltered, check all expected results including cancellations, and pin external actions to reviewed SHAs. Manual CI runs the full suite. Only `rust-cache.yml` triggers on a push to main; no workflow triggers on a published release. `rust-cache.yml` runs both platform suites when Rust dependencies change and weekly, because PRs can restore caches only from main. PR runs never save Rust caches.
- Jobs are staged cheap → expensive: `plan` first, then the selected `frontend` and `rust` checks. Full plans validate Flatpak inputs before starting either suite. Both platforms wait for the selected checks; `packages` `needs` both platform suites. Keep that order when adding a job: a cheap failure must stop the hour-long native builds. Release's Windows and Flatpak builds likewise wait for `quality`.
- `flatpak/node-sources.json` must contain POSIX paths only. `flatpak-node-generator` run on Windows writes backslashes into its shell commands, which bash then strips (`flatpak-nodesetup_sdk_node_headers.sh: No such file or directory`); `bin/check-flatpak-sources.py` rejects them. Regenerate on Linux or WSL.
- `bin/ci-plan.py` compares the PR merge commit to its base, including deleted paths. Markdown alone skips builds. Validate changelog edits with the release preflight. UI-only PRs skip Rust, Rust-only PRs skip frontend, and shared or unknown inputs run both. JS dependencies and `flatpak/node-sources.json` together select only frontend, including offline source and version checks. Only inputs of the installers themselves (Tauri configs, NSIS/MSIX, the Flatpak manifest, native modules, the toolchain, release scripts and packaging workflows) force both suites and a package rehearsal. Dependency and source changes do not. Keep `bin/test-ci-plan.py` current. Windows regenerates `src/lib/bindings.ts` and fails on drift. Stable tag builds call CI for the exact tagged commit and skip the disposable package rehearsal.
- `.github/workflows/frontend-quality.yml` runs static checks (including release fixtures), coverage and build independently on frontend and full PRs. The single test job restores Vitest's content-addressed transform cache and saves a fresh revision-scoped cache each run, runs pure-TS files in the `node` environment without changing the coverage denominator, enforces the global 80% statements/branches/functions/lines gate over the unchanged production include/exclude set, uploads `frontend-coverage`, and keeps isolation and jsdom for DOM tests. `vmThreads` creates a fresh VM context and window per test file, so module-mock and DOM state stay isolated; the jsdom module is loaded once per worker, but each test file creates and closes its own JSDOM instance.
- `rust-quality.yml` runs `bin/rust-quality-gate.ps1 -Only fmt,audit,deny` on native and full PRs and in the weekly/manual `dependency-audit.yml` alongside Bun and npm audits.
- `package-check.yml` exercises the newest version in CHANGELOG.md for packaging changes and manual CI. Share `.github/actions/build-windows` and the thin-LTO `flatpak-build.yml` recipe with Release. Standalone manual Flatpak builds use faster linking. Use disposable updater keys in rehearsals, read-only permissions and no release secrets. Verify the installer, update manifest and checksums without `-Publish`.
- `.github/workflows/release.yml` checks main ancestry, tag identity, versions, changelog and updater key. Windows builds once for NSIS and Store MSIX after CI passes. Tagged Flatpaks build without the Cargo cache. Install and inspect every exported Flatpak. The final job alone has write access and waits for both platforms. Verify the signed version and installer with Minisign, the MSIX identity and version, and SHA-256 checksums before publishing one release.
- MSRV: there is no separate MSRV promise. `rust-toolchain.toml` pins 1.98.0 for CI and local development; this is an application with no published library consumers, so a second, older compiler would create an untested support claim.
- Locally: `bun run quality:rust` runs the same fmt, clippy `-D warnings`, audit, deny and doc steps (now with `--locked`); `bun run quality:rust:coverage` adds the instrumented coverage run over the gate's `$LogicPackages` list; `bun run quality:ui` runs format, lint, type-check and frontend coverage.

## Manual UI testing

**Do not try to open or test the app in a browser.** This is a **Tauri desktop application**, not a website. The SvelteKit dev server (`bun run dev`, `vite dev`) renders only the frontend shell without the native runtime, Tauri commands, IPC events, window controls, system tray, native dialogs, file system access, or the Rust side at all — none of the actual app behaviour will work, and any "fix" discovered there will not apply to the real product.

To exercise the UI, run the Tauri app:

- `bun run tauri dev` (or `cargo tauri dev`) — full app with hot-reload of the frontend; this is the only way to verify Tauri commands, events, windows, IPC, and native integrations.
- `bun run tauri build` — produces the real installer at `target/release/bundle/nsis/`; see "Building the installer" above.

For frontend-only verification (component logic, stores, layout, styling) without launching the desktop window, use the test runner — see "Frontend testing" below.

## Frontend testing

See `tests/AGENTS.md` for the testing contract. Run `bun run test:coverage` before completing frontend changes. Vitest compiles the actual Svelte components and rune stores; the global gate requires 80% statements, branches, functions and lines across all production frontend source, excluding generated bindings and declarations. Every frontend or full pull request runs coverage in `frontend-quality.yml` and uploads its reports. `bun run quality:ui` runs format, lint, type checking and coverage locally.

Regression tests cover startup/window controls, navigation, session setup, repositories/library, settings persistence, pack authoring and the preset editor. Component effects that call parent callbacks must not accidentally subscribe to state those callbacks mutate (the cover cropper uses `untrack`). Derived computations must not mutate reactive inputs (command-palette indexing copies items; frozen distribution timestamps are memoized outside reactive state). Select triggers register and clear their DOM element for positioning and focus restoration.

## Local SonarQube analysis

- `gr2-backend` scans Rust under `crates/`; its settings are in `sonar-backend.properties`.
- `gr2-frontend` scans Svelte/TypeScript under `src/`; its settings are in `sonar-project.properties`.
- Run `bin/sonar-scan.ps1` in PowerShell 7 with `SONAR_TOKEN` set. `-Project backend` or `-Project frontend` selects one project; the default scans both. `-UseExistingReports` explicitly reuses prepared reports.
- Frontend coverage comes from `bun run test:coverage`. `bin/sonar-coverage.ps1` converts LCOV to Sonar generic coverage so `.svelte` component coverage is included along with TypeScript. Svelte-aware ESLint and SonarJS findings are imported separately.
- Backend coverage uses the `$LogicPackages` list and boundary exclusions of `bin/rust-quality-gate.ps1` (mirrored in `sonar.coverage.exclusions`); the remaining platform/native/dev-tool crates are analyzed for issues but excluded from the coverage denominator. When that list changes, update `sonar-backend.properties` (its comment states a package count that has drifted from the script). Generate native Windows Clippy and `cargo llvm-cov` reports before scanning in Linux.
- Keep credentials in the environment and reports in ignored `.sonar/` or `coverage/` directories. Default scans generate fresh coverage; do not silently reuse stale reports.
- Scans use an ignored LF-normalized snapshot to avoid Rust analyzer CRLF highlighting errors. The application checkout keeps its original line endings. Container scratch files stay in `/tmp` for fast report generation.
- The generic frontend report preserves Vitest line/branch totals; branch-only LCOV entries are attached to the nearest measured line because the generic format requires a line-hit entry.

## Dependency security maintenance

ZIP consumers use zip 9.1 or newer. Its entry filename decoding is fallible; convert errors at the owning I/O boundary. Keep cargo-audit waivers in deny.toml (the quality gate reads that list). The zbus 5 maintenance waivers require upstream migration to zbus 6.
