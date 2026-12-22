//! Dedicated OS thread that owns the non-`Send` rodio output stream and runs
//! the playback control loop.
//!
//! One [`StretchSource`] is added to the mixer once and lives for the whole
//! session; the control loop feeds it decoded clips with a per-clip tempo and
//! drives [`AudioDucking`] via [`ducking_policy::duck_action`].

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use crate::{OutputPreference, OutputRouter, OUTPUT_CHECK_INTERVAL};
use gr_core::{AudioDucking, SoundSettings};

use crate::decode::decode_clip;
use crate::ducking_policy::{duck_action, restore_if_ducked, DuckAction};
use crate::stretch_source::{PcmClip, StretchHandle, StretchSource, SAMPLE_RATE_HZ};

/// How often the control loop recomputes the tempo and re-checks ducking while
/// audio is playing, queued, or ducked; when fully idle the loop parks on the
/// command channel instead of ticking.
const CONTROL_TICK: Duration = Duration::from_millis(100);

/// Bound on the decoded-clip channel feeding the streaming source. Overflow is
/// never dropped: clips that don't fit wait in the audio thread's local pending
/// queue and are fed in as the channel drains.
const CLIP_CHANNEL_CAP: usize = 32;

/// Ceiling on how much decoded PCM `ControlState::overflow` will hold.
///
/// Decoded PCM is ≈384 KB per natural second (mono `f32` at [`SAMPLE_RATE_HZ`]).
/// The queue is otherwise unbounded by design — audio is never dropped for
/// ordinary backpressure — but a burst of dialogue that keeps outpacing
/// playback, or a stalled output device, must not be allowed to grow this
/// without limit. 30s is comfortably past any realistic dialogue burst.
const MAX_BACKLOG_SECONDS: f32 = 30.0;

/// [`MAX_BACKLOG_SECONDS`] in frames — what the backlog is actually counted
/// in, so the conversion happens once rather than on every push.
const MAX_BACKLOG_FRAMES: u64 = (MAX_BACKLOG_SECONDS * SAMPLE_RATE_HZ as f32) as u64;

/// Internal commands the engine thread sends into the audio thread.
pub(super) enum Command {
    /// An encoded clip plus the tempo to play it at, chosen by the engine (see
    /// `RodioAudioEngine::next_clip_speed`).
    Play(Vec<u8>, f32),
    SetVolume(u8),
    /// Live ducking change: the on/off gate and the attenuation percentage.
    SetDucking {
        enabled: bool,
        mute_level: u8,
    },
    Shutdown,
}

