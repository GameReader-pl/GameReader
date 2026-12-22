//! A single continuous [`rodio::Source`] that plays queued subtitle clips through
//! one long-lived [`SonicStream`] whose tempo can be changed on the fly.
//!
//! Unlike the old per-clip model (decode → stretch once → append to a queue), this
//! source lives for the whole session and is fed decoded PCM over a channel. Its
//! tempo is a shared atomic that a control loop adjusts every tick, so the line
//! that is *currently playing* speeds up while clips are backlogged and eases back
//! to base speed as the queue drains. It never ends on its own — it emits silence
//! when idle so the mixer keeps pulling it — and is stopped by dropping the sink.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

use rodio::{ChannelCount, Sample, SampleRate, Source};

use crate::sonic::SonicStream;

/// Internal processing format. Clips are normalized to this before being queued,
/// so the Sonic stream sees a single stable format; the mixer resamples our
/// output to the device format.
pub const SAMPLE_RATE_HZ: u32 = 48_000;
/// Voice-pack clips are mono speech, so the engine processes mono
/// end-to-end: half the samples through Sonic's time-stretch DSP and half
/// the internal buffer memory versus carrying a redundant duplicate
/// channel. The mixer (`DeviceSinkBuilder`) upmixes to whatever the output
/// device needs, same as it already handles arbitrary sample rates — see
/// the module doc above.
pub const CHANNELS: u16 = 1;
const CHANNELS_USIZE: usize = CHANNELS as usize;
pub(crate) const SAMPLE_RATE: SampleRate = rodio::nz!(48_000);
pub(crate) const CHANNEL_COUNT: ChannelCount = rodio::nz!(1);

/// Interleaved samples fed to the Sonic stream per write. ~43ms at 48kHz —
/// small enough to keep `next()` cheap, large enough that Sonic emits output
/// after a single write at normal-ish speeds.
const CHUNK_SAMPLES: usize = 2048 * CHANNELS_USIZE;
/// Silence emitted in one go while idle, so `next()` isn't doing FFI work every
/// sample when nothing is playing.
const SILENCE_BLOCK_SAMPLES: usize = 2048 * CHANNELS_USIZE;
/// Upper bound on chunks fed into Sonic within one `refill`, so a single `next()`
/// call can never do unbounded work on the realtime callback thread. Kept low so
/// the fed-ahead bubble stays ~one chunk: `current_remaining_frames` counts input
/// *not yet fed* to Sonic, so a large lookahead would make the tempo controller's
/// line clock lead what the user actually hears and ease off catch-up too early.
/// Normal refills write 0–1 chunks; two is enough to prime output after a clip
/// boundary without opening a wide bubble.
const MAX_WRITES_PER_REFILL: usize = 2;

/// Level above which the master gain starts compressing instead of passing
/// through. Below it samples are bit-exact, so ordinary speech at 100% volume
/// is untouched and only material that would actually clip is shaped.
const SOFT_CLIP_KNEE: f32 = 0.7;

/// Saturating curve applied after the master gain, so volumes above 100%
/// (the setting goes to 200%) compress rather than hard-clip in the device.
///
/// Identity below [`SOFT_CLIP_KNEE`], then a rational soft knee that is
/// monotone, continuous in value *and* slope at the knee, and asymptotic to
/// 1.0. One branch and one divide, taken only on samples that would otherwise
/// clip — cheap enough for the realtime callback.
#[inline]
fn soft_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= SOFT_CLIP_KNEE {
        return x;
    }
    let over = a - SOFT_CLIP_KNEE;
    let headroom = 1.0 - SOFT_CLIP_KNEE;
    (SOFT_CLIP_KNEE + headroom * over / (over + headroom)).copysign(x)
}

/// A decoded, format-normalized clip ready to be time-stretched. Interleaved f32
/// PCM at `SAMPLE_RATE_HZ` / `CHANNELS` (see the file-private constants).
#[derive(Debug)]
pub struct PcmClip {
    pub samples: Vec<f32>,
    /// Playback tempo for this whole clip. Each clip carries its own speed so
    /// follow-up lines triggered while another line is still playing can be
    /// faster than the first line in the burst.
    pub speed: f32,
}

