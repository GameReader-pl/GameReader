//! Opus decode for the audio engine.
//!
//! Clips from voice packs are Opus-encoded at `gr-opus`'s fixed 48kHz mono
//! format, which is exactly what [`crate::stretch_source::StretchSource`]
//! consumes (`SAMPLE_RATE_HZ` / `CHANNELS`) — unlike the old Vorbis path,
//! no resample/remix step is needed here; that work now happens once at
//! authoring time (`gr-devtools`) instead of on every playback. One entry
//! point, [`decode_clip`], is kept here (and `pub`) so both the engine and
//! the `examples/probe` binary reuse the exact same path.

use crate::stretch_source::PcmClip;

/// Decode encoded Opus bytes into the engine's internal PCM format.
///
/// Returns `None` if the decoder rejects the input or produces no samples.
/// Owns `bytes` to match the old Vorbis path's signature — `gr_opus::decode_clip`
/// only needs a borrow, but keeping ownership here means callers don't have
/// to think about it either way.
pub fn decode_clip(bytes: Vec<u8>) -> Option<PcmClip> {
    let samples = gr_opus::decode_clip(&bytes)?;
    if samples.is_empty() {
        return None;
    }
    Some(PcmClip {
        samples,
        // Default speed is overridden by the audio thread before enqueue.
        speed: 1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::decode_clip;

    /// Round-trips a real `gr-opus`-encoded clip through this module's
    /// entry point — proves the wiring (not just `gr-opus` in isolation,
    /// which already has its own round-trip test).
    #[test]
    fn decodes_a_real_encoded_clip() {
        let sample_rate = 48_000.0f32;
        let freq = 440.0;
        let pcm: Vec<f32> = (0..4_800)
            .map(|i| (2.0 * std::f32::consts::PI * freq * i as f32 / sample_rate).sin() * 0.5)
            .collect();
        let encoded = gr_opus::encode_clip(&pcm).expect("encode succeeds");

        let clip = decode_clip(encoded).expect("decode succeeds");
        assert!(!clip.samples.is_empty());
        let peak = clip.samples.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(peak > 0.1, "decoded signal looks silent (peak {peak})");
    }

    #[test]
    fn invalid_bytes_return_none() {
        assert!(decode_clip(b"not opus".to_vec()).is_none());
    }
}
