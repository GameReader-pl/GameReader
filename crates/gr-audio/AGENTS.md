# AGENTS.md

`gr-audio` — concrete `AudioEngine` implementation: plays subtitle clips through the default output device via `rodio`, time-stretches them with `sonic-rs-sys` (pitch preserved), and threads an `AudioDucking` so other apps are attenuated while clips play. Depends on `gr-core` only for the `AudioEngine`, `AudioDucking`, `AudioClip`, `SoundSettings`, and `SessionError` types.

Ducking here is *when*, never *what*: this crate decides the duck/restore transitions and knows nothing about which processes are attenuated. That is the adapter's `DuckingScope`, chosen by `gr-tauri` from the session's capture target — see `crates/gr-os-windows/AGENTS.md`.

## File layout

Output-device labels preserve the full Windows endpoint friendly name from CPAL's
extended description, falling back to the endpoint label plus its actual interface
descriptor when available. Stable CPAL device IDs remain unchanged.

`src/lib.rs` is a module map only. Logic is split by concern, one concern per file:

- `src/engine.rs` — `RodioAudioEngine` (impls `AudioEngine`), the `Command` enum, and `spawn_audio_thread` which spawns the worker + readiness handshake.
- `src/audio_thread.rs` — the `audio_thread` worker that owns the non-`Send` rodio output stream and runs the playback control loop (park / tick / drain commands / pump overflow / per-clip tempo + ducking). All phases are extracted into named helpers (`enqueue_clip`, `handle_command`, `drain_commands`, `pump_overflow`, `tick_control`, `set_ducking`); the `ControlState` struct carries ducking status, the live ducking gate + depth, last-active timestamp, and the overflow queue.
- `src/tempo.rs` — `choose_clip_speed`: picks the tempo for each arriving clip. Pure — unit-tested without an audio device.
- `src/ducking_policy.rs` — `duck_action` decision function returning `DuckAction { Duck, Restore, Refresh, Hold }`, the `restore_if_ducked` helper, and the `DUCK_RELEASE` / `DUCK_REFRESH` constants. Pure — unit-tested.
- `src/decode.rs` — `pub fn decode_clip(bytes) -> Option<PcmClip>`: thin wrapper over `gr_opus::decode_clip` (Ogg/Opus → interleaved f32 PCM, already at the source's fixed 48kHz mono format — no resample/remix needed here, unlike the old Vorbis path). Exposed so `examples/probe` reuses the exact same path as the engine.
- `src/sonic.rs` — `SonicStream`, the safe RAII wrapper over `sonic-rs-sys` for pitch-preserving time-stretching. `#![allow(unsafe_code)]` is confined to this module.
- `src/stretch_source.rs` — `StretchSource` (impls `rodio::Source`), `StretchHandle` (producer-side control surface), `PcmClip`, and the internal format constants (`SAMPLE_RATE_HZ`, `CHANNELS`).
- `src/noop_ducking.rs` — `NoopAudioDucking`, a no-op `AudioDucking` used when the platform has no implementation or the session's ducking scope could not be resolved. **Not** used when ducking is switched off in settings: the gate is live, so a real ducker is armed for every session and the control loop simply never asks it to duck.

## Output router

`OutputRouter` (`src/output_router.rs`) keeps one persistent mono 48 kHz mixer and reattaches it to whichever endpoint the `OutputPreference` resolves to. The live `Connection` records the id the preference *resolved to* separately from the device that actually opened, so a selected device that enumerates but cannot be opened (e.g. exclusive-mode contention) does not look like a changed selection on the next refresh: the working default stays up and the preferred device is retried only every `FALLBACK_RETRY_INTERVAL` (10 s), keeping the working endpoint when the retry fails. A healthy manual selection skips device enumeration entirely; `resolve_device` stops at the first matching ID. Format constants come from `stretch_source::{SAMPLE_RATE, CHANNEL_COUNT}` so router, source and mixer cannot drift. Known costs: refresh polls once per second (no `IMMNotificationClient` yet), `RoutedSource` locks per sample, and `StretchSource` rebuilds its Sonic stream on skip.

## Threading model

`AudioEngine::init` spawns a dedicated OS thread named `gr-audio`. The async runtime would otherwise be blocked while the (non-`Send`) default output device opens, so the spawn + readiness handshake happens inside `tokio::task::spawn_blocking`. Once initialised, `play` sends `Command::Play(Vec<u8>)`, `set_volume` sends `Command::SetVolume(u8)`, and `set_ducking` sends `Command::SetDucking { enabled, mute_level }` over the bounded `mpsc` channel; all return immediately. `shutdown` sends `Command::Shutdown` and joins the thread via `spawn_blocking`. Every command is applied by the single `handle_command` helper, shared by the blocking receive and the drain pass so the two paths cannot diverge — add new commands there, not in a `match` arm per call site.

`CONTROL_TICK` (100 ms) is the timeout the audio thread uses on `recv` to notice when its queue has drained, so ducked audio is restored promptly. When fully idle (no clips playing or queued, ducking already restored) the loop parks on a plain blocking `recv` and resumes only when a `Command` arrives — every state change starts with a command, so parking never misses anything.

The mutexes around `tx` / `handle` recover from poison (a panic in one `play`/`shutdown` should not brick the engine).

## Playback speed

Each subtitle clip carries its own playback speed in `PcmClip::speed`. The audio thread decides the speed when the clip arrives:

- The first clip of a burst (nothing currently playing or queued) uses the user's `playback_speed` as the base (default 1.0).
- Every follow-up clip that arrives while audio is still active or queued uses `max_catch_up_speed` (default 1.2). This is the "next line after a dialogue change" speed-up.
- The continuous adaptive speed controller is gone, along with the `adaptive_speed` setting it was gated on; there is no smoothing inside a clip and no length-based acceleration.

The decision is made in `RodioAudioEngine::next_clip_speed` on the **caller's** thread, not on the audio thread: the "is anything playing or queued" inputs live in atomics on `StretchHandle` (which the engine holds a clone of), so reading them is lock-free from either side, and deciding caller-side lets `play` return the chosen speed in `PlaybackInfo` without a reply channel and a blocking `recv` inside an `async fn`. `Command::Play` therefore carries `(bytes, speed)` and the audio thread only stamps it onto the decoded `PcmClip`. The live base/catch-up speeds are `AtomicU32` f32 bit patterns on the engine, updated by `set_playback_speed` / `set_catch_up_speed` — there are no `SetBaseSpeed` / `SetCatchUpSpeed` commands.

Sonic is applied to interleaved f32 PCM after decoding. Volume starts from `SoundSettings.volume` as a `0.0..=2.0` factor (`f32::from(sound.volume) / 100.0`) and is mirrored through the same `Arc<AtomicU32>` f32-bit pattern as tempo. Every `StretchSource::next` observes the latest `StretchHandle::set_volume`, so active and queued clips change gain without restarting the audio device.

## Audio ducking

`AudioEngine::skip` forwards directly to `StretchHandle`, the playback queue owner's control surface. It targets the audible clip generation, drops only its PCM/DSP tail on the next source pull, and immediately pulls the next queued clip. Each clip's Sonic tail drains before its successor enters DSP, so skipping a short tail cannot discard the next clip. Idle requests do not arm interruption of future clips. Overflow order and per-clip speeds survive. The control loop restores ducking on an acknowledged empty-queue skip without the natural release hold; queued successors keep ducking held. Source/control unit tests cover these paths without an audio device.

`RodioAudioEngine` holds `Arc<dyn AudioDucking>` and uses it whenever the queue becomes non-empty (start of a burst) and empties again (end of a burst). `ducking_policy::duck_action` decides the transition with a `DUCK_RELEASE = 1 s` hold so the duck is not pumped across the natural gaps between consecutive subtitle lines. `NoopAudioDucking` is the cross-platform safe default; `gr-os-windows` provides the WASAPI-backed `WindowsAudioDucking`. Always construct the engine with the concrete ducking the platform affords — never hard-code a ducking implementation in this crate.

**Shutdown restores unconditionally, not via `restore_if_ducked`.** On control-loop exit the loop calls `ducking.restore()` outright: an adapter can still owe work after its `ducked` flag has been cleared, because a restore that failed to reach the audio endpoint keeps its saved levels for exactly that retry. Restoring nothing is free, so the flag must not gate it. `restore_if_ducked` is for one case only — the user switching ducking off mid-session, which should not wait out `DUCK_RELEASE`.

**`DuckAction::Refresh` re-applies a held duck every `DUCK_REFRESH` (1 s).** It exists because an OS ducker only sees the sessions that exist at the moment it runs, so an app that starts playing *during* a burst would otherwise stay loud for the rest of it. This is a polling workaround for a missing `IAudioSessionNotification` registration in `gr-os-windows`, and it is the one place this crate's "when, never what" rule bends — if that adapter ever learns to duck newly-arrived sessions itself, delete `Refresh`, `DUCK_REFRESH`, and `last_duck_applied` with it. Adapters must make a repeat `duck` at an unchanged level cheap; the WASAPI one does not re-write sessions already at the requested level.

**The gate and the depth are live.** `ControlState` owns `duck_enabled` / `duck_level`, seeded from `SoundSettings` at thread start and then updated by `Command::SetDucking { enabled, mute_level }` (`AudioEngine::set_ducking`), so changing the setting mid-session takes effect without restarting. Do not read `sound.audio_ducking` or `sound.mute_level` in the control loop — that borrow is the start-of-session snapshot. `set_ducking` handles both edges eagerly rather than deferring to the next tick: switching off restores immediately instead of waiting out `DUCK_RELEASE`, and a depth change while already ducked is re-applied on the spot. Switching *on* needs no special case — the next tick ducks as soon as the source is active. Depth is converted once, by `SoundSettings::duck_level(mute_level)` in `gr-core`, so this crate and the session composition root cannot disagree on the semantics.

Ducking here is *when*, never *what*: `AudioDucking::duck(level)` takes the depth per call precisely so it can change mid-duck, but which processes are attenuated is the adapter's `DuckingScope`, fixed for the session at construction.

## Logging

Engine init/shutdown are `info!`; per-play progress and duck/restore transitions are `debug!`; audio-device open and thread spawn failures are `error!`; per-tick tempo state is `trace!` (off by default).

## Adding a new audio concern

Add a new `src/<concern>.rs` file, declare it in `src/lib.rs`, and `pub use` only the public items. Confine any `unsafe` blocks to the smallest module that owns them (mirroring the `sonic.rs` policy) and document the safety invariants on the `unsafe` block. If the concern is pure (no I/O, no time source), keep it that way and add unit tests against the public function — the tempo controller and ducking transition are the canonical examples.

## Clip queue limit

`SoundSettings::max_queued_clips` bounds how many decoded clips may wait behind the line being read. `None` keeps the historical unbounded, gapless feed (clips go straight into the `StretchSource` channel; only `MAX_BACKLOG_SECONDS` ever drops audio). `Some(n)` (1–3, default 3) keeps every waiting clip in `ControlState::overflow`, drops the oldest when a new clip would exceed `n` (`trim_to_queue_limit`), and `pump_overflow` hands the source one clip only once it is idle, so waiting clips stay droppable; the trade-off is up to one control tick (100 ms) between lines. The value is read when the session's audio thread starts. Covered by `bounded_queue_keeps_the_newest_clips_and_feeds_one_at_a_time`.
