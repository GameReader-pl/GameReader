//! Audio-clip import for the wizard's Audio step: list what's already in
//! `audio/`, import/transcode source files into `audio/<id>.opus`, and
//! delete a clip.
//!
//! Import is **file-to-file on disk** — a source that is already `.opus` is
//! copied; anything else is decoded in-process via `symphonia`, resampled to
//! `gr-opus`'s fixed 48kHz mono format, and re-encoded to Ogg/Opus via
//! `gr-opus`. All pure/statically-linked (`gr-opus`'s libopus dependency is
//! compiled from vendored source at build time), so no external tool needs
//! to be installed or configured.
//!
//! Output is always mono (voice-pack clips are speech, never intentionally
//! multi-channel — and `gr-audio` would downmix to mono at playback anyway)
//! and always 48kHz — unlike the old Vorbis path, Opus has a fixed set of
//! native sample rates, and 48kHz is what `gr-audio`'s playback pipeline
//! already runs at internally, so encoding at that rate means no resample
//! step is needed at playback time either. The whole clip is decoded (and,
//! if needed, downmixed/resampled) into memory before encoding — short
//! clips, single spoken lines, not music — so this is cheap.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

use gr_core::AUDIO_DIR;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use specta::Type;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;

use crate::fs_util::open_sequential;

use super::clip_stats::{self, stage};
use super::resample;
use super::types::{io_err, PackAuthoringError};

/// One requested import: copy/transcode `source` into `audio/<id>.opus`.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ClipImportItem {
    /// Absolute path to the source audio file (opus, ogg/vorbis, wav, mp3,
    /// flac, or m4a/aac — whatever `symphonia` is built with codec support
    /// for).
    pub source: String,
    /// Decode and shorten silence, including when the source is already Opus.
    #[serde(default)]
    pub trim_silence: bool,
    /// Subtitle id this clip belongs to; becomes the output filename stem.
    pub id: String,
}

/// Per-item result, in request order.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ClipImportOutcome {
    pub id: String,
    pub ok: bool,
    /// Failure reason when `ok` is false; `None` on success.
    pub error: Option<String>,
}

/// Wall-clock timings for an [`import_pack_clips`] batch. All durations are
/// in seconds, not milliseconds. `first_thousand_files_secs` is `None` when
/// the batch finished fewer than 1000 items.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ClipImportTimings {
    /// Number of items processed in the batch (always equal to the input
    /// `items.len()`; we keep it on the struct so the UI can render the
    /// summary without separately tracking the input size).
    pub files_processed: u32,
    /// Wall-clock seconds from batch start to the moment the 1000th item
    /// finished encoding. `None` when the batch contained fewer than 1000
    /// items — there is no "first 1000" to measure.
    #[specta(type = f64)]
    pub first_thousand_files_secs: Option<f64>,
    /// Total wall-clock seconds the batch took, end-to-end.
    #[specta(type = f64)]
    pub total_secs: f64,
}

/// Return type of [`import_pack_clips`]: per-item outcomes plus aggregate
/// timings. The wizard renders both — the outcomes drive the per-clip
/// success/fail UI, the timings feed the console summary.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct ClipImportResult {
    pub outcomes: Vec<ClipImportOutcome>,
    pub timings: ClipImportTimings,
}

/// Progress callback for [`import_pack_clips`]: `(done, total)` item counts.
pub type ImportProgressCallback<'a> = dyn Fn(u32, u32) + Send + Sync + 'a;

/// Number of files whose completion timestamp is captured in the timings.
/// Matches the example summary format the wizard prints: "First 1,000 files".
const FIRST_K_FILES: u32 = 1_000;

/// Stems of the `.opus` files present in `<dir>/audio/`. Used by the Audio
/// step to show which subtitle ids already have a clip without a full
/// validation pass. Non-`.opus` files are ignored.
pub fn list_pack_clips(dir: &Path) -> Result<Vec<String>, PackAuthoringError> {
    let audio_dir = dir.join(AUDIO_DIR);
    if !audio_dir.is_dir() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(&audio_dir).map_err(|error| io_err(&audio_dir, error))?;
    let mut stems = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let path = entry.path();
        let is_opus = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("opus"));
        if is_opus {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                stems.push(stem.to_owned());
            }
        }
    }
    stems.sort();
    Ok(stems)
}

