//! Safe RAII wrappers over libopus's encoder/decoder (`sys.rs`). Unsafe is
//! confined to this module; everything else in the crate is safe Rust —
//! mirrors `gr-audio`'s `sonic.rs` wrapper over the vendored Sonic FFI.
#![allow(unsafe_code)]

use crate::sys;

/// `Debug` prints the type name only — the sole field is an opaque libopus
/// pointer whose address is noise in a log.
pub struct Encoder {
    raw: *mut sys::OpusEncoder,
}

impl std::fmt::Debug for Encoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Encoder")
    }
}

/// Everything `gr-opus` configures on a new encoder. Grouped into a struct
/// rather than passed positionally so adding a knob doesn't silently
/// reorder an existing call site's arguments.
#[derive(Debug, Clone, Copy)]
pub struct EncoderConfig {
    pub sample_rate: i32,
    pub channels: i32,
    /// One of libopus's `OPUS_APPLICATION_*` values.
    pub application: i32,
    /// Average bitrate in bit/s, in VBR mode.
    pub bitrate_bps: i32,
    /// 0-10. libopus defaults to 9; anything below 7 also skips the
    /// per-frame tonality analysis entirely (`opus_encoder.c` gates
    /// `run_analysis` on `complexity >= 7`).
    pub complexity: i32,
    /// One of libopus's `OPUS_SIGNAL_*` values.
    pub signal: i32,
    /// Bit depth of the original source, so the encoder doesn't spend bits
    /// coding below its noise floor.
    pub lsb_depth: i32,
}

impl Encoder {
    pub fn new(config: EncoderConfig) -> Result<Self, String> {
        let mut error = 0;
        // SAFETY: `error` is a valid `*mut c_int` for the call to write into.
        // A null return is always paired with a non-OK `error`, so checking
        // both below is defensive, not load-bearing.
        let raw = unsafe {
            sys::opus_encoder_create(
                config.sample_rate,
                config.channels,
                config.application,
                &mut error,
            )
        };
        if raw.is_null() || error != sys::OPUS_OK {
            return Err(format!("opus_encoder_create failed (error {error})"));
        }
        let encoder = Self { raw };
        // Every one of these is set explicitly rather than left to libopus's
        // defaults, so the encode cost and the output bitstream are pinned by
        // this file instead of by whatever the vendored libopus version
        // happens to default to.
        encoder.set_int(sys::OPUS_SET_BITRATE_REQUEST, config.bitrate_bps);
        encoder.set_int(sys::OPUS_SET_COMPLEXITY_REQUEST, config.complexity);
        encoder.set_int(sys::OPUS_SET_SIGNAL_REQUEST, config.signal);
        encoder.set_int(sys::OPUS_SET_VBR_REQUEST, 1);
        encoder.set_int(sys::OPUS_SET_VBR_CONSTRAINT_REQUEST, 0);
        encoder.set_int(sys::OPUS_SET_LSB_DEPTH_REQUEST, config.lsb_depth);
        Ok(encoder)
    }

    fn set_int(&self, request: i32, value: i32) {
        // SAFETY: `self.raw` is a valid, live encoder for the lifetime of
        // `self`. Every request passed here is one of libopus's
        // `OPUS_SET_*` variants whose vararg is a single `opus_int32`.
        unsafe {
            sys::opus_encoder_ctl(self.raw, request, value);
        }
    }

    /// Returns the encoder to its just-created state — same configuration,
    /// no carried-over history — so one allocation can encode any number of
    /// unrelated clips back to back.
    pub fn reset(&mut self) {
        // SAFETY: `self.raw` is a valid, live encoder. `OPUS_RESET_STATE`
        // takes no vararg.
        unsafe {
            sys::opus_encoder_ctl(self.raw, sys::OPUS_RESET_STATE);
        }
    }

    /// The encoder's algorithmic delay, in samples at the encoder's
    /// sampling rate — the correct Ogg-Opus pre-skip value for a stream
    /// produced by this encoder (RFC 7845 §4.2).
    pub fn lookahead(&self) -> i32 {
        let mut value: i32 = 0;
        // SAFETY: `self.raw` is a valid, live encoder; `value` is a valid
        // `*mut c_int` for the call to write into.
        unsafe {
            sys::opus_encoder_ctl(
                self.raw,
                sys::OPUS_GET_LOOKAHEAD_REQUEST,
                &mut value as *mut i32,
            );
        }
        value
    }

