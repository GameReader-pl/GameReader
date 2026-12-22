use std::fs;
use std::path::Path;

use gr_core::{
    HookMatchStrategy, ManifestRequirement, MatchStrategy, PackHookOverrides, PackOcrOverrides,
    PackSoundOverrides, VoicePackManifest, VoicePackSettings, AUDIO_DIR, MANIFEST_ENTRY,
    PLUGIN_ENTRY, PRESET_ENTRY, SETTINGS_ENTRY,
};
use uuid::Uuid;

use super::{
    clip_stats, import_pack_clips, list_pack_clips, read_pack_settings, read_pack_subtitles,
    read_subtitles_from_path, subtitles_from_lines, write_pack_manifest, write_pack_settings,
    write_pack_subtitles, ClipImportItem, CoverCrop, CoverFormat, PackManifestInput,
    SubtitleEntryDto,
};

fn manifest_input() -> PackManifestInput {
    PackManifestInput {
        name: "Test Pack".to_owned(),
        version: "1.2.3".to_owned(),
        author: "Author".to_owned(),
        tts_engine: "Engine".to_owned(),
        tts_voice: Some("Brian".to_owned()),
        locale: Some(" pl-PL ".to_owned()),
        description: Some(" Description ".to_owned()),
        requirements: vec![ManifestRequirement {
            name: "Spolszczenie".to_owned(),
            description: "Zainstaluj przed uruchomieniem".to_owned(),
            url: Some("https://example.com/mod".to_owned()),
        }],
    }
}

#[test]
fn manifest_id_is_generated_once_and_capabilities_follow_folder() {
    let dir = tempfile::tempdir().unwrap();
    let first = write_pack_manifest(dir.path(), manifest_input()).unwrap();
    let first_id = first.id.unwrap();
    assert_eq!(Uuid::parse_str(&first_id).unwrap().get_version_num(), 4);

    fs::write(dir.path().join(PRESET_ENTRY), b"{}").unwrap();
    fs::write(dir.path().join(PLUGIN_ENTRY), b"dll").unwrap();
    let second = write_pack_manifest(dir.path(), manifest_input()).unwrap();
    assert_eq!(second.id.as_deref(), Some(first_id.as_str()));

    let value =
        serde_json::from_slice(&fs::read(dir.path().join(MANIFEST_ENTRY)).unwrap()).unwrap();
    let manifest = VoicePackManifest::parse(value).unwrap();
    assert!(manifest.has_preset);
    assert!(manifest.has_plugin);
    assert_eq!(manifest.locale.as_deref(), Some("pl-PL"));
    assert_eq!(manifest.description.as_deref(), Some("Description"));
    assert_eq!(manifest.tts_voice.as_deref(), Some("Brian"));
}

#[test]
fn requirements_are_validated_written_and_returned() {
    let dir = tempfile::tempdir().unwrap();
    let summary = write_pack_manifest(dir.path(), manifest_input()).unwrap();
    assert_eq!(summary.requirements.len(), 1);
    assert_eq!(summary.requirements[0].name, "Spolszczenie");

    let value =
        serde_json::from_slice(&fs::read(dir.path().join(MANIFEST_ENTRY)).unwrap()).unwrap();
    let manifest = VoicePackManifest::parse(value).unwrap();
    assert_eq!(manifest.requirements, summary.requirements);
}

#[test]
fn settings_round_trip_preserves_all_sections_including_hook() {
    let dir = tempfile::tempdir().unwrap();
    let settings = VoicePackSettings {
        sound: Some(PackSoundOverrides {
            playback_speed: Some(1.2),
            max_catch_up_speed: Some(1.6),
        }),
        ocr: Some(PackOcrOverrides {
            capture_interval: Some(300),
            adaptive_capture: Some(false),
            backoff_after_quiet_ticks: Some(20),
            backoff_max_interval_ms: Some(800),
            hold_skip_detection: Some(false),
            hold_redetect_ticks: Some(6),
            match_strategy: Some(MatchStrategy::Typewriter),
            ..Default::default()
        }),
        hook: Some(PackHookOverrides {
            match_strategy: Some(HookMatchStrategy::WholeText),
        }),
    };
    write_pack_settings(dir.path(), &settings).unwrap();
    assert_eq!(read_pack_settings(dir.path()).unwrap(), Some(settings));
}