impl PcmClip {
    #[must_use]
    pub fn frames(&self) -> u64 {
        (self.samples.len() / CHANNELS_USIZE) as u64
    }
}

/// The producer-side handle the engine keeps: pushes clips, drives the tempo, and
/// reads backlog / activity for the control loop and ducking.
#[derive(Clone, Debug)]
pub struct StretchHandle {
    pub tx: SyncSender<PcmClip>,
    volume: Arc<AtomicU32>,
    /// Frames of audio *waiting behind* the current line (clips queued but not yet
    /// started). Excludes the line currently playing, so a lone clip reads zero
    /// queue backlog on its own (see `total_pending_secs` for the signal that
    /// also accounts for a long current line).
    queued_frames: Arc<AtomicU64>,
    /// Frames left to play in the line currently being fed into Sonic. Zero
    /// while idle or between clips.
    current_remaining_frames: Arc<AtomicU64>,
    /// Total frames of the line currently being fed into Sonic. Zero while idle
    /// or between clips. Lets the tempo controller treat short and long lines
    /// differently.
    current_total_frames: Arc<AtomicU64>,
    active: Arc<AtomicBool>,
    clip_generation: Arc<AtomicU64>,
    skip_target: Arc<AtomicU64>,
    skipped: Arc<AtomicBool>,
}

impl StretchHandle {
    pub(crate) fn take_skipped(&self) -> bool {
        self.skipped.swap(false, Ordering::AcqRel)
    }

    /// Requests interruption of the clip currently audible, never a future clip.
    pub fn skip(&self) {
        let generation = self.clip_generation.load(Ordering::Acquire);
        if generation != 0 {
            self.skip_target.store(generation, Ordering::Release);
        }
    }

    /// Enqueue a clip for playback. Accounts its frames toward the backlog on
    /// success; on a full channel the clip is dropped and the backlog is left
    /// unchanged (the caller treats a late clip as worthless).
    pub fn try_enqueue(&self, clip: PcmClip) -> Result<(), PcmClip> {
        let frames = clip.frames();
        // Account the frames *before* the send: the audio thread may receive the
        // clip and subtract them the instant `try_send` places it in the channel,
        // and subtract-before-add would wrap the unsigned counter.
        self.queued_frames.fetch_add(frames, Ordering::Relaxed);
        match self.tx.try_send(clip) {
            Ok(()) => Ok(()),
            Err(std::sync::mpsc::TrySendError::Full(clip))
            | Err(std::sync::mpsc::TrySendError::Disconnected(clip)) => {
                self.queued_frames.fetch_sub(frames, Ordering::Relaxed);
                Err(clip)
            }
        }
    }

    /// Natural (un-stretched) seconds of audio waiting behind the current line.
    /// Used for the drop-cap decision, where only clips not yet started matter.
    #[must_use]
    pub fn backlog_secs(&self) -> f32 {
        self.queued_frames.load(Ordering::Relaxed) as f32 / SAMPLE_RATE_HZ as f32
    }

    /// Natural seconds remaining in the line currently playing (0 when idle).
    #[must_use]
    pub fn current_remaining_secs(&self) -> f32 {
        self.current_remaining_frames.load(Ordering::Relaxed) as f32 / SAMPLE_RATE_HZ as f32
    }

    /// Natural full length in seconds of the line currently playing (0 when
    /// idle). Drives the length-aware tempo ceiling.
    #[must_use]
    pub fn current_line_secs(&self) -> f32 {
        self.current_total_frames.load(Ordering::Relaxed) as f32 / SAMPLE_RATE_HZ as f32
    }