    /// Encodes exactly one `frame_size`-sample (per channel) frame from
    /// `pcm` into `out`, returning the number of bytes written.
    pub fn encode(
        &mut self,
        pcm: &[f32],
        frame_size: usize,
        out: &mut [u8],
    ) -> Result<usize, String> {
        // SAFETY: `self.raw` is a valid, live encoder. `pcm` is read for
        // exactly `frame_size` samples (per channel) — the caller guarantees
        // `pcm` holds at least that many. `out` is written for at most
        // `out.len()` bytes, per libopus's own contract for this call.
        let n = unsafe {
            sys::opus_encode_float(
                self.raw,
                pcm.as_ptr(),
                frame_size as i32,
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        if n < 0 {
            return Err(format!("opus_encode_float failed (error {n})"));
        }
        Ok(n as usize)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: `self.raw` was created by `opus_encoder_create` and is
        // dropped at most once (ordinary `Drop` semantics).
        unsafe {
            sys::opus_encoder_destroy(self.raw);
        }
    }
}

pub struct Decoder {
    raw: *mut sys::OpusDecoder,
    channels: i32,
    /// Per-stream soft-clip state, one float per channel, carried across every
    /// packet of a clip. See [`sys::opus_pcm_soft_clip`].
    softclip_mem: Vec<f32>,
}

impl Decoder {
    pub fn new(sample_rate: i32, channels: i32) -> Result<Self, String> {
        let mut error = 0;
        // SAFETY: `error` is a valid `*mut c_int` for the call to write into.
        let raw = unsafe { sys::opus_decoder_create(sample_rate, channels, &mut error) };
        if raw.is_null() || error != sys::OPUS_OK {
            return Err(format!("opus_decoder_create failed (error {error})"));
        }
        Ok(Self {
            raw,
            channels,
            softclip_mem: vec![0.0; channels.max(0) as usize],
        })
    }

    /// Decodes one packet into `out`, returning the number of samples (per
    /// channel) written. `packet` must be non-empty — packet-loss
    /// concealment (the libopus convention for an empty/null packet) is not
    /// used by `gr-opus`.
    ///
    /// The decoded samples are soft-clipped into `[-1, 1]` before returning, so
    /// every consumer of this crate gets PCM it can hand to an integer-domain
    /// sink without an out-of-range conversion. This is not cosmetic: the
    /// playback engine feeds these samples to libsonic, whose float entry point
    /// stores `sample * 32767.0f` into a `short` with no saturation, so an
    /// overshooting sample wraps to the opposite polarity and is heard as a
    /// full-scale click.
    pub fn decode(
        &mut self,
        packet: &[u8],
        frame_size: usize,
        out: &mut [f32],
    ) -> Result<usize, String> {
        debug_assert!(
            !packet.is_empty(),
            "decode() must not be called with an empty packet"
        );
        // SAFETY: `self.raw` is a valid, live decoder. `packet` is a valid,
        // non-empty byte slice read for `packet.len()` bytes. `out` is
        // written for at most `frame_size` samples, per libopus's contract
        // — the caller guarantees `out` is at least that large.
        let n = unsafe {
            sys::opus_decode_float(
                self.raw,
                packet.as_ptr(),
                packet.len() as i32,
                out.as_mut_ptr(),
                frame_size as i32,
                0,
            )
        };
        if n < 0 {
            return Err(format!("opus_decode_float failed (error {n})"));
        }
        // SAFETY: libopus just wrote `n` samples per channel into `out`, so
        // `out` is valid for `n * channels` floats — exactly the range
        // `opus_pcm_soft_clip` reads and writes. `softclip_mem` was sized to
        // `channels` in `new` and is only ever passed to this one call.
        unsafe {
            sys::opus_pcm_soft_clip(
                out.as_mut_ptr(),
                n,
                self.channels,
                self.softclip_mem.as_mut_ptr(),
            );
        }
        Ok(n as usize)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: `self.raw` was created by `opus_decoder_create` and is
        // dropped at most once (ordinary `Drop` semantics).
        unsafe {
            sys::opus_decoder_destroy(self.raw);
        }
    }
}
