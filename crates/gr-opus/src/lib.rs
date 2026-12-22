//! Ogg/Opus encode + decode for voice-pack clips, shared by the authoring
//! tool (`gr-devtools`) and the runtime (`gr-audio`) so both use the exact
//! same codec path — the same reasoning `pack_validate` already relies on
//! for why validation must use the runtime's own decoder.
//!
//! Both directions are standardized on 48kHz mono, matching `gr-audio`'s
//! fixed internal PCM format, so decoding a clip needs no resample/remix
//! step at playback time.
//!
//! The codec itself is real libopus (vendored C source in
//! `resources/libopus`, compiled by `build.rs`), not a pure-Rust
//! reimplementation — the one that existed at the time this crate was
//! written (`opus-rs`) produces audibly degraded output (its own test suite
//! admits ~3dB SNR against a >10dB target). `codec.rs` is the only place
//! that touches the FFI; everything else here is safe Rust operating on
//! `codec::Encoder`/`codec::Decoder`.

mod codec;
mod sys;

use std::io::Cursor;

use ogg::reading::PacketReader;
use ogg::writing::{PacketWriteEndInfo, PacketWriter};

/// Fixed sample rate for every encoded clip — one of Opus's five valid
/// native rates, and the rate `gr-audio`'s `StretchSource`/Sonic pipeline
/// already runs at internally. Public so callers (e.g. `gr-devtools`'s
/// authoring pipeline) know what rate to resample sources to before calling
/// [`encode_clip`].
pub const SAMPLE_RATE_HZ: u32 = 48_000;
const SAMPLE_RATE: i32 = SAMPLE_RATE_HZ as i32;
const CHANNELS: i32 = 1;

/// 20ms frames (960 samples @48kHz) — a standard, unremarkable choice among
/// Opus's legal frame sizes (2.5/5/10/20/40/60ms).
const FRAME_SAMPLES: usize = 960;

/// Generous upper bound for one encoded packet (a 20ms mono frame never
/// gets close to this in practice).
const MAX_PACKET_BYTES: usize = 4000;

/// Fixed average bitrate (bit/s) passed to the encoder's VBR mode. Voice-pack
/// clips are speech, and Opus is dramatically more efficient than Vorbis at
/// this content type, so this is well under the old Vorbis target.
const TARGET_BITRATE_BPS: i32 = 32_000;

/// Encoder complexity. libopus defaults to 9; 5 is chosen deliberately.
///
/// Beyond the cheaper SILK/CELT searches, anything below 7 also skips
/// `run_analysis` — a whole extra MDCT plus a music/speech classifier that
/// libopus runs *per frame* to decide what kind of content it's looking at
/// (`opus_encoder.c`: `if (st->silk_mode.complexity >= 7 && ...) run_analysis`).
/// For a corpus that is speech by construction that analysis can only
/// re-derive what [`SIGNAL`] already states, so it is pure cost.
const COMPLEXITY: i32 = 5;

/// Voice-pack clips are single spoken lines, never music, so both the
/// application mode and the signal hint say so outright instead of leaving
/// the encoder to infer it frame by frame.
const APPLICATION: i32 = sys::OPUS_APPLICATION_VOIP;
const SIGNAL: i32 = sys::OPUS_SIGNAL_VOICE;

/// Sources are 16-bit-derived (game voice assets), so there is nothing
/// below this depth worth spending bits on.
const LSB_DEPTH: i32 = 16;

fn encoder_config() -> codec::EncoderConfig {
    codec::EncoderConfig {
        sample_rate: SAMPLE_RATE,
        channels: CHANNELS,
        application: APPLICATION,
        bitrate_bps: TARGET_BITRATE_BPS,
        complexity: COMPLEXITY,
        signal: SIGNAL,
        lsb_depth: LSB_DEPTH,
    }
}

/// Single logical bitstream per file — clips are never multiplexed with
/// anything else, so any fixed serial works.
const STREAM_SERIAL: u32 = 1;

