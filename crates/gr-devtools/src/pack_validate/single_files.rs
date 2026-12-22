//! Per-entry checks for the five **single-file** entries of the pack
//! layout: `manifest.json`, `subtitles.json`, `preset.json`, `settings.json`,
//! `plugin.dll`.
//! Each function reads one path, runs the matching parser, and pushes
//! errors / sets the matching report field. Directory-walking checks
//! (audio + images) live in `dir_files.rs`.

use std::fs;
use std::io::{BufReader, Read};
use std::path::Path;

use gr_core::{
    arch_from_pe, Preset, SubtitlesFile, VoicePackManifest, VoicePackSettings, MANIFEST_ENTRY,
    PLUGIN_ENTRY, PRESET_ENTRY, SETTINGS_ENTRY, SUBTITLES_ENTRY,
};

use super::types::{ManifestSummary, PackIssue};

pub(super) fn validate_manifest(
    dir: &Path,
    manifest: &mut Option<ManifestSummary>,
    errors: &mut Vec<PackIssue>,
) {
    let manifest_path = dir.join(MANIFEST_ENTRY);
    if !manifest_path.is_file() {
        return;
    }
    let text = match fs::read_to_string(&manifest_path) {
        Ok(t) => t,
        Err(e) => {
            errors.push(PackIssue::new(
                Some(MANIFEST_ENTRY.to_owned()),
                format!("nie udało się odczytać pliku: {e}"),
            ));
            return;
        }
    };
    let value = match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(v) => v,
        Err(e) => {
            errors.push(PackIssue::new(
                Some(MANIFEST_ENTRY.to_owned()),
                format!("nie udało się sparsować JSON: {e}"),
            ));
            return;
        }
    };
    match VoicePackManifest::parse(value) {
        Ok(m) => {
            *manifest = Some(ManifestSummary::from_manifest(&m));
        }
        Err(e) => errors.push(PackIssue::new(
            Some(MANIFEST_ENTRY.to_owned()),
            format!("manifest jest nieprawidłowy ({}): {}", e.field(), e),
        )),
    }
}

pub(super) fn validate_subtitles(dir: &Path, errors: &mut Vec<PackIssue>) -> Option<SubtitlesFile> {
    let subtitles_path = dir.join(SUBTITLES_ENTRY);
    if !subtitles_path.is_file() {
        errors.push(PackIssue::new(
            None,
            "brak wymaganego pliku subtitles.json".to_owned(),
        ));
        return None;
    }
    let file = match fs::File::open(&subtitles_path) {
        Ok(f) => f,
        Err(e) => {
            errors.push(PackIssue::new(
                Some(SUBTITLES_ENTRY.to_owned()),
                format!("nie udało się otworzyć pliku: {e}"),
            ));
            return None;
        }
    };
    match SubtitlesFile::from_reader(BufReader::new(file)) {
        Ok(s) => Some(s),
        Err(e) => {
            errors.push(PackIssue::new(
                Some(SUBTITLES_ENTRY.to_owned()),
                format!("nie udało się sparsować: {}", e.reason()),
            ));
            None
        }
    }
}

pub(super) fn validate_preset(dir: &Path, errors: &mut Vec<PackIssue>, has_preset: &mut bool) {
    let preset_path = dir.join(PRESET_ENTRY);
    if !preset_path.is_file() {
        return;
    }
    let text = match fs::read_to_string(&preset_path) {
        Ok(t) => t,
        Err(e) => {
            errors.push(PackIssue::new(
                Some(PRESET_ENTRY.to_owned()),
                format!("nie udało się odczytać pliku: {e}"),
            ));
            return;
        }
    };
    match serde_json::from_str::<Preset>(&text) {
        Ok(p) => {
            if let Err(e) = p.validate() {
                errors.push(PackIssue::new(
                    Some(PRESET_ENTRY.to_owned()),
                    format!("preset jest nieprawidłowy: {e}"),
                ));
            } else {
                *has_preset = true;
            }
        }
        Err(e) => errors.push(PackIssue::new(
            Some(PRESET_ENTRY.to_owned()),
            format!("nie udało się sparsować JSON: {e}"),
        )),
    }
}

pub(super) fn validate_settings(dir: &Path, errors: &mut Vec<PackIssue>, has_settings: &mut bool) {
    let settings_path = dir.join(SETTINGS_ENTRY);
    if !settings_path.is_file() {
        return;
    }
    let text = match fs::read_to_string(&settings_path) {
        Ok(text) => text,
        Err(error) => {
            errors.push(PackIssue::new(
                Some(SETTINGS_ENTRY.to_owned()),
                format!("nie udało się odczytać pliku: {error}"),
            ));
            return;
        }
    };
    match serde_json::from_str::<VoicePackSettings>(&text) {
        Ok(settings) => match settings.validate() {
            Ok(()) => *has_settings = true,
            Err(error) => errors.push(PackIssue::new(
                Some(SETTINGS_ENTRY.to_owned()),
                format!("ustawienia są nieprawidłowe: {error}"),
            )),
        },
        Err(error) => errors.push(PackIssue::new(
            Some(SETTINGS_ENTRY.to_owned()),
            format!("nie udało się sparsować JSON: {error}"),
        )),
    }
}

/// Header bytes needed for the PE COFF Machine sniff. The full `e_lfanew`
/// offset is read at most 4 KiB in to cover any PE alignment, but never
/// the whole DLL (a HOOK plugin can easily be 10-50 MB).
const PE_HEADER_BYTES: usize = 4 * 1024;

pub(super) fn validate_plugin(dir: &Path, errors: &mut Vec<PackIssue>, has_plugin: &mut bool) {
    let dll_path = dir.join(PLUGIN_ENTRY);
    if !dll_path.is_file() {
        return;
    }
    match read_pe_header(&dll_path) {
        Ok(bytes) => match arch_from_pe(&bytes) {
            Some(arch) => {
                tracing::info!(arch = arch.as_str(), "plugin.dll: PE arch detected");
                *has_plugin = true;
            }
            None => errors.push(PackIssue::new(
                Some(PLUGIN_ENTRY.to_owned()),
                "plik nie jest rozpoznanym PE DLL".to_owned(),
            )),
        },
        Err(e) => errors.push(PackIssue::new(
            Some(PLUGIN_ENTRY.to_owned()),
            format!("nie udało się odczytać nagłówka: {e}"),
        )),
    }
}

/// Read at most [`PE_HEADER_BYTES`] from the start of `path`. Returns the
/// shorter slice on EOF (the validator's PE parser only needs ~0x46 bytes
/// anyway; this is generous). Uses `FILE_FLAG_SEQUENTIAL_SCAN` on Windows
/// so Defender's real-time scanner treats the access as a stream.
fn read_pe_header(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = open_plugin_dll(path)?;
    let mut buf = vec![0u8; PE_HEADER_BYTES];
    let read = file.read(&mut buf)?;
    buf.truncate(read);
    Ok(buf)
}

fn open_plugin_dll(path: &Path) -> std::io::Result<fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        fs::File::open(path)
    }
}
