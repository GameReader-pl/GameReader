use super::{
    audio_fingerprint::fingerprint_inputs,
    audio_options::{AudioImportOptions, AudioMappingMode},
    audio_scan_types::{AudioImportPlan, AudioMappingPreview, AudioScanSummary, UnmatchedClip},
    audio_source_status::SourceStatus,
    audio_sources::{collect_sources, is_opus},
    clip_id::safe_id,
    clips::ClipImportItem,
    subtitles_io::read_pack_subtitles,
};
use rayon::prelude::*;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

/// Scans and pairs audio without modifying any files. Sequential pairing requires
/// equal counts; ambiguous IDs block import. Processing always re-encodes a clip.
pub fn plan_audio_import(
    dir: &Path,
    paths: &[PathBuf],
    options: &AudioImportOptions,
    progress: &(dyn Fn(u32, u32) + Send + Sync),
) -> Result<AudioImportPlan, String> {
    let subtitles = read_pack_subtitles(dir).map_err(|e| e.to_string())?;
    let sources = collect_sources(paths)?;
    progress(sources.len() as u32, 0);
    let trim_silence = options
        .trim_silence
        .unwrap_or_else(|| sources.iter().any(|source| !is_opus(source)));
    let mut summary = AudioScanSummary {
        scanned: sources.len() as u32,
        trim_silence,
        ..Default::default()
    };
    let mut ids = HashMap::new();
    let mut filenames = HashSet::new();
    for entry in &subtitles {
        if !safe_id(&entry.id)
            || !filenames.insert(entry.id.to_lowercase())
            || ids.insert(entry.id.as_str(), entry).is_some()
        {
            return Err(format!(
                "Nieprawidłowe lub powtórzone ID napisu: {}",
                entry.id
            ));
        }
    }
    if options.mapping == AudioMappingMode::Order && sources.len() != subtitles.len() {
        summary.problems.push(format!("Łączenie po kolejności wymaga tej samej liczby plików i napisów: {} audio, {} napisów. Uzupełnij brakujące pliki lub wybierz dopasowanie po ID.", sources.len(), subtitles.len()));
    }
    let mut assigned = HashSet::new();
    let mut items = Vec::new();
    let mut hash = fingerprint_inputs(&subtitles, options)?;
    let audio_dir = dir.join(gr_core::AUDIO_DIR);
    let canonical_audio = audio_dir.canonicalize().ok();
    let resolve_entry = |index: usize, source: &Path| {
        let stem = source
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        match options.mapping {
            AudioMappingMode::Id => ids.get(stem).copied(),
            AudioMappingMode::Order => subtitles.get(index),
        }
    };
    // Metadata calls dominate large re-scans; keep them parallel and reuse each result.
    let statuses: Vec<_> = sources
        .par_iter()
        .enumerate()
        .map(|(index, source)| {
            SourceStatus::read(
                source,
                resolve_entry(index, source).map(|e| audio_dir.join(format!("{}.opus", e.id))),
            )
        })
        .collect::<Result<_, _>>()?;
    for (index, (source, status)) in sources.iter().zip(statuses).enumerate() {
        hash.update(source.to_string_lossy().as_bytes());
        hash.update(status.fingerprint.as_bytes());
        let opus = is_opus(source);
        summary.opus_count += u32::from(opus);
        let stem = source
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let entry = resolve_entry(index, source);
        let Some(entry) = entry else {
            summary.unmatched_total += 1;
            if summary.unmatched_sample.len() < 200 {
                summary.unmatched_sample.push(UnmatchedClip {
                    source: source.to_string_lossy().into_owned(),
                    filename: source
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    id: stem.to_owned(),
                });
            }
            continue;
        };
        if !assigned.insert(&entry.id) {
            if summary.problems.len() < 50 {
                summary.problems.push(format!(
                    "Kilka plików wskazuje na ID {}. Wybierz jedno nagranie.",
                    entry.id
                ));
            }
            continue;
        }
        summary.matched += 1;
        let replaces_existing = status.exists;
        if options.mapping == AudioMappingMode::Order {
            if let Some(audio) = &canonical_audio {
                if source.starts_with(audio) && audio.join(format!("{}.opus", entry.id)) != *source
                {
                    return Err("Do łączenia po kolejności wybierz źródła spoza folderu audio voicepacka, aby nie nadpisać innych nagrań źródłowych.".into());
                }
            }
        }
        if summary.preview.len() < 100 {
            summary.preview.push(AudioMappingPreview {
                source: source.to_string_lossy().into_owned(),
                id: entry.id.clone(),
                text: entry.text.clone(),
                trim_silence,
                replaces_existing,
            });
        }
        if !trim_silence && options.mapping == AudioMappingMode::Id && status.current {
            summary.already_current += 1;
        } else {
            summary.overwrite_count += u32::from(replaces_existing);
            items.push(ClipImportItem {
                source: source.to_string_lossy().into_owned(),
                id: entry.id.clone(),
                trim_silence,
            });
        }
        if index % 1000 == 0 {
            progress(summary.scanned, summary.matched);
        }
    }
    summary.to_transcode = items.len() as u32;
    summary.fingerprint = hash.finalize().to_hex().to_string();
    progress(summary.scanned, summary.matched);
    Ok(AudioImportPlan { summary, items })
}