/// Removes `<dir>/audio/<id>.opus`. A missing file is treated as success.
pub fn remove_pack_clip(dir: &Path, id: &str) -> Result<(), PackAuthoringError> {
    let path = dir.join(AUDIO_DIR).join(format!("{id}.opus"));
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_err(&path, error)),
    }
}

/// Imports each item into `<dir>/audio/<id>.opus`, copying `.opus` sources
/// and transcoding everything else in-process. Runs on a private Rayon
/// pool sized by [`import_thread_count`] — one core is deliberately left
/// free so the machine stays usable while a long batch runs. Never
/// aborts the batch on a single failure — each item's outcome is recorded
/// so the UI can report exactly which clips didn't make it. `progress` is
/// called after every completed item; `done` still counts up monotonically
/// to `total`, but items may finish out of request order. The returned
/// [`ClipImportResult`] also carries wall-clock timings for the batch
/// (first 1000 files + total), and a summary is printed to stdout.
pub fn import_pack_clips(
    dir: &Path,
    items: &[ClipImportItem],
    progress: &ImportProgressCallback<'_>,
) -> Result<ClipImportResult, PackAuthoringError> {
    let mut ids = std::collections::HashSet::new();
    if items.iter().any(|item| !ids.insert(item.id.to_lowercase())) {
        return Err(PackAuthoringError::InvalidInput(
            "kilka plików ma to samo docelowe ID".into(),
        ));
    }
    let audio_dir = dir.join(AUDIO_DIR);
    fs::create_dir_all(&audio_dir).map_err(|error| io_err(&audio_dir, error))?;

    let pool = build_import_pool()?;
    let total = items.len() as u32;
    let done = AtomicU32::new(0);
    let first_thousand_nanos = AtomicU64::new(0);
    let start = Instant::now();

    let outcomes: Vec<ClipImportOutcome> = pool.install(|| {
        items
            .par_iter()
            .enumerate()
            .map(|(index, item)| {
                let outcome = import_one(&audio_dir, item, index);
                let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                if d == FIRST_K_FILES {
                    let elapsed_nanos = start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
                    let _ = first_thousand_nanos.compare_exchange(
                        0,
                        elapsed_nanos,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    );
                }
                progress(d, total);
                outcome
            })
            .collect()
    });

    let total_secs = start.elapsed().as_secs_f64();
    let first_thousand_files_secs = match first_thousand_nanos.load(Ordering::Relaxed) {
        0 => None,
        nanos => Some(nanos as f64 / 1_000_000_000.0),
    };
    let timings = ClipImportTimings {
        files_processed: total,
        first_thousand_files_secs,
        total_secs,
    };

    print_import_summary(&timings);

    Ok(ClipImportResult { outcomes, timings })
}

/// Builds the private Rayon pool used by [`import_pack_clips`], sized by
/// [`import_thread_count`].
fn build_import_pool() -> Result<rayon::ThreadPool, PackAuthoringError> {
    let cores = import_thread_count();
    rayon::ThreadPoolBuilder::new()
        .num_threads(cores)
        .build()
        .map_err(|error| {
            PackAuthoringError::InvalidInput(format!(
                "nie udało się utworzyć puli wątków ({cores} wątków): {error}"
            ))
        })
}

/// Environment override for the import pool size, honoured only when it
/// parses to a positive number. Exists so `examples/transcode_bench.rs` can
/// sweep thread counts — the pool is private to the batch, so an outer
/// `rayon::ThreadPool` can't influence it the way it would the global pool.
const IMPORT_THREADS_ENV: &str = "GR_IMPORT_THREADS";