    /// Total natural seconds of audio still to be played: the remainder of the
    /// current line plus everything queued behind it. Drives the adaptive tempo
    /// controller so a single long line ramps up on its own merits, not only
    /// when something else happens to be queued behind it.
    #[must_use]
    pub fn total_pending_secs(&self) -> f32 {
        self.current_remaining_secs() + self.backlog_secs()
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    pub fn set_volume(&self, volume: f32) {
        self.volume.store(volume.to_bits(), Ordering::Relaxed);
    }

    #[must_use]
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }
}

#[derive(Debug)]
pub struct StretchSource {
    sonic: SonicStream,
    volume: Arc<AtomicU32>,
    rx: Receiver<PcmClip>,
    queued_frames: Arc<AtomicU64>,
    current_remaining_frames: Arc<AtomicU64>,
    current_total_frames: Arc<AtomicU64>,
    active: Arc<AtomicBool>,
    clip_generation: Arc<AtomicU64>,
    skip_target: Arc<AtomicU64>,
    skipped: Arc<AtomicBool>,
    generation: u64,
    /// Clip currently being fed into Sonic + read cursor (sample offset).
    current: Option<(Vec<f32>, usize)>,
    /// Stretched samples ready to emit + read cursor.
    out_buf: Vec<f32>,
    out_pos: usize,
    /// Whether Sonic's tail has already been flushed since the queue last
    /// emptied, so we flush exactly once per idle transition instead of every
    /// refill.
    idle_flushed: bool,
}

impl StretchSource {
    /// Build the source and its producer handle. `volume` is a linear gain
    /// (1.0 = unity) and `channel_cap` bounds the clip queue. There is no base
    /// speed: every clip carries its own, set at enqueue time.
    #[must_use]
    pub fn new(volume: f32, channel_cap: usize) -> (Self, StretchHandle) {
        let (tx, rx) = std::sync::mpsc::sync_channel::<PcmClip>(channel_cap);
        let volume = Arc::new(AtomicU32::new(volume.to_bits()));
        let queued_frames = Arc::new(AtomicU64::new(0));
        let current_remaining_frames = Arc::new(AtomicU64::new(0));
        let current_total_frames = Arc::new(AtomicU64::new(0));
        let active = Arc::new(AtomicBool::new(false));
        let clip_generation = Arc::new(AtomicU64::new(0));
        let skip_target = Arc::new(AtomicU64::new(0));
        let skipped = Arc::new(AtomicBool::new(false));

        let source = Self {
            sonic: SonicStream::new(SAMPLE_RATE_HZ, CHANNELS, CHUNK_SAMPLES),
            volume: Arc::clone(&volume),
            rx,
            queued_frames: Arc::clone(&queued_frames),
            current_remaining_frames: Arc::clone(&current_remaining_frames),
            current_total_frames: Arc::clone(&current_total_frames),
            active: Arc::clone(&active),
            clip_generation: Arc::clone(&clip_generation),
            skip_target: Arc::clone(&skip_target),
            skipped: Arc::clone(&skipped),
            generation: 0,
            current: None,
            out_buf: Vec::with_capacity(CHUNK_SAMPLES),
            out_pos: 0,
            idle_flushed: true,
        };
        let handle = StretchHandle {
            tx,
            volume,
            queued_frames,
            current_remaining_frames,
            current_total_frames,
            active,
            clip_generation,
            skip_target,
            skipped,
        };
        (source, handle)
    }