/// Close an Ogg page once this many samples have been encoded into it —
/// one second, matching what libavformat's Ogg muxer defaults to.
///
/// Not a performance knob. A page boundary is the only place a granule
/// position is recorded, so a stream with a single audio page exposes no
/// timeline at all to a parser that scans pages: Windows Explorer reports
/// such a file as `00:00:00` long with an empty bitrate. Pages also give
/// seekers somewhere to land.
const PAGE_INTERVAL_SAMPLES: usize = SAMPLE_RATE_HZ as usize;

const OPUS_HEAD_MAGIC: &[u8; 8] = b"OpusHead";
const OPUS_TAGS_MAGIC: &[u8; 8] = b"OpusTags";
const VENDOR_STRING: &[u8] = b"gr-opus";

/// A reusable encoder for the fixed voice-pack format.
///
/// Exists because the authoring pipeline encodes tens of thousands of short
/// clips in one batch, and a per-clip [`encode_clip`] pays
/// `opus_encoder_create` — a ~40kB allocation plus `silk_InitEncoder` and
/// `celt_encoder_init` — every time. Hold one of these per worker thread and
/// call [`ClipEncoder::encode_clip`] repeatedly; each call resets the
/// encoder first, so clips stay independent.
#[derive(Debug)]
pub struct ClipEncoder {
    encoder: codec::Encoder,
    /// The real algorithmic delay of *this* encoder instance/config, not a
    /// textbook constant — this is what makes the pre-skip/granule
    /// bookkeeping exact rather than approximate. Constant for a fixed
    /// config, so it's read once here rather than per clip.
    pre_skip: u16,
    /// Boxed so a `ClipEncoder` stays small enough to sit in a
    /// `thread_local!` without putting ~8kB on the stack.
    frame_buf: Box<[f32; FRAME_SAMPLES]>,
    packet_buf: Box<[u8; MAX_PACKET_BYTES]>,
}

impl ClipEncoder {
    pub fn new() -> Result<Self, String> {
        let encoder = codec::Encoder::new(encoder_config())?;
        let pre_skip = u16::try_from(encoder.lookahead().max(0)).unwrap_or(u16::MAX);
        Ok(Self {
            encoder,
            pre_skip,
            frame_buf: Box::new([0.0; FRAME_SAMPLES]),
            packet_buf: Box::new([0; MAX_PACKET_BYTES]),
        })
    }

    /// Encodes mono 48kHz `pcm` into a complete Ogg/Opus file, leaving the
    /// encoder ready for the next unrelated clip.
    pub fn encode_clip(&mut self, pcm: &[f32]) -> Result<Vec<u8>, String> {
        self.encoder.reset();
        encode_into(
            &mut self.encoder,
            self.pre_skip,
            &mut self.frame_buf,
            &mut self.packet_buf,
            pcm,
        )
    }
}

/// Encodes mono 48kHz `pcm` into a complete Ogg/Opus file.
///
/// One-shot: allocates an encoder, uses it once, throws it away. Fine for a
/// single clip (playback preview, tests); use [`ClipEncoder`] for batches.
pub fn encode_clip(pcm: &[f32]) -> Result<Vec<u8>, String> {
    ClipEncoder::new()?.encode_clip(pcm)
}

/// Rough upper bound on the encoded size of `total_samples` mono samples:
/// the VBR target rate with generous headroom, plus the two header pages and
/// per-page Ogg overhead. Only used to pre-size the output buffer, so being
/// somewhat over is free and being under just costs the usual regrowth.
fn estimated_output_bytes(total_samples: usize) -> usize {
    const HEADER_BYTES: usize = 128;
    const OGG_PAGE_OVERHEAD_BYTES: usize = 64;
    let frames = total_samples.div_ceil(FRAME_SAMPLES);
    let payload = total_samples * (TARGET_BITRATE_BPS as usize) / (SAMPLE_RATE_HZ as usize * 8);
    HEADER_BYTES + payload + payload / 2 + frames * OGG_PAGE_OVERHEAD_BYTES
}

