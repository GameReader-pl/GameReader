//! Process-wide, lock-free accounting for what an [`import_pack_clips`]
//! batch actually spent its time on.
//!
//! [`import_pack_clips`]: super::clips::import_pack_clips
//!
//! This exists because the transcode pipeline is only ever exercised through
//! the wizard's Audio step, where the single end-to-end number it reports
//! can't distinguish "symphonia's Vorbis decoder is slow" from "our own
//! buffering is slow" — so every optimisation attempt would otherwise be a
//! guess. `examples/transcode_bench.rs` reads these counters to get a
//! per-stage breakdown; nothing in the app does.
//!
//! Deliberately plain relaxed atomics rather than a feature flag or a
//! threaded-through context struct: the counters are touched a handful of
//! times per *file*, so at the observed few-hundred-files-per-second rate
//! their cost is unmeasurable, and keeping them always-on means the numbers
//! are available from a stock build with no rebuild dance.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Sample rates the histogram tracks individually. Covers every rate Opus
/// itself supports plus the ones game audio actually ships at; anything else
/// lands in [`Stats::other_rate_files`].
const TRACKED_RATES: [u32; 9] = [
    8_000, 11_025, 12_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000,
];

macro_rules! counters {
    ($($name:ident),+ $(,)?) => {
        $(static $name: AtomicU64 = AtomicU64::new(0);)+
    };
}

counters!(
    OPEN_PROBE_NANOS,
    DECODE_NANOS,
    RESAMPLE_NANOS,
    ENCODE_NANOS,
    WRITE_NANOS,
    COPY_NANOS,
    TRANSCODED_FILES,
    COPIED_FILES,
    DECODED_SAMPLES,
    DECODED_MICROS,
    OTHER_RATE_FILES,
);

static RATE_HISTOGRAM: [AtomicU64; TRACKED_RATES.len()] =
    [const { AtomicU64::new(0) }; TRACKED_RATES.len()];

/// Adds `nanos` to a counter. Relaxed is correct here: these are pure
/// statistics with no happens-before relationship to anything else, and
/// [`snapshot`] is only ever read after the batch's rayon join has already
/// established the ordering.
fn add(counter: &AtomicU64, nanos: u64) {
    counter.fetch_add(nanos, Ordering::Relaxed);
}

/// Times `f`, adding its duration to `counter`, and returns its value.
pub(super) fn time<T>(counter: &'static AtomicU64, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = f();
    add(
        counter,
        start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64,
    );
    value
}

/// Stage accessors, so `clips.rs` names a stage rather than a static.
pub(super) mod stage {
    use super::*;

    pub(in crate::pack_authoring) fn open_probe() -> &'static AtomicU64 {
        &OPEN_PROBE_NANOS
    }
    pub(in crate::pack_authoring) fn decode() -> &'static AtomicU64 {
        &DECODE_NANOS
    }
    pub(in crate::pack_authoring) fn resample() -> &'static AtomicU64 {
        &RESAMPLE_NANOS
    }
    pub(in crate::pack_authoring) fn encode() -> &'static AtomicU64 {
        &ENCODE_NANOS
    }
    pub(in crate::pack_authoring) fn write() -> &'static AtomicU64 {
        &WRITE_NANOS
    }
    pub(in crate::pack_authoring) fn copy() -> &'static AtomicU64 {
        &COPY_NANOS
    }
}

/// Records that one source file was decoded at `rate` and produced
/// `samples` mono samples.
pub(super) fn record_source(rate: u32, samples: usize) {
    TRANSCODED_FILES.fetch_add(1, Ordering::Relaxed);
    DECODED_SAMPLES.fetch_add(samples as u64, Ordering::Relaxed);
    // Accumulated as a duration rather than derived from the sample total
    // later: the count is taken *before* resampling, so a mixed-rate corpus
    // has no single divisor that turns samples back into seconds.
    if rate > 0 {
        let micros = samples as u64 * 1_000_000 / u64::from(rate);
        DECODED_MICROS.fetch_add(micros, Ordering::Relaxed);
    }
    match TRACKED_RATES.iter().position(|&r| r == rate) {
        Some(index) => {
            RATE_HISTOGRAM[index].fetch_add(1, Ordering::Relaxed);
        }
        None => {
            OTHER_RATE_FILES.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Records that one source file was already Opus and got byte-copied.
pub(super) fn record_copy() {
    COPIED_FILES.fetch_add(1, Ordering::Relaxed);
}

/// A read of every counter. All durations are summed across worker threads,
/// so they add up to roughly `wall_clock * thread_count`, not to wall clock.
#[derive(Debug, Default, Clone)]
pub struct Stats {
    pub open_probe_secs: f64,
    pub decode_secs: f64,
    pub resample_secs: f64,
    pub encode_secs: f64,
    pub write_secs: f64,
    pub copy_secs: f64,
    /// Files that went through the full decode/resample/encode path.
    pub transcoded_files: u64,
    /// Files that were already `.opus` and were copied verbatim.
    pub copied_files: u64,
    /// Total mono samples decoded, counted at each source's own rate.
    pub decoded_samples: u64,
    /// Wall duration of the audio those samples represent, summed per file
    /// at that file's own sample rate.
    pub decoded_audio_secs: f64,
    /// `(sample_rate, file_count)` for every rate that occurred at least
    /// once, most common first.
    pub rate_histogram: Vec<(u32, u64)>,
    /// Files whose source rate wasn't one of the tracked sample rates.
    pub other_rate_files: u64,
}

fn secs(counter: &AtomicU64) -> f64 {
    counter.load(Ordering::Relaxed) as f64 / 1_000_000_000.0
}

/// Reads every counter. Call after the batch has finished.
pub fn snapshot() -> Stats {
    let mut rate_histogram: Vec<(u32, u64)> = TRACKED_RATES
        .iter()
        .zip(RATE_HISTOGRAM.iter())
        .filter_map(|(&rate, count)| match count.load(Ordering::Relaxed) {
            0 => None,
            n => Some((rate, n)),
        })
        .collect();
    rate_histogram.sort_by_key(|b| std::cmp::Reverse(b.1));

    Stats {
        open_probe_secs: secs(&OPEN_PROBE_NANOS),
        decode_secs: secs(&DECODE_NANOS),
        resample_secs: secs(&RESAMPLE_NANOS),
        encode_secs: secs(&ENCODE_NANOS),
        write_secs: secs(&WRITE_NANOS),
        copy_secs: secs(&COPY_NANOS),
        transcoded_files: TRANSCODED_FILES.load(Ordering::Relaxed),
        copied_files: COPIED_FILES.load(Ordering::Relaxed),
        decoded_samples: DECODED_SAMPLES.load(Ordering::Relaxed),
        decoded_audio_secs: DECODED_MICROS.load(Ordering::Relaxed) as f64 / 1_000_000.0,
        rate_histogram,
        other_rate_files: OTHER_RATE_FILES.load(Ordering::Relaxed),
    }
}

/// Zeroes every counter, so a benchmark can measure one batch in isolation.
pub fn reset() {
    for counter in [
        &OPEN_PROBE_NANOS,
        &DECODE_NANOS,
        &RESAMPLE_NANOS,
        &ENCODE_NANOS,
        &WRITE_NANOS,
        &COPY_NANOS,
        &TRANSCODED_FILES,
        &COPIED_FILES,
        &DECODED_SAMPLES,
        &DECODED_MICROS,
        &OTHER_RATE_FILES,
    ] {
        counter.store(0, Ordering::Relaxed);
    }
    for counter in &RATE_HISTOGRAM {
        counter.store(0, Ordering::Relaxed);
    }
}
