use super::{audio_options::AudioImportOptions, subtitles_io::SubtitleEntryDto};

pub(super) fn fingerprint_inputs(
    subtitles: &[SubtitleEntryDto],
    options: &AudioImportOptions,
) -> Result<blake3::Hasher, String> {
    let mut hash = blake3::Hasher::new();
    hash.update(&serde_json::to_vec(options).map_err(|e| e.to_string())?);
    for entry in subtitles {
        // JSON languages are a HashMap; canonical ordering is required for
        // the preview and import to produce the same fingerprint.
        let texts: std::collections::BTreeMap<_, _> = entry.texts.iter().collect();
        hash.update(
            &serde_json::to_vec(&(&entry.id, &entry.text, texts)).map_err(|e| e.to_string())?,
        );
    }
    Ok(hash)
}