/// Threads [`import_pack_clips`] will run its batch on.
///
/// `available_parallelism - 1` (minimum 1): the wizard is a developer tool
/// run interactively, and a batch of this size saturates every core it is
/// given for minutes at a time, so one core is left for the UI and the rest
/// of the machine. That costs roughly `1/cores` of throughput — ~12% on an
/// 8-core box — which is the deliberate price of staying responsive.
///
/// Falls back to a single thread when `available_parallelism` can't be
/// queried (e.g. some sandboxed environments) — better a slow
/// single-threaded import than a panic. The `GR_IMPORT_THREADS` environment
/// variable overrides both.
///
/// Public so callers that report the pool size (the benchmark example) read
/// the real number instead of re-deriving it and drifting.
pub fn import_thread_count() -> usize {
    if let Some(override_count) = std::env::var(IMPORT_THREADS_ENV)
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
    {
        return override_count;
    }
    std::thread::available_parallelism()
        .map(|n| n.get().saturating_sub(1))
        .unwrap_or(1)
        .max(1)
}

/// Prints the fixed-width ASCII summary the user asked for — goes to stdout
/// so it's visible in the terminal where the app was launched (and during
/// `bun run tauri dev` / `cargo tauri dev`). The same data also rides
/// [`ClipImportTimings`] back to the wizard UI.
fn print_import_summary(timings: &ClipImportTimings) {
    let files = timings.files_processed;
    let total = timings.total_secs;
    let avg = if files > 0 {
        total / f64::from(files)
    } else {
        0.0
    };
    println!("==================================================");
    println!("Conversion complete");
    println!("Files processed: {}", format_thousands(files));
    if let Some(first_k) = timings.first_thousand_files_secs {
        println!("First 1,000 files: {:.2} seconds", first_k);
    }
    println!("Total time: {:.2} seconds", total);
    println!("Average: {:.3} seconds/file", avg);
    println!("==================================================");
}

/// Formats `n` with thousands separators (e.g. 25_756 -> "25,756").
fn format_thousands(n: u32) -> String {
    let digits = n.to_string();
    let chars: Vec<char> = digits.chars().collect();
    let mut out = String::with_capacity(chars.len() + chars.len() / 3);
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && (chars.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*c);
    }
    out
}

/// `index` (this item's position in the request) makes the transcode temp
/// file name collision-proof even if two items in the same batch share an
/// `id` — with parallel execution, two concurrent writers to the exact same
/// temp path could otherwise interleave into a corrupt file.
fn import_one(audio_dir: &Path, item: &ClipImportItem, index: usize) -> ClipImportOutcome {
    let id = item.id.clone();
    if !super::clip_id::safe_id(&id) {
        return ClipImportOutcome {
            id,
            ok: false,
            error: Some("nieprawidłowy identyfikator pliku".to_owned()),
        };
    }
    let source = PathBuf::from(&item.source);
    if !source.is_file() {
        return ClipImportOutcome {
            id,
            ok: false,
            error: Some(format!("plik źródłowy nie istnieje: {}", source.display())),
        };
    }
    let dest = audio_dir.join(format!("{id}.opus"));

    let is_opus = source
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("opus"));

    let result = if is_opus && !item.trim_silence {
        if fs::canonicalize(&source).ok() == fs::canonicalize(&dest).ok() && dest.exists() {
            return ClipImportOutcome {
                id,
                ok: true,
                error: None,
            };
        }
        clip_stats::record_copy();
        clip_stats::time(stage::copy(), || {
            let temporary = dest.with_extension(format!("{index}.opus.part"));
            let result = fs::copy(&source, &temporary).and_then(|_| fs::rename(&temporary, &dest));
            if result.is_err() {
                let _ = fs::remove_file(&temporary);
            }
            result.map_err(|e| e.to_string())
        })
    } else {
        transcode(&source, &dest, index, item.trim_silence)
    };

    match result {
        Ok(()) => ClipImportOutcome {
            id,
            ok: true,
            error: None,
        },
        Err(error) => ClipImportOutcome {
            id,
            ok: false,
            error: Some(error),
        },
    }
}

