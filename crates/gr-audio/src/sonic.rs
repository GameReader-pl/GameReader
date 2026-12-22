//! Safe RAII wrapper over libsonic (`sonic-rs-sys`) for pitch-preserving time-stretching.
//!
//! Unsafe is confined to this module; everything else in the crate is safe Rust.
#![allow(unsafe_code)]

use std::fmt;
use std::os::raw::c_int;

use sonic_rs_sys::{
    sonicCreateStream, sonicDestroyStream, sonicFlushStream, sonicReadFloatFromStream,
    sonicSamplesAvailable, sonicSetSpeed, sonicStream, sonicWriteFloatToStream,
};

/// A libsonic stream that time-stretches interleaved f32 PCM without changing pitch
/// (unlike naive resampling, which makes sped-up speech sound squeaky).
///
/// # Input range
///
/// Input samples are clamped to `[-1, 1]` on the way in. libsonic is an int16
/// engine and its float entry point does an unsaturated `sample * 32767.0f`
/// store into a `short` (`sonic.c:519`, unlike its int16 path which clamps
/// properly at `sonic.c:272`). An out-of-range sample is therefore an
/// out-of-range float→int conversion: on x86-64 it truncates and wraps *with a
/// sign flip*, turning a 1.02 peak into a full-scale negative spike — an
/// audible click. Upholding that precondition is this module's job, since this
/// is where the `unsafe` lives; do not remove the clamp on the grounds that
/// callers already bound their samples.
pub struct SonicStream {
    raw: sonicStream,
    channels: usize,
    /// Clamped copy of the caller's input, reused across writes so the
    /// realtime path does not allocate per buffer. Pre-sized to `input_chunk`
    /// samples at construction so even the first write — which is the only
    /// one that historically had to grow the buffer — is allocation-free.
    in_buf: Vec<f32>,
}

impl SonicStream {
    /// Creates a stream for the given output `sample_rate` and channel count.
    ///
    /// `input_chunk` is the largest number of samples a single `write` will
    /// pass in; the internal scratch buffer is pre-sized to that capacity so
    /// the realtime path never allocates. Callers that only use
    /// [`write`](Self::write) should pass the per-write chunk size; callers
    /// using the test-only batch API can pass the largest input length they
    /// expect.
    pub fn new(sample_rate: u32, channels: u16, input_chunk: usize) -> Self {
        let channels = channels.max(1);
        // SAFETY: allocates a new sonic stream; returns null only on allocation failure,
        // which we treat as fatal (consistent with the rest of the codebase's policy).
        let raw = unsafe { sonicCreateStream(sample_rate as c_int, c_int::from(channels)) };
        assert!(
            !raw.is_null(),
            "sonicCreateStream returned null (out of memory)"
        );
        Self {
            raw,
            channels: channels as usize,
            in_buf: Vec::with_capacity(input_chunk),
        }
    }

    /// Fills `in_buf` with `input` clamped to the range libsonic can represent.
    /// See the type-level "Input range" note for why this is mandatory.
    fn clamp_into_in_buf(&mut self, input: &[f32]) {
        self.in_buf.clear();
        // Capacity was pre-sized to the largest chunk the caller will write,
        // so the `reserve` here is a no-op except for the very first write
        // of a stream that was built with an under-sized hint.
        self.in_buf.reserve(input.len());
        self.in_buf.extend(input.iter().map(|s| s.clamp(-1.0, 1.0)));
    }