#[test]
fn empty_settings_delete_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(SETTINGS_ENTRY), b"{}").unwrap();
    write_pack_settings(dir.path(), &VoicePackSettings::default()).unwrap();
    assert!(!dir.path().join(SETTINGS_ENTRY).exists());
    assert_eq!(read_pack_settings(dir.path()).unwrap(), None);
}

#[test]
fn subtitles_from_lines_numbers_ids_and_skips_blanks() {
    let entries = subtitles_from_lines("  Pierwsza linia \n\n Druga \n   \nTrzecia", None);
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].id, "subtitle_0000001");
    assert_eq!(entries[0].text, "Pierwsza linia");
    assert_eq!(entries[1].id, "subtitle_0000002");
    assert_eq!(entries[2].id, "subtitle_0000003");
    assert_eq!(entries[2].text, "Trzecia");

    let pl = subtitles_from_lines("Cześć", Some("pl"));
    assert!(pl[0].text.is_empty());
    assert_eq!(pl[0].texts.get("pl"), Some(&"Cześć".to_owned()));

    let en = subtitles_from_lines("Hello", Some("en"));
    assert!(en[0].text.is_empty());
    assert_eq!(en[0].texts.get("en"), Some(&"Hello".to_owned()));
}

#[test]
fn subtitles_round_trip_through_disk() {
    let dir = tempfile::tempdir().unwrap();
    let entries = vec![
        SubtitleEntryDto {
            id: "subtitle_0000001".to_owned(),
            text: "Cześć".to_owned(),
            texts: std::collections::HashMap::new(),
        },
        SubtitleEntryDto {
            id: "subtitle_0000002".to_owned(),
            text: "Do zobaczenia".to_owned(),
            texts: std::collections::HashMap::new(),
        },
    ];
    write_pack_subtitles(dir.path(), &entries).unwrap();
    assert_eq!(read_pack_subtitles(dir.path()).unwrap(), entries);
}

#[test]
fn read_pack_subtitles_absent_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    assert!(read_pack_subtitles(dir.path()).unwrap().is_empty());
}

#[test]
fn write_pack_subtitles_rejects_empty_id() {
    let dir = tempfile::tempdir().unwrap();
    let entries = vec![SubtitleEntryDto {
        id: "  ".to_owned(),
        text: "x".to_owned(),
        texts: std::collections::HashMap::new(),
    }];
    assert!(write_pack_subtitles(dir.path(), &entries).is_err());
}

#[test]
fn list_pack_clips_returns_sorted_opus_stems() {
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join(AUDIO_DIR);
    fs::create_dir_all(&audio).unwrap();
    fs::write(audio.join("subtitle_0000002.opus"), b"OggS").unwrap();
    fs::write(audio.join("subtitle_0000001.opus"), b"OggS").unwrap();
    fs::write(audio.join("notes.txt"), b"ignore me").unwrap();
    let stems = list_pack_clips(dir.path()).unwrap();
    assert_eq!(stems, vec!["subtitle_0000001", "subtitle_0000002"]);
}

/// A minimal, valid, hand-built mono 16-bit PCM WAV file — small enough to
/// inline, but a real RIFF/WAVE container `symphonia` must actually parse
/// (not a placeholder byte pattern). `num_samples` lets tests build clips
/// of distinguishably different lengths.
fn tiny_wav(sample_rate: u32, num_samples: u32) -> Vec<u8> {
    let channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let data = vec![0u8; (num_samples * 2) as usize]; // 16-bit mono => 2 bytes/sample

    let byte_rate = sample_rate * channels as u32 * (bits_per_sample / 8) as u32;
    let block_align = channels * (bits_per_sample / 8);
    let subchunk2_size = data.len() as u32;

    let mut buf = Vec::new();
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + subchunk2_size).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&bits_per_sample.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&subchunk2_size.to_le_bytes());
    buf.extend_from_slice(&data);
    buf
}

/// A minimal, valid, hand-built stereo 16-bit PCM WAV file, with every
/// frame set to the same constant `(left, right)` sample pair — enough to
/// prove a downmix actually averaged the channels rather than, say,
/// silently dropping one of them.
fn tiny_stereo_wav(sample_rate: u32, num_frames: u32, left: i16, right: i16) -> Vec<u8> {
    let channels: u16 = 2;
    let bits_per_sample: u16 = 16;
    let mut data = Vec::with_capacity((num_frames * 4) as usize);
    for _ in 0..num_frames {
        data.extend_from_slice(&left.to_le_bytes());
        data.extend_from_slice(&right.to_le_bytes());
    }

    let byte_rate = sample_rate * channels as u32 * (bits_per_sample / 8) as u32;
    let block_align = channels * (bits_per_sample / 8);
    let subchunk2_size = data.len() as u32;

    let mut buf = Vec::new();
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + subchunk2_size).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&bits_per_sample.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&subchunk2_size.to_le_bytes());
    buf.extend_from_slice(&data);
    buf
}