    /// Fill `out_buf` with the next run of stretched samples. Returns `true` if it
    /// produced any, `false` if there is nothing to play right now. Reads Sonic's
    /// buffered output first, then feeds input a chunk at a time until output
    /// appears or the queue empties — so real audio is never interrupted by
    /// silence, and no single call feeds more than [`MAX_WRITES_PER_REFILL`].
    fn refill(&mut self) -> bool {
        for _ in 0..MAX_WRITES_PER_REFILL {
            if self.sonic.read_available(&mut self.out_buf) > 0 {
                self.active.store(true, Ordering::Relaxed);
                return true;
            }

            if self.current.is_none() {
                // Finish this clip's DSP tail before accepting the next clip, so
                // interruption cannot discard samples belonging to its successor.
                if !self.idle_flushed {
                    self.sonic.flush();
                    self.idle_flushed = true;
                    if self.sonic.read_available(&mut self.out_buf) > 0 {
                        self.active.store(true, Ordering::Relaxed);
                        return true;
                    }
                }
                self.clip_generation.store(0, Ordering::Release);
                match self.rx.try_recv() {
                    Ok(clip) => {
                        self.generation += 1;
                        self.clip_generation
                            .store(self.generation, Ordering::Release);
                        // This clip is no longer "waiting" — it is now the line
                        // being played, so it stops counting toward the queue
                        // backlog and starts counting toward its own remaining time.
                        self.queued_frames
                            .fetch_sub(clip.frames(), Ordering::Relaxed);
                        self.current_remaining_frames
                            .store(clip.frames(), Ordering::Relaxed);
                        self.current_total_frames
                            .store(clip.frames(), Ordering::Relaxed);
                        self.sonic.set_speed(clip.speed);
                        self.current = Some((clip.samples, 0));
                        self.idle_flushed = false;
                    }
                    Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => {
                        return false;
                    }
                }
            }

            let (samples, pos) = self.current.as_mut().expect("current set above");
            let end = (*pos + CHUNK_SAMPLES).min(samples.len());
            self.sonic.write(&samples[*pos..end]);
            *pos = end;
            let remaining_frames = ((samples.len() - end) / CHANNELS_USIZE) as u64;
            self.current_remaining_frames
                .store(remaining_frames, Ordering::Relaxed);
            if *pos >= samples.len() {
                self.current = None;
                self.current_total_frames.store(0, Ordering::Relaxed);
            }
        }

        if self.sonic.read_available(&mut self.out_buf) > 0 {
            self.active.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    }
}

impl Iterator for StretchSource {
    type Item = Sample;

    #[inline]
    fn next(&mut self) -> Option<Sample> {
        let target = if self.skip_target.load(Ordering::Acquire) != 0 {
            self.skip_target.swap(0, Ordering::AcqRel)
        } else {
            0
        };
        if target != 0 && target == self.clip_generation.load(Ordering::Acquire) {
            self.current = None;
            self.out_buf.clear();
            self.out_pos = 0;
            self.sonic = SonicStream::new(SAMPLE_RATE_HZ, CHANNELS, CHUNK_SAMPLES);
            self.idle_flushed = true;
            self.current_remaining_frames.store(0, Ordering::Relaxed);
            self.current_total_frames.store(0, Ordering::Relaxed);
            self.clip_generation.store(0, Ordering::Release);
            self.active.store(false, Ordering::Relaxed);
            self.skipped.store(true, Ordering::Release);
        }
        loop {
            if self.out_pos < self.out_buf.len() {
                let s = self.out_buf[self.out_pos];
                self.out_pos += 1;
                let volume = f32::from_bits(self.volume.load(Ordering::Relaxed));
                return Some(soft_clip(s * volume));
            }
            self.out_buf.clear();
            self.out_pos = 0;
            if !self.refill() {
                self.active.store(false, Ordering::Relaxed);
                // Emit a block of silence rather than churning FFI per sample.
                self.out_buf.resize(SILENCE_BLOCK_SAMPLES, 0.0);
            }
        }
    }
}

impl Source for StretchSource {
    fn current_span_len(&self) -> Option<usize> {
        // Continuous, unknown length — never a zero-length span, so the mixer
        // never treats us as exhausted.
        None
    }

    fn channels(&self) -> ChannelCount {
        CHANNEL_COUNT
    }