    /// Returns `input` time-stretched by `speed` (`> 1.0` = faster/shorter), pitch
    /// preserved. `input` is interleaved f32 PCM with the channel count this stream was
    /// created for. A `speed` of 1.0 is returned unchanged.
    ///
    /// Only used by unit tests today; kept under `#[cfg(test)]` so it cannot
    /// pull an allocation into the production realtime path.
    #[cfg(test)]
    pub fn process(&mut self, input: &[f32], speed: f32) -> Vec<f32> {
        if (speed - 1.0).abs() < f32::EPSILON || input.is_empty() {
            return input.to_vec();
        }

        let frames_in = (input.len() / self.channels) as c_int;
        let mut out: Vec<f32> = Vec::with_capacity(input.len());
        self.clamp_into_in_buf(input);

        // SAFETY: `self.raw` is a valid, live stream. `self.in_buf` holds exactly
        // `input.len()` floats, so it is read for exactly `frames_in * channels`.
        // For each read we grow `out` so the destination holds `avail * channels`
        // floats before passing its pointer.
        unsafe {
            sonicSetSpeed(self.raw, speed);
            if frames_in > 0 {
                sonicWriteFloatToStream(self.raw, self.in_buf.as_ptr(), frames_in);
            }
            sonicFlushStream(self.raw);

            loop {
                let avail = sonicSamplesAvailable(self.raw);
                if avail <= 0 {
                    break;
                }
                let start = out.len();
                let need = avail as usize * self.channels;
                out.reserve(need);
                // SAFETY: `reserve` guarantees capacity for `need` more
                // elements past the current length, so `spare_capacity_mut`
                // points to that many writable f32 slots.
                let frames_read =
                    sonicReadFloatFromStream(self.raw, out.as_mut_ptr().add(start), avail);
                if frames_read <= 0 {
                    break;
                }
                // SAFETY: `frames_read` came from libsonic for the same
                // pointer/length we just passed; libsonic wrote exactly
                // `frames_read * channels` floats into the spare capacity.
                out.set_len(start + frames_read as usize * self.channels);
            }
        }

        out
    }

    /// Sets the tempo for subsequent [`write`](Self::write)s. Cheap; safe to
    /// call every buffer. `speed > 1.0` = faster/shorter, pitch preserved.
    pub fn set_speed(&mut self, speed: f32) {
        // SAFETY: `self.raw` is a valid, live stream.
        unsafe { sonicSetSpeed(self.raw, speed) };
    }

    /// Feeds interleaved f32 PCM into the stream at the current speed. Output is
    /// pulled separately with [`read_available`](Self::read_available); a `> 1.0`
    /// speed means fewer samples come out than went in.
    pub fn write(&mut self, input: &[f32]) {
        if input.is_empty() {
            return;
        }
        let frames_in = (input.len() / self.channels) as c_int;
        if frames_in == 0 {
            return;
        }
        self.clamp_into_in_buf(input);
        // SAFETY: `self.in_buf` holds exactly `input.len()` floats, so it is read
        // for exactly `frames_in * channels`; `self.raw` is a valid, live stream.
        unsafe { sonicWriteFloatToStream(self.raw, self.in_buf.as_ptr(), frames_in) };
    }

    /// Signals end-of-input so the stream emits its buffered tail. Call when the
    /// input queue drains; do not call between chunks of a continuous stream.
    pub fn flush(&mut self) {
        // SAFETY: `self.raw` is a valid, live stream.
        unsafe { sonicFlushStream(self.raw) };
    }

    /// Drains all currently available processed samples, appending them to `out`.
    /// Returns the number of samples (not frames) appended.
    pub fn read_available(&mut self, out: &mut Vec<f32>) -> usize {
        let start = out.len();
        // SAFETY: for each read we grow `out` so the destination holds
        // `avail * channels` floats before passing its pointer; `self.raw` is live.
        unsafe {
            loop {
                let avail = sonicSamplesAvailable(self.raw);
                if avail <= 0 {
                    break;
                }
                let at = out.len();
                let need = avail as usize * self.channels;
                out.reserve(need);
                // SAFETY: `reserve` guarantees capacity for `need` more
                // elements past `at`, so the pointer below points to that
                // many writable f32 slots. libsonic then writes up to
                // `avail * channels` floats into that region.
                let frames_read =
                    sonicReadFloatFromStream(self.raw, out.as_mut_ptr().add(at), avail);
                if frames_read <= 0 {
                    break;
                }
                // SAFETY: `frames_read` came from libsonic for the same
                // pointer/length we just passed; libsonic wrote exactly
                // `frames_read * channels` floats into the spare capacity.
                out.set_len(at + frames_read as usize * self.channels);
            }
        }
        out.len() - start
    }
}

// SAFETY: the raw libsonic stream is not thread-safe, but a `SonicStream` is
// only ever touched from a single thread at a time (the audio callback thread
// inside `StretchSource::next`). It is moved onto that thread once and never
// shared; no other thread holds a reference to the FFI pointer.
unsafe impl Send for SonicStream {}

impl Drop for SonicStream {
    fn drop(&mut self) {
        // SAFETY: `self.raw` was created in `new` and is destroyed exactly once here.
        unsafe { sonicDestroyStream(self.raw) };
    }
}