/// Independently decodes `path` through `gr_opus::decode_clip` (a fresh
/// decode session, nothing shared with the encoder that produced it) and
/// returns the total number of decoded frames (mono, so 1 sample = 1
/// frame). Panics if the file isn't a valid, fully-decodable Ogg/Opus
/// stream — `decode_clip` also enforces mono internally, so a passing call
/// here doubles as proof the clip is mono.
fn decode_total_opus_frames(path: &Path) -> u64 {
    let bytes = fs::read(path).unwrap();
    let pcm = gr_opus::decode_clip(&bytes).expect("produced clip must decode cleanly");
    pcm.len() as u64
}

/// Asserts `dir/audio/` has no leftover `*.part` temp files from the
/// atomic-rename write path — a leftover would mean some transcode left
/// the folder in a half-written state.
fn assert_no_leftover_part_files(dir: &Path) {
    let leftover: Vec<_> = fs::read_dir(dir.join(AUDIO_DIR))
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .path()
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e == "part")
        })
        .collect();
    assert!(
        leftover.is_empty(),
        "expected no leftover .part temp files, got {leftover:?}"
    );
}

/// End-to-end round trip for the FFmpeg replacement: a WAV source is
/// transcoded in-process (symphonia decode + `gr-opus` encode) and the
/// produced `audio/<id>.opus` is then independently decoded back through
/// `gr-opus` to confirm it's a genuinely valid, playable Ogg/Opus stream —
/// not just "a file got written".
#[test]
fn import_transcodes_wav_to_playable_opus() {
    let dir = tempfile::tempdir().unwrap();
    let src_dir = tempfile::tempdir().unwrap();
    let wav_path = src_dir.path().join("clip.wav");
    fs::write(&wav_path, tiny_wav(44_100, 4_410)).unwrap(); // 0.1s at 44.1kHz

    let items = vec![ClipImportItem {
        trim_silence: false,
        source: wav_path.to_str().unwrap().to_owned(),
        id: "x".to_owned(),
    }];
    let result = import_pack_clips(dir.path(), &items, &|_, _| {}).unwrap();
    assert_eq!(result.outcomes.len(), 1);
    assert!(
        result.outcomes[0].ok,
        "expected transcode to succeed, got {:#?}",
        result.outcomes[0]
    );
    assert_eq!(result.timings.files_processed, 1);
    assert!(result.timings.first_thousand_files_secs.is_none());
    assert!(result.timings.total_secs >= 0.0);

    let opus_path = dir.path().join(AUDIO_DIR).join("x.opus");
    assert!(opus_path.is_file());
    assert_no_leftover_part_files(dir.path());
    assert!(
        decode_total_opus_frames(&opus_path) > 0,
        "expected at least one decoded frame"
    );
}

/// Proves the `rayon`-parallelized import path (added to fix single-core
/// CPU utilization on large batches) doesn't let concurrent transcodes
/// cross-contaminate each other's output: each of several same-batch clips
/// is a different, distinguishable length, so a bug that let one item's
/// encoder or temp file bleed into another's would show up as a wrong
/// frame count on at least one output.
#[test]
fn parallel_import_does_not_cross_contaminate_clips() {
    let dir = tempfile::tempdir().unwrap();
    let src_dir = tempfile::tempdir().unwrap();

    let lengths_samples: Vec<u32> = (1..=8).map(|n| n * 4_410).collect(); // 0.1s .. 0.8s at 44.1kHz
    let items: Vec<ClipImportItem> = lengths_samples
        .iter()
        .enumerate()
        .map(|(i, &len)| {
            let wav_path = src_dir.path().join(format!("clip{i}.wav"));
            fs::write(&wav_path, tiny_wav(44_100, len)).unwrap();
            ClipImportItem {
                trim_silence: false,
                source: wav_path.to_str().unwrap().to_owned(),
                id: format!("clip{i}"),
            }
        })
        .collect();

    let outcomes = import_pack_clips(dir.path(), &items, &|_, _| {})
        .unwrap()
        .outcomes;
    assert_eq!(outcomes.len(), items.len());
    for outcome in &outcomes {
        assert!(
            outcome.ok,
            "expected transcode to succeed, got {outcome:#?}"
        );
    }
    assert_no_leftover_part_files(dir.path());

    // Each output's decoded frame count must be in the same relative order
    // as its source length — proof no two items' streams got mixed up.
    let mut frame_counts = Vec::with_capacity(items.len());
    for i in 0..items.len() {
        let opus_path = dir.path().join(AUDIO_DIR).join(format!("clip{i}.opus"));
        frame_counts.push(decode_total_opus_frames(&opus_path));
    }
    for window in frame_counts.windows(2) {
        assert!(
            window[0] < window[1],
            "expected strictly increasing frame counts across increasing source lengths, got {frame_counts:?}"
        );
    }
}

