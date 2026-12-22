//! Folder-wide checks: subtitle↔audio ID cross-check + top-level
//! allowlist sweep. These don't validate any single file — they run after
//! the per-entry checks have collected their facts.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use gr_core::SubtitlesFile;

use super::types::PackIssue;

/// Collapse the per-clip ID list collected by `entries::validate_audio`
/// into a deduplicated set. Returns `None` when the folder has no audio
/// so the caller can skip the clip-count assignment.
pub(super) fn audio_ids_as_set(audio_ids: &[String]) -> Option<HashSet<String>> {
    if audio_ids.is_empty() {
        return None;
    }
    Some(audio_ids.iter().cloned().collect())
}

pub(super) fn cross_check_subtitles_vs_audio(
    subtitles: &Option<SubtitlesFile>,
    audio_ids: &[String],
    warnings: &mut Vec<PackIssue>,
) {
    let Some(s) = subtitles else {
        return;
    };
    let subtitle_ids: HashSet<&str> = s.entries.iter().map(|e| e.id.as_str()).collect();
    let audio_set: HashSet<&str> = audio_ids.iter().map(String::as_str).collect();

    let missing_clips: Vec<&str> = subtitle_ids
        .iter()
        .filter(|id| !audio_set.contains(**id))
        .copied()
        .collect();
    if !missing_clips.is_empty() {
        warnings.push(PackIssue::new(
            None,
            format!(
                "{} z {} napisów nie ma pasującego pliku audio ({}); budowa nadal możliwa",
                missing_clips.len(),
                subtitle_ids.len(),
                missing_clips
                    .iter()
                    .take(5)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ));
    }

    let orphan_clips: Vec<&str> = audio_set
        .iter()
        .filter(|id| !subtitle_ids.contains(**id))
        .copied()
        .collect();
    if !orphan_clips.is_empty() {
        warnings.push(PackIssue::new(
            None,
            format!(
                "{} plik(ów) audio nie ma wpisu w subtitles.json ({})",
                orphan_clips.len(),
                orphan_clips
                    .iter()
                    .take(5)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ));
    }
}

pub(super) fn sweep_top_level_allowlist(dir: &Path, warnings: &mut Vec<PackIssue>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    for name in names {
        if super::is_allowlisted_root(&name) {
            continue;
        }
        warnings.push(PackIssue::new(
            Some(name.clone()),
            "nie jest częścią układu voicepacka — zostanie pominięty".to_owned(),
        ));
    }
}