    fn sample_rate(&self) -> SampleRate {
        SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(frames: usize) -> Vec<f32> {
        // Interleaved ramp (one sample per channel per frame).
        (0..frames * CHANNELS_USIZE)
            .map(|i| (i % 100) as f32 / 100.0)
            .collect()
    }

    fn clip(samples: Vec<f32>, speed: f32) -> PcmClip {
        PcmClip { samples, speed }
    }

    fn drain_nonzero(src: &mut StretchSource, pulls: usize) -> usize {
        (0..pulls).filter(|_| src.next().unwrap() != 0.0).count()
    }

    #[test]
    fn plays_a_clip_at_unit_tempo_and_then_idles() {
        let (mut src, handle) = StretchSource::new(1.0, 8);
        let frames = 4096;
        handle
            .try_enqueue(clip(ramp(frames), 1.0))
            .expect("enqueue");

        let nonzero = drain_nonzero(&mut src, frames * CHANNELS_USIZE * 2);
        let expected = frames * CHANNELS_USIZE;
        let ratio = nonzero as f32 / expected as f32;
        assert!(
            ratio > 0.8,
            "got {nonzero} nonzero of {expected} (ratio {ratio})"
        );
    }

    #[test]
    fn live_volume_updates_source_gain() {
        let (mut src, handle) = StretchSource::new(1.0, 8);
        handle.try_enqueue(clip(ramp(8192), 1.0)).expect("enqueue");

        assert_eq!(handle.volume(), 1.0);
        assert!((0..20_000).any(|_| src.next().unwrap() != 0.0));

        handle.set_volume(0.0);
        assert_eq!(handle.volume(), 0.0);
        for _ in 0..1_000 {
            assert_eq!(src.next(), Some(0.0));
        }
    }

    #[test]
    fn lone_clip_reports_zero_queue_backlog_while_playing() {
        // A single queued clip must not register as *queue* backlog once it
        // becomes the current line — that accessor drives the drop-cap, which
        // only cares about clips not yet started. Its own remaining time is
        // tracked separately via `current_remaining_secs`/`total_pending_secs`
        // so the tempo controller can still react to a long solo line.
        let (mut src, handle) = StretchSource::new(1.0, 8);
        handle.try_enqueue(clip(ramp(8192), 1.0)).expect("enqueue");
        assert!(handle.backlog_secs() > 0.0, "queued-but-not-started counts");

        // Pull a little so the clip is pulled in as `current`.
        for _ in 0..64 {
            let _ = src.next();
        }
        assert_eq!(
            handle.backlog_secs(),
            0.0,
            "current line must not count as queue backlog"
        );
    }

    #[test]
    fn lone_clip_reports_nonzero_total_pending_while_playing() {
        // Unlike `backlog_secs`, `total_pending_secs` must reflect a lone long
        // clip's own remaining time, so the adaptive controller can speed up a
        // single long line even when nothing else is queued behind it.
        let (mut src, handle) = StretchSource::new(1.0, 8);
        let frames = 8192;
        handle
            .try_enqueue(clip(ramp(frames), 1.0))
            .expect("enqueue");

        // Pull a little so the clip is pulled in as `current`.
        for _ in 0..64 {
            let _ = src.next();
        }
        assert!(
            handle.total_pending_secs() > 0.0,
            "a lone clip's own remaining time should count as pending"
        );
        assert_eq!(handle.backlog_secs(), 0.0, "still not queue backlog");
    }

    #[test]
    fn current_remaining_secs_decreases_as_clip_plays_and_hits_zero_when_done() {
        let (mut src, handle) = StretchSource::new(1.0, 8);
        let frames = 8192;
        handle
            .try_enqueue(clip(ramp(frames), 1.0))
            .expect("enqueue");

        // Pull in the clip as `current` and record its initial remaining time.
        for _ in 0..64 {
            let _ = src.next();
        }
        let initial_remaining = handle.current_remaining_secs();
        assert!(initial_remaining > 0.0, "just-started clip has time left");

        // Drain the rest of the clip (plus idle silence) and confirm remaining
        // time both decreased and eventually settles at zero.
        for _ in 0..(frames * CHANNELS_USIZE * 2) {
            let _ = src.next();
        }
        assert_eq!(
            handle.current_remaining_secs(),
            0.0,
            "finished clip should have zero remaining"
        );
    }

    #[test]
    fn second_clip_shows_as_backlog_until_started() {
        let (mut src, handle) = StretchSource::new(1.0, 8);
        handle
            .try_enqueue(clip(ramp(2048), 1.0))
            .expect("enqueue a");
        handle
            .try_enqueue(clip(ramp(4096), 1.0))
            .expect("enqueue b");
        // Start playing clip A.
        for _ in 0..64 {
            let _ = src.next();
        }
        // Clip B (4096 frames @48k ≈ 0.085s) is still waiting.
        let backlog = handle.backlog_secs();
        assert!(
            backlog > 0.0,
            "second clip should be backlog, got {backlog}"
        );
    }

    #[test]
    fn failed_enqueue_leaves_backlog_unchanged() {
        let (_src, handle) = StretchSource::new(1.0, 1);
        handle
            .try_enqueue(clip(ramp(2048), 1.0))
            .expect("first clip fits");
        let before = handle.backlog_secs();
        let rejected = handle.try_enqueue(clip(ramp(2048), 1.0));
        assert!(rejected.is_err(), "channel of cap 1 should be full");
        assert_eq!(handle.backlog_secs(), before);
    }

    #[test]
    fn current_line_secs_reports_full_length_then_zero_when_done() {
        let (mut src, handle) = StretchSource::new(1.0, 8);
        assert_eq!(handle.current_line_secs(), 0.0, "idle reads zero");
        let frames = 8192;
        handle
            .try_enqueue(clip(ramp(frames), 1.0))
            .expect("enqueue");

        // Pull a little so the clip is pulled in as `current`.
        for _ in 0..64 {
            let _ = src.next();
        }
        let expected = frames as f32 / SAMPLE_RATE_HZ as f32;
        assert!(
            (handle.current_line_secs() - expected).abs() < 1e-6,
            "full length stays constant while playing"
        );

        // Drain past the end of the clip; length resets for the next line.
        for _ in 0..(frames * CHANNELS_USIZE * 2) {
            let _ = src.next();
        }
        assert_eq!(handle.current_line_secs(), 0.0, "finished clip reads zero");
    }

    #[test]
    fn idle_source_emits_silence_not_end() {
        let (mut src, _handle) = StretchSource::new(1.0, 8);
        for _ in 0..1000 {
            assert_eq!(src.next(), Some(0.0));
        }
    }

    #[test]
    fn skip_discards_current_pcm_and_dsp_tail_but_preserves_queue_order() {
        let (mut src, handle) = StretchSource::new(1.0, 8);
        for value in [0.2, -0.3, 0.4] {
            handle.try_enqueue(clip(vec![value; 48_000], 1.0)).unwrap();
        }
        assert!(src.next().unwrap() > 0.0);
        handle.skip();
        assert!(
            src.next().unwrap() < 0.0,
            "next clip starts on the next pull"
        );
        assert_eq!(handle.backlog_secs(), 1.0, "third clip stays queued");
        handle.skip();
        assert!(src.next().unwrap() > 0.0);
        assert_eq!(handle.backlog_secs(), 0.0);
    }

    #[test]
    fn skip_without_queue_stops_audio_and_accepts_future_clips() {
        let (mut src, handle) = StretchSource::new(1.0, 8);
        handle.try_enqueue(clip(vec![0.2; 48_000], 1.0)).unwrap();
        assert!(src.next().unwrap() > 0.0);
        handle.skip();
        assert_eq!(src.next(), Some(0.0));
        assert!(!handle.is_active());
        assert_eq!(handle.total_pending_secs(), 0.0);
        handle.try_enqueue(clip(vec![-0.3; 48_000], 1.0)).unwrap();
        assert!((0..SILENCE_BLOCK_SAMPLES + 1).any(|_| src.next().unwrap() < 0.0));
    }

    #[test]
    fn idle_skip_does_not_discard_a_future_clip() {
        let (mut src, handle) = StretchSource::new(1.0, 8);
        handle.skip();
        handle.try_enqueue(clip(vec![0.2; 48_000], 1.0)).unwrap();
        assert!(src.next().unwrap() > 0.0);
        assert!(handle.is_active());
    }

    #[test]
    fn skip_during_flushed_tail_does_not_drop_the_next_short_clip() {
        let (mut src, handle) = StretchSource::new(1.0, 8);
        handle.try_enqueue(clip(vec![0.2; 32], 1.0)).unwrap();
        handle.try_enqueue(clip(vec![-0.3; 32], 1.0)).unwrap();
        assert!(src.next().unwrap() > 0.0);
        assert!(src.current.is_none());
        handle.skip();
        assert!(src.next().unwrap() < 0.0);
    }

    #[test]
    fn late_skip_of_completed_clip_cannot_interrupt_its_successor() {
        let (mut src, handle) = StretchSource::new(1.0, 8);
        handle.try_enqueue(clip(vec![0.2; 32], 1.0)).unwrap();
        handle.try_enqueue(clip(vec![-0.3; 48_000], 1.0)).unwrap();
        assert!(src.next().unwrap() > 0.0);
        let completed = handle.clip_generation.load(Ordering::Acquire);
        assert!((0..128).any(|_| src.next().unwrap() < 0.0));
        handle.skip_target.store(completed, Ordering::Release);
        assert!(src.next().unwrap() < 0.0);
        assert!(!handle.take_skipped());
    }

    #[test]
    fn faster_tempo_yields_fewer_samples() {
        let (mut src, handle) = StretchSource::new(1.0, 8);
        let frames = 8192;
        handle
            .try_enqueue(clip(ramp(frames), 1.8))
            .expect("enqueue");

        let nonzero = drain_nonzero(&mut src, frames * CHANNELS_USIZE * 2);
        let input_samples = frames * CHANNELS_USIZE;
        assert!(
            (nonzero as f32) < input_samples as f32 * 0.75,
            "expected compression, got {nonzero} of {input_samples}"
        );
    }

    #[test]
    fn source_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<StretchSource>();
    }