/// A stereo source must be downmixed to mono on import — voice-pack clips
/// are always mono, and `gr-audio`'s engine is mono internally, so storing
/// stereo would just waste space and force a downmix at every playback
/// instead of once at import. `gr_opus::decode_clip` itself rejects
/// anything but a mono stream, so a successful decode here doubles as the
/// mono proof (see [`decode_total_opus_frames`]).
#[test]
fn import_downmixes_stereo_source_to_mono() {
    let dir = tempfile::tempdir().unwrap();
    let src_dir = tempfile::tempdir().unwrap();

    let stereo_wav = src_dir.path().join("stereo.wav");
    fs::write(&stereo_wav, tiny_stereo_wav(44_100, 4_410, 16_000, 8_000)).unwrap();

    let items = vec![ClipImportItem {
        trim_silence: false,
        source: stereo_wav.to_str().unwrap().to_owned(),
        id: "stereo".to_owned(),
    }];
    let outcomes = import_pack_clips(dir.path(), &items, &|_, _| {})
        .unwrap()
        .outcomes;
    assert!(
        outcomes[0].ok,
        "expected transcode to succeed, got {:#?}",
        outcomes[0]
    );

    let opus_path = dir.path().join(AUDIO_DIR).join("stereo.opus");
    assert!(
        decode_total_opus_frames(&opus_path) > 0,
        "stereo source must decode cleanly as mono Opus"
    );
}

/// Unlike the old Vorbis path (which passed the source rate through
/// unchanged), Opus only accepts a fixed set of native sample rates, so
/// every source — whatever rate it started at (44.1kHz, 48kHz, or anything
/// else) — is resampled to `gr_opus::SAMPLE_RATE_HZ` (48kHz) before
/// encoding. Proven by contrast with the pre-migration behavior: sources of
/// the same real-world duration (0.1s) at three different rates must all
/// decode back to close to the same frame count (~4800 @48kHz), not to
/// three different counts matching their original rates.
#[test]
fn import_resamples_sources_to_48k() {
    let dir = tempfile::tempdir().unwrap();
    let src_dir = tempfile::tempdir().unwrap();

    let rate_44100_wav = src_dir.path().join("r44100.wav");
    fs::write(&rate_44100_wav, tiny_wav(44_100, 4_410)).unwrap(); // 0.1s at 44.1kHz
    let rate_48000_wav = src_dir.path().join("r48000.wav");
    fs::write(&rate_48000_wav, tiny_wav(48_000, 4_800)).unwrap(); // 0.1s at 48kHz
    let rate_22050_wav = src_dir.path().join("r22050.wav");
    fs::write(&rate_22050_wav, tiny_wav(22_050, 2_205)).unwrap(); // 0.1s at 22.05kHz

    let items = vec![
        ClipImportItem {
            trim_silence: false,
            source: rate_44100_wav.to_str().unwrap().to_owned(),
            id: "r44100".to_owned(),
        },
        ClipImportItem {
            trim_silence: false,
            source: rate_48000_wav.to_str().unwrap().to_owned(),
            id: "r48000".to_owned(),
        },
        ClipImportItem {
            trim_silence: false,
            source: rate_22050_wav.to_str().unwrap().to_owned(),
            id: "r22050".to_owned(),
        },
    ];
    let outcomes = import_pack_clips(dir.path(), &items, &|_, _| {})
        .unwrap()
        .outcomes;
    for outcome in &outcomes {
        assert!(
            outcome.ok,
            "expected transcode to succeed, got {outcome:#?}"
        );
    }

    let opus_44100 = dir.path().join(AUDIO_DIR).join("r44100.opus");
    let opus_48000 = dir.path().join(AUDIO_DIR).join("r48000.opus");
    let opus_22050 = dir.path().join(AUDIO_DIR).join("r22050.opus");

    // ~0.1s @48kHz = 4800 samples; allow slack for resampler/frame-boundary
    // rounding at each of the three different source rates.
    for (path, label) in [
        (&opus_44100, "44.1kHz"),
        (&opus_48000, "48kHz"),
        (&opus_22050, "22.05kHz"),
    ] {
        let frames = decode_total_opus_frames(path);
        let diff = (frames as i64 - 4_800).abs();
        assert!(
            diff < 1_000,
            "{label} source: expected ~4800 frames after resample to 48kHz, got {frames}"
        );
    }
}