fn encode_into(
    encoder: &mut codec::Encoder,
    pre_skip: u16,
    frame_buf: &mut [f32; FRAME_SAMPLES],
    packet_buf: &mut [u8; MAX_PACKET_BYTES],
    pcm: &[f32],
) -> Result<Vec<u8>, String> {
    let total_samples = pcm.len();

    // Pre-size from the VBR target so the Ogg writer isn't regrowing its
    // output for every page of a long clip. Deliberately generous — VBR
    // speech routinely undershoots the average, and the headroom costs one
    // allocation while a resize costs a copy of everything written so far.
    let mut out = Vec::with_capacity(estimated_output_bytes(total_samples));
    let mut writer = PacketWriter::new(&mut out);

    let mut head = Vec::with_capacity(19);
    head.extend_from_slice(OPUS_HEAD_MAGIC);
    head.push(1); // version
    head.push(CHANNELS as u8);
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&(SAMPLE_RATE as u32).to_le_bytes());
    head.extend_from_slice(&0i16.to_le_bytes()); // output gain
    head.push(0); // channel mapping family
    writer
        .write_packet(head, STREAM_SERIAL, PacketWriteEndInfo::EndPage, 0)
        .map_err(|e| format!("nie udało się zapisać nagłówka Opus: {e}"))?;

    let mut tags = Vec::with_capacity(16 + VENDOR_STRING.len());
    tags.extend_from_slice(OPUS_TAGS_MAGIC);
    tags.extend_from_slice(&(VENDOR_STRING.len() as u32).to_le_bytes());
    tags.extend_from_slice(VENDOR_STRING);
    tags.extend_from_slice(&0u32.to_le_bytes()); // comment count
    writer
        .write_packet(tags, STREAM_SERIAL, PacketWriteEndInfo::EndPage, 0)
        .map_err(|e| format!("nie udało się zapisać komentarza Opus: {e}"))?;

    if total_samples == 0 {
        writer
            .write_packet(
                Vec::new(),
                STREAM_SERIAL,
                PacketWriteEndInfo::EndStream,
                u64::from(pre_skip),
            )
            .map_err(|e| format!("nie udało się zakończyć strumienia Opus: {e}"))?;
        drop(writer);
        return Ok(out);
    }

    // The encoder has `pre_skip` samples of internal algorithmic delay: the
    // true final samples of `pcm` don't reach the encoder's output until
    // that many samples *after* the real input ends. Feed that much
    // trailing silence so every real sample gets flushed out, then (in
    // `decode_clip`) trim the stream back down to exactly `total_samples`
    // using the granule position — this padding is never audible, it only
    // exists to drain the delay line.
    let flush_target = total_samples + usize::from(pre_skip);
    let frame_count = flush_target.div_ceil(FRAME_SAMPLES);
    let mut page_start_samples = 0usize;

    for frame_idx in 0..frame_count {
        let frame_start = frame_idx * FRAME_SAMPLES;
        // Whole frames are a straight memcpy; the frame straddling the end
        // of `pcm` gets a trailing zero-fill, and a frame entirely past the
        // end (pure flush padding — `frame_start` can exceed `pcm.len()`,
        // since `frame_count` is derived from `flush_target`) is all zeroes.
        let copy_start = frame_start.min(total_samples);
        let available = (total_samples - copy_start).min(FRAME_SAMPLES);
        frame_buf[..available].copy_from_slice(&pcm[copy_start..copy_start + available]);
        frame_buf[available..].fill(0.0);

        let written = encoder
            .encode(&frame_buf[..], FRAME_SAMPLES, &mut packet_buf[..])
            .map_err(|e| format!("błąd enkodera Opus: {e}"))?;

        // RFC 7845 §4: a granule position counts every sample decodable from
        // the start of the stream through this point, *including* the
        // pre-skip region — so it is simply the number of frames encoded so
        // far times the frame size. Capping it at `flush_target` makes the
        // final position land on exactly `pre_skip + total_samples`, which is
        // what tells a decoder to trim the flush padding back off the end.
        let decoded_so_far = (frame_idx + 1) * FRAME_SAMPLES;
        let granule = decoded_so_far.min(flush_target) as u64;

        let is_last = frame_idx + 1 == frame_count;
        // Close a page roughly every `PAGE_INTERVAL_SAMPLES`, the way every
        // other Opus muxer does, rather than letting the whole clip
        // accumulate into one page. Without this a clip short enough to fit
        // in a single page carries no intermediate granule positions at all,
        // and parsers that derive duration by scanning page granules — the
        // Windows Explorer property handler among them — report a length of
        // zero and therefore a blank bitrate.
        let page_boundary =
            decoded_so_far.saturating_sub(page_start_samples) >= PAGE_INTERVAL_SAMPLES;
        let end_info = if is_last {
            PacketWriteEndInfo::EndStream
        } else if page_boundary {
            page_start_samples = decoded_so_far;
            PacketWriteEndInfo::EndPage
        } else {
            PacketWriteEndInfo::NormalPacket
        };
        writer
            .write_packet(
                packet_buf[..written].to_vec(),
                STREAM_SERIAL,
                end_info,
                granule,
            )
            .map_err(|e| format!("nie udało się zapisać pakietu Opus: {e}"))?;
    }

    drop(writer);
    Ok(out)
}

