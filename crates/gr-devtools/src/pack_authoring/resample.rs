//! Sample-rate conversion for clip import: brings decoded mono PCM to
//! `gr-opus`'s fixed rate, since Opus only accepts a fixed set of native
//! sample rates.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync};

const MONO: usize = 1;

/// Only a starting point: `FixedSync::Both` lets rubato pick the exact chunk
/// geometry, and `process_all_into_buffer` trims the filter delay.
const CHUNK_FRAMES: usize = 1024;

/// Resamples a full mono clip from `source_rate` to
/// [`gr_opus::SAMPLE_RATE_HZ`].
///
/// The result has exactly `ceil(pcm.len() * 48000 / source_rate)` frames, so
/// its duration depends only on the rate ratio.
pub(super) fn to_opus_rate(pcm: &[f32], source_rate: u32) -> Result<Vec<f32>, String> {
    // Only this function calls trait methods of `Resampler`.
    use rubato::Resampler;

    let target_rate: usize = gr_opus::SAMPLE_RATE_HZ as usize;
    let mut resampler: Fft<f32> = Fft::new(
        source_rate as usize,
        target_rate,
        CHUNK_FRAMES,
        MONO,
        FixedSync::Both,
    )
    .map_err(|e| format!("nie udało się utworzyć resamplera: {e}"))?;

    let input = InterleavedSlice::new(pcm, MONO, pcm.len())
        .map_err(|e| format!("nieprawidłowy bufor wejściowy resamplera: {e}"))?;
    let output_capacity: usize = resampler.process_all_needed_output_len(pcm.len());
    let mut output: Vec<f32> = vec![0.0; output_capacity];
    let mut output_adapter = InterleavedSlice::new_mut(&mut output, MONO, output_capacity)
        .map_err(|e| format!("nieprawidłowy bufor wyjściowy resamplera: {e}"))?;

    let (_, produced) = resampler
        .process_all_into_buffer(&input, &mut output_adapter, pcm.len(), None)
        .map_err(|e| format!("resampling nie powiódł się: {e}"))?;

    // rubato sizes its result with a floating-point `ceil(ratio * len)`, which
    // can land one frame past the exact rational length (44.1k -> 48k of one
    // second gives 48001). Cap at the integer length.
    let exact_frames: usize = (pcm.len() * target_rate).div_ceil(source_rate as usize);
    output.truncate(produced.min(exact_frames));
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq_hz: f32, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| (2.0 * std::f32::consts::PI * freq_hz * i as f32 / rate as f32).sin() * 0.5)
            .collect()
    }

    #[test]
    fn upsampling_preserves_duration_and_signal() {
        let out = to_opus_rate(&sine(440.0, 44_100, 4_410), 44_100).expect("resample succeeds");

        assert_eq!(out.len(), 4_800, "0.1 s of input must stay 0.1 s at 48 kHz");
        let peak = out.iter().fold(0.0f32, |max, &x| max.max(x.abs()));
        assert!(
            peak > 0.4,
            "resampled signal looks attenuated (peak {peak})"
        );
    }

    #[test]
    fn output_length_follows_rate_ratio() {
        let cases = [
            (44_100u32, 44_100usize, 48_000usize),
            (16_000, 16_000, 48_000),
            (22_050, 2_205, 4_800),
        ];
        for (rate, input_len, expected) in cases {
            let out = to_opus_rate(&vec![0.0; input_len], rate).expect("resample succeeds");
            assert_eq!(out.len(), expected, "{rate} Hz, {input_len} samples");
        }
    }

    #[test]
    fn downsampling_from_a_higher_rate() {
        let out = to_opus_rate(&sine(440.0, 96_000, 9_600), 96_000).expect("resample succeeds");

        assert_eq!(out.len(), 4_800, "0.1 s of input must stay 0.1 s at 48 kHz");
    }

    #[test]
    fn zero_source_rate_is_rejected() {
        let result = to_opus_rate(&[0.0; 16], 0);

        assert!(result.is_err(), "a 0 Hz source has no valid conversion");
    }
}