// --- subtitles_io.rs: paths not exercised by the transcode/manifest tests above ---

#[test]
fn read_subtitles_from_path_txt_extension_is_one_line_per_subtitle() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lines.txt");
    fs::write(&path, "Pierwsza linia\nDruga linia\n").unwrap();
    let entries = read_subtitles_from_path(&path).unwrap();
    assert_eq!(
        entries,
        subtitles_from_lines("Pierwsza linia\nDruga linia\n", None)
    );
}

#[test]
fn read_subtitles_from_path_non_txt_extension_is_parsed_as_json() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("export.dat");
    fs::write(&path, br#"{"entries":[{"id":"a","text":"hi"}]}"#).unwrap();
    let entries = read_subtitles_from_path(&path).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, "a");
    assert_eq!(entries[0].text, "hi");
}

#[test]
fn read_subtitles_from_path_invalid_json_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("export.json");
    fs::write(&path, b"not json at all").unwrap();
    assert!(read_subtitles_from_path(&path).is_err());
}

#[test]
fn read_subtitles_from_path_missing_file_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    assert!(read_subtitles_from_path(&dir.path().join("missing.json")).is_err());
    assert!(read_subtitles_from_path(&dir.path().join("missing.txt")).is_err());
}

#[test]
fn read_pack_subtitles_invalid_json_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("subtitles.json"), b"not json at all").unwrap();
    assert!(read_pack_subtitles(dir.path()).is_err());
}

/// When an entry carries only per-language `texts` (no legacy top-level
/// `text`), the loader must fall back via `gr_core::default_language`: "pl"
/// wins over "en" when both are present.
#[test]
fn read_pack_subtitles_falls_back_to_preferred_language() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("subtitles.json"),
        // `texts` is `#[serde(flatten)]`, so per-language values are plain
        // top-level keys ("en"/"pl"), not nested under a "texts" object.
        br#"{"entries":[{"id":"a","en":"Hello","pl":"Czesc"}]}"#,
    )
    .unwrap();
    let entries = read_pack_subtitles(dir.path()).unwrap();
    assert_eq!(entries[0].text, "Czesc");
}

/// With no "pl"/"en" key present, the fallback lands on whichever single
/// language key is available.
#[test]
fn read_pack_subtitles_falls_back_to_only_available_language() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("subtitles.json"),
        br#"{"entries":[{"id":"a","fr":"Bonjour"}]}"#,
    )
    .unwrap();
    let entries = read_pack_subtitles(dir.path()).unwrap();
    assert_eq!(entries[0].text, "Bonjour");
}

/// An entry with neither `text` nor `texts` has no language to fall back
/// to — `default_language` must return `None` and leave `text` empty
/// rather than panicking.
#[test]
fn read_pack_subtitles_with_no_text_and_no_languages_stays_empty() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("subtitles.json"),
        br#"{"entries":[{"id":"a"}]}"#,
    )
    .unwrap();
    let entries = read_pack_subtitles(dir.path()).unwrap();
    assert_eq!(entries[0].text, "");
}