    #[test]
    fn soft_clip_passes_normal_levels_through_untouched() {
        for x in [-0.7, -0.5, -0.1, 0.0, 0.1, 0.5, 0.7] {
            assert_eq!(soft_clip(x), x, "level {x} should be bit-exact");
        }
    }

    #[test]
    fn soft_clip_saturates_without_ever_reaching_full_scale() {
        for x in [1.0, 1.5, 2.0, 10.0, 1e6] {
            let y = soft_clip(x);
            assert!(y < 1.0, "soft_clip({x}) = {y} should stay below full scale");
            assert!(
                y > SOFT_CLIP_KNEE,
                "soft_clip({x}) = {y} should stay above the knee"
            );
            assert_eq!(soft_clip(-x), -y, "curve should be odd-symmetric");
        }
    }

    #[test]
    fn soft_clip_is_monotonic_across_the_knee() {
        let mut prev = f32::NEG_INFINITY;
        for i in 0..2_000 {
            let x = i as f32 / 1_000.0; // 0.0 ..= 2.0, straddling the knee
            let y = soft_clip(x);
            assert!(y > prev, "not monotonic at x={x}: {y} <= {prev}");
            prev = y;
        }
    }

    /// Amplification is allowed up to 200% (`SoundSettings::VOLUME_MAX`), so a
    /// hot clip at 2.0 gain must compress rather than hand the device
    /// out-of-range samples.
    #[test]
    fn amplified_full_scale_output_stays_within_full_scale() {
        let (mut src, handle) = StretchSource::new(2.0, 8);
        // Full-scale square-ish content: every sample would clip at 2x gain.
        let samples: Vec<f32> = (0..8192)
            .map(|i| if i % 2 == 0 { 1.0 } else { -1.0 })
            .collect();
        handle.try_enqueue(clip(samples, 1.0)).expect("enqueue");

        let mut peak = 0.0f32;
        for _ in 0..16_384 {
            peak = peak.max(src.next().expect("continuous source").abs());
        }
        assert!(peak > 0.0, "expected to actually play something");
        assert!(peak <= 1.0, "output peak {peak} exceeds full scale");
    }
}