impl fmt::Debug for SonicStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SonicStream")
            .field("channels", &self.channels)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::SonicStream;
    use std::f32::consts::PI;

    fn sine(freq: f32, rate: u32, samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|i| (2.0 * PI * freq * i as f32 / rate as f32).sin())
            .collect()
    }

    /// Estimates a clean sine's frequency from its zero-crossing rate.
    fn zero_crossing_freq(samples: &[f32], rate: u32) -> f32 {
        if samples.len() < 2 {
            return 0.0;
        }
        let crossings = samples
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        crossings as f32 * rate as f32 / (2.0 * samples.len() as f32)
    }

    #[test]
    fn double_speed_halves_length_and_preserves_pitch() {
        let rate = 44_100;
        let freq = 440.0;
        let input = sine(freq, rate, rate as usize); // 1 second, mono

        let mut sonic = SonicStream::new(rate, 1, rate as usize);
        let out = sonic.process(&input, 2.0);

        let ratio = out.len() as f32 / input.len() as f32;
        assert!((ratio - 0.5).abs() < 0.1, "length ratio was {ratio}");

        let f_in = zero_crossing_freq(&input, rate);
        let f_out = zero_crossing_freq(&out, rate);
        assert!(
            (f_out - f_in).abs() < 30.0,
            "pitch shifted: in={f_in}Hz out={f_out}Hz"
        );
    }

    #[test]
    fn unit_speed_returns_input_unchanged() {
        let input = sine(440.0, 44_100, 1_000);
        let mut sonic = SonicStream::new(44_100, 1, 1_000);
        assert_eq!(sonic.process(&input, 1.0), input);
    }

    #[test]
    fn incremental_write_read_flush_matches_process_length() {
        let rate = 44_100;
        let input = sine(440.0, rate, rate as usize); // 1s mono
        let speed = 1.5;

        let batch = SonicStream::new(rate, 1, input.len()).process(&input, speed);

        let mut sonic = SonicStream::new(rate, 1, 1024);
        sonic.set_speed(speed);
        let mut out = Vec::new();
        for chunk in input.chunks(1024) {
            sonic.write(chunk);
            sonic.read_available(&mut out);
        }
        sonic.flush();
        sonic.read_available(&mut out);

        let ratio = out.len() as f32 / batch.len() as f32;
        assert!(
            (ratio - 1.0).abs() < 0.02,
            "incremental len {} vs batch {}",
            out.len(),
            batch.len()
        );
    }

    #[test]
    fn read_available_on_empty_stream_yields_nothing() {
        let mut sonic = SonicStream::new(48_000, 1, 1024);
        let mut out = Vec::new();
        assert_eq!(sonic.read_available(&mut out), 0);
        assert!(out.is_empty());
    }

    /// Regression: libsonic is an int16 engine whose float entry point does an
    /// unsaturated `sample * 32767.0f` store into a `short` (`sonic.c:519`), so
    /// an out-of-range input wraps *with a sign flip* — a full-scale click.
    /// Opus's float decoder routinely overshoots ±1.0, so the wrapper must
    /// clamp. A constant +1.2 must never come back out negative.
    #[test]
    fn hot_input_never_wraps_to_the_opposite_polarity() {
        let mut sonic = SonicStream::new(48_000, 1, 4096);
        sonic.set_speed(1.0);
        sonic.write(&[1.2f32; 4096]);
        sonic.flush();
        let mut out = Vec::new();
        sonic.read_available(&mut out);

        assert!(!out.is_empty(), "expected output for a full input block");
        let min = out.iter().copied().fold(f32::MAX, f32::min);
        assert!(
            min >= 0.0,
            "positive input came back negative (min={min}) — int16 wraparound"
        );
    }

    /// The clamp must also bound the magnitude, so nothing downstream (the
    /// master gain, the mixer, the device) is handed an out-of-range sample.
    #[test]
    fn hot_input_is_bounded_to_full_scale() {
        let mut sonic = SonicStream::new(48_000, 1, 8192);
        sonic.set_speed(1.3);
        let hot: Vec<f32> = sine(220.0, 48_000, 8192).iter().map(|s| s * 1.5).collect();
        sonic.write(&hot);
        sonic.flush();
        let mut out = Vec::new();
        sonic.read_available(&mut out);

        assert!(!out.is_empty(), "expected stretched output");
        let peak = out.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(peak <= 1.0 + 1e-3, "output peak {peak} exceeds full scale");
    }
}