/// Decodes an Ogg/Opus file back into mono 48kHz PCM. `None` on any
/// demux/decode failure — mirrors the failure contract of the old Vorbis
/// `decode_ogg`.
///
/// Accepts mono or stereo input; stereo is downmixed to mono by averaging
/// channels so external sfx assets (`resources/sfx/*.opus`) play correctly
/// even when they are not authored in the engine's mono format. The output
/// is always mono, matching `gr-audio`'s fixed internal PCM format.
pub fn decode_clip(bytes: &[u8]) -> Option<Vec<f32>> {
    let mut reader = PacketReader::new(Cursor::new(bytes));

    let head = reader.read_packet().ok()??;
    if head.data.len() < 19 || &head.data[0..8] != OPUS_HEAD_MAGIC {
        return None;
    }
    let channel_count = head.data[9];
    // Only mono and stereo are supported; anything else (5.1, etc.) is
    // rejected — the engine cannot meaningfully downmix it.
    if channel_count != 1 && channel_count != 2 {
        return None;
    }
    let pre_skip = u16::from_le_bytes([head.data[10], head.data[11]]);

    let tags = reader.read_packet().ok()??;
    if tags.data.len() < 8 || &tags.data[0..8] != OPUS_TAGS_MAGIC {
        return None;
    }

    let mut decoder = codec::Decoder::new(SAMPLE_RATE, i32::from(channel_count)).ok()?;
    let mut interleaved: Vec<f32> = Vec::new();
    // `frame_size` here is the max number of samples per channel libopus
    // may write to `out` for one packet — every packet `gr-opus` produces
    // is exactly one `FRAME_SAMPLES` frame, so this matches encoding
    // exactly. For stereo we must size the buffer for `channels` frames.
    let mut decode_buf = vec![0.0f32; FRAME_SAMPLES * usize::from(channel_count)];
    let mut last_granule = 0u64;

    loop {
        let packet = match reader.read_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(_) => return None,
        };
        if packet.data.is_empty() {
            continue;
        }
        let n = decoder
            .decode(&packet.data, FRAME_SAMPLES, &mut decode_buf)
            .ok()?;
        interleaved.extend_from_slice(&decode_buf[..n * usize::from(channel_count)]);
        last_granule = packet.absgp_page();
    }

    // The encoder has `pre_skip` samples of algorithmic delay, so a stream's
    // *decoded* samples are `pre_skip + real_len` per channel; the granule
    // position on the last page tells us `pre_skip + real_len`, from which
    // we derive `real_len`. Replicates the mono logic, applied per channel.
    let channels = usize::from(channel_count);
    let per_channel = interleaved.len() / channels;
    let real_len = if last_granule >= u64::from(pre_skip) {
        let t = (last_granule - u64::from(pre_skip)) as usize;
        t.min(per_channel)
    } else {
        per_channel
    };

    let mut pcm = Vec::with_capacity(real_len);
    // Skip the decoder's leading `pre_skip` samples, then keep `real_len`
    // per channel, downmixing stereo to mono (L+R)/2.
    let start = usize::from(pre_skip).min(per_channel);
    let end = start + real_len;
    for f in start..end {
        if channels == 2 {
            pcm.push((interleaved[f * 2] + interleaved[f * 2 + 1]) * 0.5);
        } else {
            pcm.push(interleaved[f]);
        }
    }

    Some(pcm)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic ~0.5s mono tone, round-tripped through encode + decode.
    /// Pins down pre-skip/granule-position correctness: if either were
    /// wrong, this would come back silent, drastically wrong-length, or
    /// with a decode error.
    #[test]
    fn round_trip_preserves_duration_and_signal() {
        let sample_rate = SAMPLE_RATE as f32;
        let freq = 440.0f32;
        let pcm: Vec<f32> = (0..24_000)
            .map(|i| (2.0 * std::f32::consts::PI * freq * i as f32 / sample_rate).sin() * 0.5)
            .collect();

        let encoded = encode_clip(&pcm).expect("encode succeeds");
        assert!(!encoded.is_empty());

        let decoded = decode_clip(&encoded).expect("decode succeeds");

        assert_eq!(
            decoded.len(),
            pcm.len(),
            "decoded length should exactly match input length"
        );

        let peak = decoded.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(
            peak > 0.3,
            "decoded signal too quiet vs 0.5 input (peak {peak})"
        );
    }

    #[test]
    fn empty_input_round_trips_to_empty() {
        let encoded = encode_clip(&[]).expect("encode succeeds");
        let decoded = decode_clip(&encoded).expect("decode succeeds");
        assert!(decoded.is_empty());
    }

    #[test]
    fn decode_rejects_garbage() {
        assert!(decode_clip(b"not opus").is_none());
    }

    /// Regression: `opus_decode_float` deliberately skips libopus's soft
    /// clipper, so decoding hot material used to return samples above ±1.0.
    /// Downstream that reached libsonic's unsaturated `sample * 32767.0f`
    /// store into a `short`, which wraps to the opposite polarity and is heard
    /// as a crackle on loud lines. `decode_clip` must guarantee `[-1, 1]`.
    #[test]
    fn decoded_output_never_exceeds_full_scale() {
        // Near-0dBFS content, which is exactly what makes the float decoder
        // overshoot: a loud tone plus a transient-rich harmonic.
        let pcm: Vec<f32> = (0..48_000)
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32;
                let s = (2.0 * std::f32::consts::PI * 300.0 * t).sin()
                    + 0.3 * (2.0 * std::f32::consts::PI * 3_700.0 * t).sin();
                (s * 0.97).clamp(-1.0, 1.0)
            })
            .collect();

        let encoded = encode_clip(&pcm).expect("encode succeeds");
        let decoded = decode_clip(&encoded).expect("decode succeeds");

        let peak = decoded.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(
            peak > 0.5,
            "test signal decoded far too quiet (peak {peak})"
        );
        assert!(
            peak <= 1.0,
            "decoded peak {peak} exceeds full scale — soft clip not applied"
        );
    }

    /// The whole point of [`ClipEncoder`] is that reusing one encoder across
    /// a batch is indistinguishable from creating a fresh one per clip. If
    /// the `OPUS_RESET_STATE` between clips were missing or ineffective,
    /// clip 2 would carry clip 1's history and the bytes would diverge.
    fn tone(freq: f32, samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|i| {
                (2.0 * std::f32::consts::PI * freq * i as f32 / SAMPLE_RATE as f32).sin() * 0.5
            })
            .collect()
    }

    #[test]
    fn reused_encoder_matches_one_shot_encodes() {
        let clips = [
            tone(440.0, 24_000),
            tone(180.0, 7_003),
            tone(1_200.0, 960),
            tone(90.0, 1),
        ];

        let one_shot: Vec<Vec<u8>> = clips
            .iter()
            .map(|pcm| encode_clip(pcm).expect("one-shot encode succeeds"))
            .collect();

        let mut encoder = ClipEncoder::new().expect("encoder created");
        let reused: Vec<Vec<u8>> = clips
            .iter()
            .map(|pcm| encoder.encode_clip(pcm).expect("reused encode succeeds"))
            .collect();

        assert_eq!(
            reused, one_shot,
            "reused encoder diverged from per-clip encoders"
        );
    }

    /// Granule position of every Ogg page in `data`, paired with whether
    /// that page carries the end-of-stream flag. Parses the container by
    /// hand rather than via the `ogg` crate, because the point is to see
    /// exactly what an *external* parser sees.
    fn page_granules(data: &[u8]) -> Vec<(u64, bool)> {
        let mut pages = Vec::new();
        let mut off = 0usize;
        while off + 27 <= data.len() && &data[off..off + 4] == b"OggS" {
            let granule = u64::from_le_bytes(data[off + 6..off + 14].try_into().unwrap());
            let eos = data[off + 5] & 0x04 != 0;
            let segments = data[off + 26] as usize;
            let body: usize = data[off + 27..off + 27 + segments]
                .iter()
                .map(|&s| s as usize)
                .sum();
            pages.push((granule, eos));
            off += 27 + segments + body;
        }
        pages
    }

    /// A clip longer than [`PAGE_INTERVAL_SAMPLES`] must be split across
    /// several Ogg pages, each carrying a granule position.
    ///
    /// This is what makes the file's duration discoverable: a granule is
    /// only recorded at a page boundary, so a whole clip muxed into one
    /// page exposes no timeline, and parsers that scan pages for it — the
    /// Windows Explorer property handler among them — report `00:00:00`
    /// and, since bitrate is size divided by duration, a blank bitrate.
    #[test]
    fn long_clip_is_split_into_pages_with_rfc7845_granules() {
        // 3.5s, so it spans several one-second pages.
        let total_samples = SAMPLE_RATE_HZ as usize * 7 / 2;
        let encoded = encode_clip(&tone(440.0, total_samples)).expect("encode succeeds");

        let pages = page_granules(&encoded);
        // OpusHead and OpusTags each occupy their own page, at granule 0.
        assert_eq!(
            pages.iter().take(2).map(|p| p.0).collect::<Vec<_>>(),
            vec![0, 0],
            "the two header packets must each be alone on a granule-0 page"
        );

        let audio = &pages[2..];
        assert!(
            audio.len() >= 4,
            "a {:.1}s clip should span several pages, got {}",
            total_samples as f64 / f64::from(SAMPLE_RATE_HZ),
            audio.len()
        );

        // RFC 7845 §4: a granule counts every sample decodable so far,
        // pre-skip included, so intermediate pages land on whole frames and
        // strictly increase.
        for window in audio.windows(2) {
            assert!(
                window[1].0 > window[0].0,
                "granules must strictly increase: {} then {}",
                window[0].0,
                window[1].0
            );
        }
        for (granule, eos) in audio.iter().take(audio.len() - 1) {
            assert!(!eos, "only the final page may carry the end-of-stream flag");
            assert_eq!(
                granule % FRAME_SAMPLES as u64,
                0,
                "intermediate granule {granule} should be a whole number of frames"
            );
        }

        let (final_granule, final_eos) = *audio.last().expect("at least one audio page");
        assert!(final_eos, "the last page must set the end-of-stream flag");
        // The final position is what trims the flush padding back off, so it
        // must be exactly the real content plus the encoder's pre-skip.
        let decoded = decode_clip(&encoded).expect("decode succeeds");
        assert_eq!(decoded.len(), total_samples);
        assert!(
            final_granule > total_samples as u64
                && final_granule - total_samples as u64 <= u64::from(u16::MAX),
            "final granule {final_granule} should be total_samples + pre_skip"
        );
    }

    /// A partial trailing frame is the case the frame-fill zero-pad exists
    /// for; anything off by one there shows up as a wrong decoded length.
    #[test]
    fn partial_final_frame_round_trips_exactly() {
        for len in [1usize, 959, 960, 961, 4_001] {
            let pcm = tone(300.0, len);
            let decoded =
                decode_clip(&encode_clip(&pcm).expect("encode succeeds")).expect("decode succeeds");
            assert_eq!(
                decoded.len(),
                len,
                "length mismatch for a {len}-sample clip"
            );
        }
    }
}
