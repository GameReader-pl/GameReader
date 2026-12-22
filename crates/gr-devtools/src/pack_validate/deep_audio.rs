//! In-process full-decode check for one `audio/*.opus` clip using `gr-opus`
//! — the exact same decode function `gr-audio` calls to decode a clip at
//! playback time, not just "the same crate" as the old Vorbis validator
//! argued for.
//!
//! This is the runtime-compatibility validation. A header sniff alone
//! proves the bytes *look* like an Ogg stream but says nothing about
//! whether the body decodes cleanly. Decoding every packet forces the real
//! Ogg demuxer and the Opus decoder to walk the stream end-to-end; any
//! corruption surfaces as a decode failure.
//!
//! No child process is spawned — the decoder is in-process (`gr-opus`'s
//! only unsafe code is a thin, audited wrapper around libopus's C API) — so
//! the validator can throw the global Rayon pool at the task without any
//! per-process spawn-rate pacing.

use std::io::Read;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Progress counters for the deep audio pass. Updated by each clip in the
/// parallel walker so the orchestrator can emit a single summary line
/// instead of one debug event per clip — a 150k-clip pack would otherwise
/// flood the JSON log with 150k near-identical entries.
#[derive(Debug, Default)]
pub(super) struct DecodeCounters {
    pub ok: AtomicU64,
    pub bad_header: AtomicU64,
    pub corrupt: AtomicU64,
    pub io_error: AtomicU64,
}

impl DecodeCounters {
    pub fn snapshot(&self) -> (u64, u64, u64, u64) {
        (
            self.ok.load(Ordering::Relaxed),
            self.bad_header.load(Ordering::Relaxed),
            self.corrupt.load(Ordering::Relaxed),
            self.io_error.load(Ordering::Relaxed),
        )
    }
}

/// Outcome of a full-decode check on a single clip.
pub(super) enum DeepCheck {
    /// Clip decoded cleanly, start to finish.
    Ok,
    /// The container header is not a valid Ogg stream at all — checked
    /// upfront by magic bytes, before ever calling into `gr-opus`, since
    /// `decode_clip`'s `None` result alone can't distinguish this from a
    /// well-formed Ogg stream carrying a bad/foreign codec.
    BadHeader,
    /// A valid Ogg stream, but `gr_opus::decode_clip` rejected its contents
    /// (wrong codec, corrupt packets, wrong channel count, …). Carries a
    /// reason for the report; `gr_opus::decode_clip` itself only reports
    /// `None`, so this is a fixed message rather than a per-cause one.
    Corrupt(String),
    /// The file itself could not be opened/read — not the clip's fault;
    /// surfaces as a blocking validation error so the user notices before
    /// build. The reason string is captured for diagnostics but is not
    /// surfaced to the cache: transient I/O failures must be retried on
    /// the next run.
    #[allow(dead_code)]
    IoError(String),
}

/// Full-decodes `clip` in-process via [`gr_opus::decode_clip`]. Any
/// demux/decode failure becomes `Corrupt`; an open/read error becomes
/// `IoError`.
///
/// Wrapped in [`panic::catch_unwind`] defensively — `gr-opus`'s FFI surface
/// is small and audited, but a pathological input triggering a panic there
/// should still be reported as `Corrupt` for this one clip rather than
/// aborting validation of every other clip in the pack.
///
/// Returns the outcome and the BLAKE3 checksum of the bytes read. The
/// checksum is captured in the same single pass so the cache can record
/// an outcome **and** a checksum without paying for an extra file read.
/// Transient `IoError` outcomes intentionally return `None` for the
/// checksum — they are not cached and must be retried on the next run.
pub(super) fn decode_validate_with_checksum(clip: &Path) -> (DeepCheck, Option<String>) {
    match panic::catch_unwind(AssertUnwindSafe(|| decode_validate_inner(clip))) {
        Ok((check, checksum)) => (check, checksum),
        Err(_) => (
            DeepCheck::Corrupt("dekoder zgłosił nieoczekiwany błąd (panic)".to_owned()),
            None,
        ),
    }
}

fn decode_validate_inner(clip: &Path) -> (DeepCheck, Option<String>) {
    // Single, sequential-scan open+read for the whole deep pass — the file
    // is read front-to-back, the ideal case for FILE_FLAG_SEQUENTIAL_SCAN.
    let mut file = match crate::fs_util::open_sequential(clip) {
        Ok(file) => file,
        Err(e) => {
            return (
                DeepCheck::IoError(format!("nie udało się otworzyć pliku: {e}")),
                None,
            )
        }
    };
    let mut bytes = Vec::new();
    if let Err(e) = file.read_to_end(&mut bytes) {
        return (
            DeepCheck::IoError(format!("nie udało się odczytać pliku: {e}")),
            None,
        );
    }

    if !bytes.starts_with(b"OggS") {
        return (
            DeepCheck::BadHeader,
            Some(blake3::hash(&bytes).to_hex().to_string()),
        );
    }

    let check = match gr_opus::decode_clip(&bytes) {
        Some(pcm) if !pcm.is_empty() => DeepCheck::Ok,
        Some(_) => DeepCheck::Corrupt("plik nie zawiera pakietów audio".to_owned()),
        None => DeepCheck::Corrupt(
            "nie udało się zdekodować strumienia — wymagany jest poprawny Ogg/Opus".to_owned(),
        ),
    };
    (check, Some(blake3::hash(&bytes).to_hex().to_string()))
}