/// Entry point for the audio worker thread.
///
/// The non-`Send` rodio sink is opened here and held alive for the entire
/// loop; dropping it at the end stops the mixer and frees the device.
pub(super) fn audio_thread(
    rx: &Receiver<Command>,
    sound: &SoundSettings,
    ducking: &dyn AudioDucking,
    ready_tx: &Sender<Result<StretchHandle, String>>,
    output: OutputPreference,
) {
    let mut stream = match OutputRouter::new(output) {
        Ok(stream) => stream,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    let volume = f32::from(sound.volume) / 100.0;
    let (source, handle) = StretchSource::new(volume, CLIP_CHANNEL_CAP);
    let stretch = handle.clone();
    stream.mixer().add(source);
    if ready_tx.send(Ok(stretch)).is_err() {
        tracing::warn!(thread = "gr-audio", "audio thread: init receiver dropped");
        return;
    }

    run_control_loop(rx, sound, ducking, handle, &mut stream);
}

/// Mutable state owned by the control loop: ducking status, last-active
/// timestamp for the release hold, and the overflow queue for clips that
/// didn't fit in the source's bounded channel.
struct ControlState {
    ducked: bool,
    /// Ducking gate and depth. Seeded from the session's settings but owned here
    /// rather than read from `SoundSettings`, because `Command::SetDucking` updates
    /// both while the session runs.
    duck_enabled: bool,
    duck_level: f32,
    /// When the ducked level was last written out. Drives the periodic refresh that
    /// catches sessions which started mid-duck.
    last_duck_applied: Instant,
    last_active: Instant,
    /// Decoded clips that didn't fit in the source's channel yet. Audio is
    /// never dropped for ordinary backpressure — the one intentional exception
    /// is [`MAX_BACKLOG_SECONDS`], which bounds a runaway burst or a stalled
    /// output device. Memory is decoded PCM (≈384 KB per natural second).
    overflow: VecDeque<PcmClip>,
    /// Total frames of PCM currently sitting in `overflow`, kept as a running
    /// counter so the cap check in `enqueue_clip` is O(1) instead of
    /// re-summing every clip's frame count on every push.
    overflow_frames: u64,
    /// `SoundSettings::max_queued_clips`: how many clips may wait behind the
    /// line being read. `None` keeps the unbounded, gapless feed; `Some(n)`
    /// holds waiting clips here (never in the source channel) so the oldest can
    /// be dropped, and hands the source the next one only once it is idle.
    queue_limit: Option<usize>,
    last_tick: Instant,
}

impl ControlState {
    fn new(sound: &SoundSettings) -> Self {
        Self {
            ducked: false,
            duck_enabled: sound.audio_ducking,
            duck_level: SoundSettings::duck_level(sound.mute_level),
            last_duck_applied: Instant::now(),
            last_active: Instant::now(),
            overflow: VecDeque::new(),
            overflow_frames: 0,
            queue_limit: sound.max_queued_clips.map(usize::from),
            last_tick: Instant::now(),
        }
    }

    /// Write the current duck level out, mark the duck held, and restart the refresh
    /// interval. The single path to `AudioDucking::duck`, so the flag and the timestamp
    /// can never drift apart.
    fn apply_duck(&mut self, ducking: &dyn AudioDucking) {
        ducking.duck(self.duck_level);
        self.ducked = true;
        self.last_duck_applied = Instant::now();
    }

    /// True when there is nothing to do: no pending clips, ducking already
    /// restored, and the source has no in-flight audio. While quiescent the
    /// loop parks on the command channel instead of ticking.
    fn is_quiescent(&self, handle: &StretchHandle) -> bool {
        self.overflow.is_empty()
            && !self.ducked
            && !handle.is_active()
            && handle.total_pending_secs() == 0.0
    }
}

fn run_control_loop(
    rx: &Receiver<Command>,
    sound: &SoundSettings,
    ducking: &dyn AudioDucking,
    handle: StretchHandle,
    stream: &mut OutputRouter,
) {
    let mut state = ControlState::new(sound);

    loop {
        stream.refresh();
        let first = if state.is_quiescent(&handle) {
            tracing::debug!("audio control loop parked (idle)");
            let received = rx.recv_timeout(OUTPUT_CHECK_INTERVAL);
            tracing::debug!("audio control loop resumed");
            match received {
                Ok(cmd) => Some(cmd),
                // Sender dropped: the engine is gone, nothing more can arrive.
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => None,
            }
        } else {
            // Block for one command (or the tick timeout), then drain whatever
            // else has queued up so a burst never fills the command channel.
            match rx.recv_timeout(CONTROL_TICK) {
                Ok(cmd) => Some(cmd),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => None,
            }
        };
        if let Some(cmd) = first {
            if handle_command(cmd, &handle, &mut state, ducking).should_exit() {
                break;
            }
        }
        if drain_commands(rx, &handle, &mut state, ducking).should_exit() {
            break;
        }
        pump_overflow(&handle, &mut state);
        tick_control(&mut state, ducking, &handle);
    }

    // Unconditional, not `restore_if_ducked`: `ducked` can already be false while the
    // adapter still owes work — a restore that failed to reach the audio endpoint keeps
    // its saved levels for exactly this retry. Restoring nothing is free.
    ducking.restore();
}

/// Applies one command. Shared by the blocking receive and the drain pass so the
/// two paths can never diverge on how a command is handled.
fn handle_command(
    cmd: Command,
    handle: &StretchHandle,
    state: &mut ControlState,
    ducking: &dyn AudioDucking,
) -> DrainOutcome {
    match cmd {
        Command::Play(bytes, speed) => enqueue_clip(handle, state, bytes, speed),
        Command::SetVolume(volume) => set_volume(handle, volume),
        Command::SetDucking {
            enabled,
            mute_level,
        } => set_ducking(state, ducking, enabled, mute_level),
        Command::Shutdown => return DrainOutcome::Exit,
    }
    DrainOutcome::Continue
}

/// Applies a live ducking settings change.
///
/// Both edges are handled here rather than left to the next tick: switching
/// ducking off restores immediately instead of waiting out
/// [`crate::ducking_policy::DUCK_RELEASE`], and a depth change while already ducked is
/// re-applied on the spot so moving the slider is audible right away. Turning it *on*
/// needs nothing — the next tick ducks as soon as the source is active.
fn set_ducking(
    state: &mut ControlState,
    ducking: &dyn AudioDucking,
    enabled: bool,
    mute_level: u8,
) {
    state.duck_enabled = enabled;
    state.duck_level = SoundSettings::duck_level(mute_level);
    tracing::debug!(
        enabled,
        level = state.duck_level,
        "audio ducking settings changed"
    );
    if !enabled {
        restore_if_ducked(ducking, &mut state.ducked);
    } else if state.ducked {
        state.apply_duck(ducking);
    }
}

fn set_volume(handle: &StretchHandle, volume: u8) {
    handle.set_volume(f32::from(volume) / 100.0);
}

/// Decode + normalize an encoded clip, assign it a per-clip speed, and enqueue
/// it; if the source's channel is full the clip waits in `overflow`. Audio is
/// never dropped for backpressure — only a decode failure, or the queue
/// already sitting at [`MAX_BACKLOG_SECONDS`], discards a clip.
fn enqueue_clip(handle: &StretchHandle, state: &mut ControlState, bytes: Vec<u8>, speed: f32) {
    let Some(mut clip) = decode_clip(bytes) else {
        tracing::debug!("clip decode failed");
        return;
    };
    clip.speed = speed;
    if let Some(limit) = state.queue_limit {
        push_overflow(state, clip);
        trim_to_queue_limit(state, limit);
        pump_overflow(handle, state);
        return;
    }
    // Preserve order: anything already waiting goes first.
    if !state.overflow.is_empty() {
        push_overflow(state, clip);
        return;
    }
    if let Err(clip) = handle.try_enqueue(clip) {
        tracing::debug!("audio clip channel full; clip waits in overflow");
        push_overflow(state, clip);
    }
}

/// Pushes `clip` onto `overflow`, first evicting the oldest queued clips if
/// the backlog is already at [`MAX_BACKLOG_SECONDS`]. This is the one path
/// that ever drops decoded audio outside of a decode failure.
fn push_overflow(state: &mut ControlState, clip: PcmClip) {
    while state.overflow_frames >= MAX_BACKLOG_FRAMES {
        let Some(dropped) = state.overflow.pop_front() else {
            break;
        };
        state.overflow_frames -= dropped.frames();
        tracing::warn!(
            backlog_seconds = MAX_BACKLOG_SECONDS,
            "audio overflow queue at capacity; dropping oldest queued clip"
        );
    }
    state.overflow_frames += clip.frames();
    state.overflow.push_back(clip);
}

#[derive(Clone, Copy)]
enum DrainOutcome {
    Continue,
    Exit,
}

impl DrainOutcome {
    const fn should_exit(self) -> bool {
        matches!(self, Self::Exit)
    }
}

/// Drain anything else the command channel has buffered after the first
/// blocking recv, so a burst never fills the channel.
fn drain_commands(
    rx: &Receiver<Command>,
    handle: &StretchHandle,
    state: &mut ControlState,
    ducking: &dyn AudioDucking,
) -> DrainOutcome {
    loop {
        match rx.try_recv() {
            Ok(cmd) => {
                if handle_command(cmd, handle, state, ducking).should_exit() {
                    return DrainOutcome::Exit;
                }
            }
            Err(TryRecvError::Empty) => return DrainOutcome::Continue,
            Err(TryRecvError::Disconnected) => return DrainOutcome::Exit,
        }
    }
}

/// Drops the oldest waiting clips until at most `limit` remain, so with a
/// bounded queue the reader stays close to what is on screen.
fn trim_to_queue_limit(state: &mut ControlState, limit: usize) {
    while state.overflow.len() > limit {
        let Some(dropped) = state.overflow.pop_front() else {
            break;
        };
        state.overflow_frames -= dropped.frames();
        tracing::debug!(limit, "audio queue full; dropping oldest waiting clip");
    }
}

/// Move waiting clips into the source's channel as space frees up. With a
/// bounded queue only one clip is handed over, and only once the source has
/// finished the current line, so waiting clips stay droppable here.
fn pump_overflow(handle: &StretchHandle, state: &mut ControlState) {
    let bounded = state.queue_limit.is_some();
    if bounded && (handle.is_active() || handle.backlog_secs() > 0.0) {
        return;
    }
    while let Some(clip) = state.overflow.pop_front() {
        let frames = clip.frames();
        if let Err(clip) = handle.try_enqueue(clip) {
            state.overflow.push_front(clip);
            break;
        }
        state.overflow_frames -= frames;
        if bounded {
            break;
        }
    }
}

/// Time-gated ducking transition. Tempo is per-clip and is already baked into
/// each `PcmClip` by `enqueue_clip`, so the control loop only drives ducking here.
fn tick_control(state: &mut ControlState, ducking: &dyn AudioDucking, handle: &StretchHandle) {
    if handle.take_skipped()
        && !handle.is_active()
        && handle.total_pending_secs() == 0.0
        && state.overflow.is_empty()
    {
        restore_if_ducked(ducking, &mut state.ducked);
    }
    let elapsed = state.last_tick.elapsed();
    if elapsed < CONTROL_TICK {
        return;
    }
    state.last_tick = Instant::now();

    if handle.is_active() {
        state.last_active = Instant::now();
    }
    let wants_duck = state.duck_enabled && handle.is_active();
    match duck_action(
        state.ducked,
        wants_duck,
        state.last_active.elapsed(),
        state.last_duck_applied.elapsed(),
    ) {
        DuckAction::Duck => {
            tracing::debug!(action = "duck", "audio ducking transition");
            state.apply_duck(ducking);
        }
        DuckAction::Refresh => {
            // Deliberately not logged at debug: this fires every second for the whole
            // length of a burst and would drown the transitions that matter.
            state.apply_duck(ducking);
        }
        DuckAction::Restore => {
            tracing::debug!(action = "restore", "audio ducking transition");
            ducking.restore();
            state.ducked = false;
        }
        DuckAction::Hold => {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// Records what the control loop asked of the ducker: `Some(level)` for a duck,
    /// `None` for a restore.
    #[derive(Default)]
    struct RecordingDucking(Mutex<Vec<Option<f32>>>);

    impl RecordingDucking {
        fn calls(&self) -> Vec<Option<f32>> {
            self.0.lock().expect("recording ducking").clone()
        }
    }

    impl AudioDucking for RecordingDucking {
        fn duck(&self, level: f32) {
            self.0.lock().expect("recording ducking").push(Some(level));
        }

        fn restore(&self) {
            self.0.lock().expect("recording ducking").push(None);
        }
    }

    /// `1.0 - mute/100` is not exact for every percentage (80 → 0.19999999), so levels
    /// are compared with a tolerance well under one volume step.
    fn assert_level(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "level {actual} != {expected}"
        );
    }

    fn ducked_state() -> ControlState {
        let mut state = ControlState::new(&SoundSettings::default());
        state.duck_enabled = true;
        state.ducked = true;
        state
    }

    #[test]
    fn command_volume_uses_percent_scale() {
        let (_source, handle) = StretchSource::new(1.0, 1);
        set_volume(&handle, 175);
        assert_eq!(handle.volume(), 1.75);
    }

    #[test]
    fn skipped_last_clip_restores_ducking_without_natural_release_hold() {
        let (mut source, handle) = StretchSource::new(1.0, 1);
        handle
            .try_enqueue(PcmClip {
                samples: vec![0.2; 48_000],
                speed: 1.0,
            })
            .unwrap();
        source.next();
        handle.skip();
        assert_eq!(source.next(), Some(0.0));
        let mut state = ducked_state();
        let ducking = RecordingDucking::default();
        tick_control(&mut state, &ducking, &handle);
        assert_eq!(ducking.calls(), vec![None]);
        assert!(!state.ducked);
    }

    #[test]
    fn skipping_to_queued_clip_keeps_ducking_held() {
        let (mut source, handle) = StretchSource::new(1.0, 2);
        for value in [0.2, -0.3] {
            handle
                .try_enqueue(PcmClip {
                    samples: vec![value; 48_000],
                    speed: 1.0,
                })
                .unwrap();
        }
        source.next();
        handle.skip();
        assert!(source.next().unwrap() < 0.0);
        let mut state = ducked_state();
        let ducking = RecordingDucking::default();
        tick_control(&mut state, &ducking, &handle);
        assert!(ducking.calls().is_empty());
        assert!(state.ducked);
    }

    #[test]
    fn control_state_seeds_ducking_from_settings() {
        let sound = SoundSettings {
            audio_ducking: true,
            mute_level: 80,
            ..Default::default()
        };
        let state = ControlState::new(&sound);
        assert!(state.duck_enabled);
        assert_level(state.duck_level, 0.2);
        assert!(!state.ducked);
    }

    #[test]
    fn disabling_ducking_restores_without_waiting_for_the_release_hold() {
        let ducking = RecordingDucking::default();
        let mut state = ducked_state();

        set_ducking(&mut state, &ducking, false, 50);

        assert_eq!(ducking.calls(), vec![None]);
        assert!(!state.ducked);
        assert!(!state.duck_enabled);
    }

    #[test]
    fn changing_depth_while_ducked_reapplies_the_new_level() {
        let ducking = RecordingDucking::default();
        let mut state = ducked_state();

        set_ducking(&mut state, &ducking, true, 80);

        let calls = ducking.calls();
        assert_eq!(calls.len(), 1);
        assert_level(calls[0].expect("a duck, not a restore"), 0.2);
        assert!(state.ducked, "re-applying must not drop the ducked flag");
        assert_level(state.duck_level, 0.2);
    }

    #[test]
    fn changing_settings_while_idle_only_arms_the_next_duck() {
        let ducking = RecordingDucking::default();
        let mut state = ControlState::new(&SoundSettings::default());

        set_ducking(&mut state, &ducking, true, 25);

        assert!(ducking.calls().is_empty(), "nothing is playing yet");
        assert!(state.duck_enabled);
        assert_level(state.duck_level, 0.75);
    }

    #[test]
    fn an_idle_tick_never_ducks_while_the_gate_is_off() {
        let ducking = RecordingDucking::default();
        let sound = SoundSettings {
            audio_ducking: false,
            ..SoundSettings::default()
        };
        let (_source, handle) = StretchSource::new(1.0, 1);
        let mut state = ControlState::new(&sound);
        assert!(!state.duck_enabled, "test settings have ducking off");

        state.last_tick = Instant::now() - CONTROL_TICK;
        tick_control(&mut state, &ducking, &handle);

        assert!(ducking.calls().is_empty());
        assert!(!state.ducked);
    }

    /// A clip of `frames` samples, tagged via `speed` so tests can identify
    /// which clip survived without needing real decoded audio.
    fn tagged_clip(tag: f32, frames: u64) -> PcmClip {
        PcmClip {
            samples: vec![0.0; frames as usize],
            speed: tag,
        }
    }

    #[test]
    fn overflow_queue_caps_at_max_backlog_and_drops_oldest_first() {
        let mut state = ControlState::new(&SoundSettings::default());
        let quarter = MAX_BACKLOG_FRAMES / 4;

        // Four clips exactly fill the cap; a fifth must evict the oldest (tag 0)
        // rather than growing the backlog past the cap.
        for tag in 0..5 {
            push_overflow(&mut state, tagged_clip(tag as f32, quarter));
        }

        assert!(
            state.overflow_frames <= MAX_BACKLOG_FRAMES,
            "backlog must never exceed the cap, got {}",
            state.overflow_frames
        );
        let tags: Vec<f32> = state.overflow.iter().map(|c| c.speed).collect();
        assert!(
            !tags.contains(&0.0),
            "oldest clip must have been evicted, tags left: {tags:?}"
        );
        assert!(
            tags.contains(&4.0),
            "newest clip must survive, tags left: {tags:?}"
        );
    }

    #[test]
    fn overflow_frames_tracks_pushes_and_pops() {
        let unbounded = SoundSettings {
            max_queued_clips: None,
            ..SoundSettings::default()
        };
        let mut state = ControlState::new(&unbounded);
        push_overflow(&mut state, tagged_clip(1.0, 1_000));
        push_overflow(&mut state, tagged_clip(2.0, 2_000));
        assert_eq!(state.overflow_frames, 3_000);

        let (_source, handle) = StretchSource::new(1.0, 4);
        pump_overflow(&handle, &mut state);
        assert_eq!(
            state.overflow_frames, 0,
            "both clips drained into the source"
        );
        assert!(state.overflow.is_empty());
    }

    #[test]
    fn bounded_queue_keeps_the_newest_clips_and_feeds_one_at_a_time() {
        let limited = SoundSettings {
            max_queued_clips: Some(2),
            ..SoundSettings::default()
        };
        let mut state = ControlState::new(&limited);
        for tag in 0..4 {
            push_overflow(&mut state, tagged_clip(tag as f32, 1_000));
            trim_to_queue_limit(&mut state, 2);
        }
        let tags: Vec<f32> = state.overflow.iter().map(|c| c.speed).collect();
        assert_eq!(tags, vec![2.0, 3.0], "only the two newest clips may wait");
        assert_eq!(state.overflow_frames, 2_000);

        let (_source, handle) = StretchSource::new(1.0, 4);
        pump_overflow(&handle, &mut state);
        assert_eq!(
            state.overflow.len(),
            1,
            "an idle source receives exactly one clip; the rest stay droppable"
        );
        pump_overflow(&handle, &mut state);
        assert_eq!(
            state.overflow.len(),
            1,
            "nothing more is handed over while a clip waits in the source"
        );
    }
}