/// Decodes `source` (any format `symphonia` is built with codec support for),
/// downmixes to mono and resamples to [`gr_opus::SAMPLE_RATE_HZ`] if needed,
/// then re-encodes it to Ogg/Opus at `dest`, in-process.
///
/// Writes to a `.part` sibling first (named with `index` so concurrent
/// imports never share a temp path — see [`import_one`]) and only renames
/// it onto `dest` once the whole clip has decoded and encoded successfully,
/// so a mid-stream failure never leaves a truncated/corrupt clip at `dest`.
fn transcode(source: &Path, dest: &Path, index: usize, trim_silence: bool) -> Result<(), String> {
    let mono_48k = if source
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("opus"))
    {
        let bytes = fs::read(source).map_err(|e| e.to_string())?;
        gr_opus::decode_clip(&bytes).ok_or("nie udało się zdekodować klipu Opus")?
    } else {
        decode_source(source)?
    };
    let mono_48k = if trim_silence {
        super::silence::shorten_silence(&mono_48k)?
    } else {
        mono_48k
    };

    let encoded = clip_stats::time(stage::encode(), || {
        // One encoder per worker thread, reset between clips, instead of a
        // fresh ~40kB libopus state (plus `silk_InitEncoder` /
        // `celt_encoder_init`) for every one of tens of thousands of files.
        // Sound because the encoder config is a compile-time constant.
        ENCODER.with(|cell| {
            let mut slot = cell.borrow_mut();
            let encoder = match slot.as_mut() {
                Some(encoder) => encoder,
                None => slot.insert(gr_opus::ClipEncoder::new()?),
            };
            encoder.encode_clip(&mono_48k)
        })
    })?;

    clip_stats::time(stage::write(), || {
        let tmp_dest = dest.with_extension(format!("{index}.opus.part"));
        fs::write(&tmp_dest, &encoded).map_err(|e| {
            let _ = fs::remove_file(&tmp_dest);
            format!("nie udało się utworzyć pliku docelowego: {e}")
        })?;

        fs::rename(&tmp_dest, dest).map_err(|e| {
            let _ = fs::remove_file(&tmp_dest);
            format!("nie udało się zapisać pliku docelowego: {e}")
        })
    })
}

fn decode_source(source: &Path) -> Result<Vec<f32>, String> {
    let (mut format, mut decoder, track_id, sample_rate, expected_frames) =
        clip_stats::time(stage::open_probe(), || open_source(source))?;

    let mono_pcm = clip_stats::time(stage::decode(), || {
        decode_to_mono(&mut *format, track_id, &mut *decoder, expected_frames)
    })?;
    clip_stats::record_source(sample_rate, mono_pcm.len());

    let mono_48k = if sample_rate == gr_opus::SAMPLE_RATE_HZ {
        mono_pcm
    } else {
        clip_stats::time(stage::resample(), || {
            resample::to_opus_rate(&mono_pcm, sample_rate)
        })?
    };

    Ok(mono_48k)
}

thread_local! {
    /// See the comment at the `encode` stage in [`transcode`]. `RefCell`
    /// rather than `OnceCell` because encoding needs `&mut`; the borrow
    /// never overlaps since `encode_clip` doesn't re-enter.
    static ENCODER: RefCell<Option<gr_opus::ClipEncoder>> = const { RefCell::new(None) };
}

/// The parts of `transcode`'s setup that touch the file: open, probe the
/// container, pick the default track, and build a decoder for it. Split out
/// so it can be timed as one "open + probe" stage without the rest of
/// `transcode` living inside a closure.
#[allow(clippy::type_complexity)]
fn open_source(
    source: &Path,
) -> Result<
    (
        Box<dyn FormatReader>,
        Box<dyn AudioDecoder>,
        u32,
        u32,
        Option<u64>,
    ),
    String,