// --- clip_stats.rs: the stage-timing/rate-histogram counters ---------------
//
// These counters are process-wide statics touched by every real transcode
// test above (via `clips.rs`), so assertions here are restricted to sample
// rates and an "other" bucket that no transcode test in this file ever
// uses (`12_000`, `24_000`, `999_999`, and the `rate == 0` edge case) —
// their deltas are deterministic no matter what else in the suite runs
// concurrently. `snapshot()` and `reset()` themselves are otherwise never
// called by any test (the transcode tests only assert on `ClipImportResult`).
#[test]
fn clip_stage_stats_snapshot_and_reset_cover_histogram_and_counters() {
    clip_stats::record_copy();
    assert!(clip_stats::snapshot().copied_files >= 1);

    // Untracked rates (including the `rate == 0` edge, which must also skip
    // the decoded-audio-seconds accumulation) land in the "other" bucket.
    // No transcode test above ever calls `record_source` with an untracked
    // rate, so this delta is exclusively ours.
    let before_other = clip_stats::snapshot().other_rate_files;
    clip_stats::record_source(999_999, 1_000);
    clip_stats::record_source(0, 500);
    let after_other = clip_stats::snapshot().other_rate_files;
    assert_eq!(after_other - before_other, 2);

    // A tracked rate that no transcode test uses gets its own histogram
    // bucket with an exact count.
    clip_stats::record_source(12_000, 500);
    clip_stats::record_source(12_000, 300);
    let bucket = clip_stats::snapshot()
        .rate_histogram
        .iter()
        .find(|&&(rate, _)| rate == 12_000)
        .map(|&(_, count)| count);
    assert_eq!(bucket, Some(2));

    // `reset()` zeroes every counter, including the untracked-rate bucket
    // and every tracked-rate bucket — both exclusively ours, so this is
    // race-free regardless of what else is running concurrently.
    clip_stats::record_source(24_000, 42);
    clip_stats::reset();
    let after_reset = clip_stats::snapshot();
    assert_eq!(after_reset.other_rate_files, 0);
    assert!(!after_reset
        .rate_histogram
        .iter()
        .any(|&(rate, _)| rate == 12_000 || rate == 24_000));
}

// --- types.rs: error Display/conversion + trivial data-holder shapes -------

#[test]
fn pack_authoring_error_display_and_string_conversion() {
    let io_error = super::types::io_err(
        Path::new("x.json"),
        std::io::Error::new(std::io::ErrorKind::NotFound, "nope"),
    );
    assert!(io_error.to_string().contains("I/O error at"));
    let message: String = io_error.into();
    assert!(message.contains("nope"));

    assert_eq!(
        super::types::PackAuthoringError::InvalidManifest("bad".to_owned()).to_string(),
        "invalid manifest: bad"
    );
    assert_eq!(
        super::types::PackAuthoringError::InvalidSettings("bad".to_owned()).to_string(),
        "invalid settings: bad"
    );
    assert_eq!(
        super::types::PackAuthoringError::InvalidSubtitles("bad".to_owned()).to_string(),
        "invalid subtitles: bad"
    );
    assert_eq!(
        super::types::PackAuthoringError::InvalidInput("bad".to_owned()).to_string(),
        "invalid input: bad"
    );
}

#[test]
fn cover_format_serde_roundtrip() {
    let json = serde_json::to_string(&CoverFormat::Jpeg).unwrap();
    assert!(matches!(
        serde_json::from_str::<CoverFormat>(&json).unwrap(),
        CoverFormat::Jpeg
    ));

    let json = serde_json::to_string(&CoverFormat::Png).unwrap();
    assert!(matches!(
        serde_json::from_str::<CoverFormat>(&json).unwrap(),
        CoverFormat::Png
    ));
}

#[test]
fn cover_crop_fields_copy_and_serde_roundtrip() {
    let crop = CoverCrop {
        x: 1,
        y: 2,
        width: 3,
        height: 4,
    };
    let copied = crop; // Copy, not just Clone.
    assert_eq!(copied.x, 1);
    let _ = format!("{crop:?}");

    let json = serde_json::to_string(&crop).unwrap();
    let back: CoverCrop = serde_json::from_str(&json).unwrap();
    assert_eq!(back.width, 3);
    assert_eq!(back.height, 4);
}

#[test]
fn pack_manifest_input_clone_debug_and_serde_roundtrip() {
    let input = manifest_input();
    let cloned = input.clone();
    assert_eq!(cloned.name, input.name);
    let _ = format!("{input:?}");

    let json = serde_json::to_string(&input).unwrap();
    let back: PackManifestInput = serde_json::from_str(&json).unwrap();
    assert_eq!(back.version, input.version);
    assert_eq!(back.requirements.len(), input.requirements.len());
}
