//! Raw FFI declarations for the subset of libopus's C API `gr-opus` uses
//! (`resources/libopus`, built by `build.rs` via `cmake`). No logic lives
//! here — see `codec.rs` for the safe wrapper.

use std::os::raw::{c_int, c_uchar};

#[repr(C)]
pub struct OpusEncoder {
    _private: [u8; 0],
}

#[repr(C)]
pub struct OpusDecoder {
    _private: [u8; 0],
}

pub const OPUS_OK: c_int = 0;

/// Coding modes. `VOIP` biases every mode decision toward speech;
/// `AUDIO` is libopus's general-purpose setting.
pub const OPUS_APPLICATION_VOIP: c_int = 2048;

/// Argument to [`OPUS_SET_SIGNAL_REQUEST`] — tells the encoder the input is
/// speech rather than leaving it to be inferred per frame.
pub const OPUS_SIGNAL_VOICE: c_int = 3001;

pub const OPUS_SET_BITRATE_REQUEST: c_int = 4002;
pub const OPUS_SET_VBR_REQUEST: c_int = 4006;
pub const OPUS_SET_COMPLEXITY_REQUEST: c_int = 4010;
pub const OPUS_SET_VBR_CONSTRAINT_REQUEST: c_int = 4020;
pub const OPUS_SET_SIGNAL_REQUEST: c_int = 4024;
pub const OPUS_GET_LOOKAHEAD_REQUEST: c_int = 4027;
pub const OPUS_SET_LSB_DEPTH_REQUEST: c_int = 4036;

/// Returns an encoder to its just-created state, so one allocation can
/// encode an unbounded number of independent clips.
pub const OPUS_RESET_STATE: c_int = 4028;

extern "C" {
    pub fn opus_encoder_create(
        fs: i32,
        channels: c_int,
        application: c_int,
        error: *mut c_int,
    ) -> *mut OpusEncoder;
    pub fn opus_encoder_destroy(st: *mut OpusEncoder);
    pub fn opus_encoder_ctl(st: *mut OpusEncoder, request: c_int, ...) -> c_int;
    pub fn opus_encode_float(
        st: *mut OpusEncoder,
        pcm: *const f32,
        frame_size: c_int,
        data: *mut c_uchar,
        max_data_bytes: i32,
    ) -> i32;

    pub fn opus_decoder_create(fs: i32, channels: c_int, error: *mut c_int) -> *mut OpusDecoder;
    pub fn opus_decoder_destroy(st: *mut OpusDecoder);
    pub fn opus_decode_float(
        st: *mut OpusDecoder,
        data: *const c_uchar,
        len: i32,
        pcm: *mut f32,
        frame_size: c_int,
        decode_fec: c_int,
    ) -> c_int;

    /// Bounds `pcm` in place to `[-1, 1]`. libopus's *float* decode API
    /// deliberately skips this (`opus_decode_float` passes `soft_clip = 0`
    /// down to `opus_decode_native`), so its output routinely overshoots
    /// full scale and callers are expected to run this themselves — only
    /// the `opus_int16` API clips for you.
    ///
    /// `softclip_mem` is `channels` floats of per-stream state that must be
    /// zeroed once and then carried across consecutive calls; that state is
    /// what turns this into a smooth adaptive gain reduction rather than a
    /// hard edge at every frame boundary.
    pub fn opus_pcm_soft_clip(
        pcm: *mut f32,
        frame_size: c_int,
        channels: c_int,
        softclip_mem: *mut f32,
    );
}