> {
    // `open_sequential`, not `File::open` — the import walks each source
    // front-to-back exactly once across a corpus of tens of thousands of
    // files, which is the access pattern FILE_FLAG_SEQUENTIAL_SCAN exists
    // for (same reason the validator's deep pass uses it).
    let file = open_sequential(source)
        .map_err(|e| format!("nie udało się otworzyć pliku źródłowego: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());

    let mut hint = Hint::new();
    if let Some(ext) = source.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| format!("nierozpoznany format źródłowy: {e}"))?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| "plik źródłowy nie zawiera ścieżki audio".to_owned())?;
    let track_id = track.id;
    // Total frames per channel, when the container declares it — used to
    // pre-size the decode buffer so it doesn't realloc as the clip
    // accumulates. `None` (some streams don't carry it) just falls back to
    // growth.
    let expected_frames = track.num_frames;
    let codec_params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(|| "plik źródłowy nie zawiera ścieżki audio".to_owned())?
        .clone();

    let sample_rate = codec_params
        .sample_rate
        .ok_or_else(|| "nieznana częstotliwość próbkowania źródła".to_owned())?;
    let channel_count = codec_params
        .channels
        .as_ref()
        .map(|c| c.count())
        .ok_or_else(|| "nieznana liczba kanałów źródła".to_owned())?;
    if channel_count == 0 {
        return Err("źródło nie zawiera żadnych kanałów audio".to_owned());
    }

    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&codec_params, &AudioDecoderOptions::default())
        .map_err(|e| format!("nieobsługiwany kodek źródłowy: {e}"))?;

    Ok((format, decoder, track_id, sample_rate, expected_frames))
}

/// Decodes the whole clip into mono PCM, downmixing if the source has more
/// than one channel (see the module doc for why full buffering is fine for
/// these short clips).
///
/// The downmix is folded into the decode loop rather than run as a pass
/// afterwards: accumulating planar per-channel buffers and then averaging
/// them walked the clip four times over `input_channels + 1` whole-clip
/// allocations, all to produce a buffer the encoder immediately consumes
/// once.
fn decode_to_mono(
    format: &mut dyn FormatReader,
    track_id: u32,
    decoder: &mut dyn AudioDecoder,
    expected_frames: Option<u64>,
) -> Result<Vec<f32>, String> {
    let mut mono: Vec<f32> = Vec::new();
    // Best-effort pre-size from the declared frame count so the appends
    // below don't repeatedly grow-and-copy. `try_reserve` (not `reserve`) so
    // a bogus/huge declared count can't abort the process on a failed
    // allocation — it just falls back to on-demand growth.
    if let Some(frames) = expected_frames {
        let _ = mono.try_reserve(frames as usize);
    }
    // Reused across packets — `copy_to_vecs_planar` resizes each inner `Vec`
    // to the current packet's frame count, so this only reallocates when a
    // packet is larger than any seen so far.
    let mut planar: Vec<Vec<f32>> = Vec::new();

    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(e) => return Err(format!("błąd demultipleksera źródła: {e}")),
        };
        if packet.track_id != track_id {
            continue;
        }

        let decoded = decoder
            .decode(&packet)
            .map_err(|e| format!("błąd dekodowania źródła: {e}"))?;

        let n_frames = decoded.frames();
        if n_frames == 0 {
            continue;
        }
        // Taken from the decoded buffer, not from the container's declared
        // channel count — a mismatch between the two is a malformed-file
        // case that must not index out of bounds.
        let packet_channels = decoded.spec().channels().count();

        decoded.copy_to_vecs_planar(&mut planar);

        let mut channels = planar.iter();
        let Some(first) = channels.next() else {
            continue;
        };
        // Seed with the first channel, then fold the rest in on top of it
        // and scale once — the packet is touched `packet_channels` times
        // and the finished clip never again.
        let base = mono.len();
        mono.extend_from_slice(first);
        if packet_channels > 1 {
            for chunk in channels {
                for (m, s) in mono[base..].iter_mut().zip(chunk) {
                    *m += *s;
                }
            }
            let scale = 1.0 / packet_channels as f32;
            for m in &mut mono[base..] {
                *m *= scale;
            }
        }
    }

    if mono.is_empty() {
        return Err("plik nie zawiera pakietów audio".to_owned());
    }

    Ok(mono)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_thousands_inserts_commas() {
        assert_eq!(format_thousands(0), "0");
        assert_eq!(format_thousands(999), "999");
        assert_eq!(format_thousands(1_000), "1,000");
        assert_eq!(format_thousands(25_756), "25,756");
        assert_eq!(format_thousands(1_000_000), "1,000,000");
    }
}
