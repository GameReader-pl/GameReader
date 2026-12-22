use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use gr_core::{
    arch_from_pe, EmbeddedPlugin, Preset, VoicePack, VoicePackError, VoicePackId,
    VoicePackManifest, VoicePackRepository, VoicePackSettings, COVER_CANDIDATES, IMAGES_DIR,
    MANIFEST_ENTRY, PLUGIN_ENTRY, PRESET_ENTRY, SETTINGS_ENTRY,
};

use crate::library::VoicePackLibrary;
use crate::pack_index;

/// The capability + art embeds extracted from a pack `.zip` at install: the OCR
/// preset (from `preset.json`), the HOOK plugin (root `plugin.dll`, extracted to
/// disk), the optional cover image path (`images/cover.{jpg,jpeg,png,webp}`),
/// and the pack-authored overrides (`settings.json`). A pack must embed at
/// least one of `preset`/`plugin`.
#[derive(Debug, Default)]
struct Embeds {
    preset: Option<Preset>,
    plugin: Option<EmbeddedPlugin>,
    cover_path: Option<String>,
    settings: Option<VoicePackSettings>,
}

/// Streaming copy buffer size. Keeps peak import memory at a small constant regardless
/// of pack size — packs can be many GB, so the archive is never read into memory whole.
const COPY_BUF_SIZE: usize = 1 << 20; // 1 MiB

impl<R: VoicePackRepository> VoicePackLibrary<R> {
    /// Imports a local `.zip` chosen by the user into
    /// `library/local/voice-packs/<id>/<filename>` under the data dir. The source
    /// may live on another filesystem, so it is stream-copied (and hashed in the
    /// same pass). Re-importing identical content is rejected by checksum.
    #[tracing::instrument(skip(self), err)]
    pub async fn import_zip(&self, source: &Path) -> Result<VoicePack, VoicePackError> {
        let id = VoicePackId::new();
        let filename = file_name_or_default(source, "pack.zip");
        let rel_path = format!("library/local/voice-packs/{id}/{filename}");
        let target_zip = self.dir().join(&rel_path);
        let target_dir = target_zip
            .parent()
            .expect("target path has a parent")
            .to_path_buf();

        // The copy+hash of a multi-GB zip is pure blocking I/O; running it inline in
        // this async fn would starve the Tokio runtime's worker thread for the whole
        // transfer. Offload it so the runtime stays responsive to other commands.
        let source = source.to_path_buf();
        let (checksum, tmp_zip) = {
            let target_dir = target_dir.clone();
            tokio::task::spawn_blocking(move || copy_and_hash_into(&source, &target_dir))
                .await
                .expect("blocking copy task panicked")?
        };

        // This install's leaf folder is unique, so any failure can nuke it whole.
        let cleanup = || {
            let _ = fs::remove_dir_all(&target_dir);
        };

        match self.repo.find_by_checksum(&checksum).await {
            Ok(Some(_)) => {
                cleanup();
                return Err(VoicePackError::DuplicateByChecksum(checksum));
            }
            Ok(None) => {}
            Err(e) => {
                cleanup();
                return Err(e);
            }
        }

        let (manifest, zip_size_bytes) = {
            let tmp_zip = tmp_zip.clone();
            let target_zip = target_zip.clone();
            match tokio::task::spawn_blocking(move || finalize_import(&tmp_zip, &target_zip))
                .await
                .expect("blocking finalize task panicked")
            {
                Ok(v) => v,
                Err(e) => {
                    cleanup();
                    return Err(e);
                }
            }
        };

        let install_rel = install_rel_dir(&rel_path);
        let embeds = {
            let target_zip = target_zip.clone();
            let install_dir = target_dir.clone();
            let install_rel = install_rel.clone();
            match tokio::task::spawn_blocking(move || {
                extract_embeds(&target_zip, &install_dir, &install_rel)
            })
            .await
            .expect("blocking extract task panicked")
            {
                Ok(v) => v,
                Err(e) => {
                    cleanup();
                    return Err(e);
                }
            }
        };

        let pack = build_pack(id, manifest, zip_size_bytes, checksum, rel_path, embeds);
        build_caches_eagerly(&pack, &target_zip).await;
        if let Err(e) = self.repo.insert(&pack).await {
            cleanup();
            return Err(e);
        }

        tracing::info!(%id, zip_size_bytes, "imported voice pack");
        Ok(pack)
    }

    /// Imports an already-downloaded `.zip` that this process owns and that
    /// already lives on the data filesystem (a repository download streamed into
    /// its target folder). The file is **moved** to `dest_rel` (relative to the
    /// data dir) — no second full copy, no extra disk, and no re-hash (the caller
    /// passes the blake3 it computed while streaming). Each install is
    /// independent (no cross-repo dedup).
    #[tracing::instrument(skip(self), err)]
    pub async fn import_downloaded_zip(
        &self,
        source: &Path,
        dest_rel: &str,
        checksum: &str,
    ) -> Result<VoicePack, VoicePackError> {
        let target_zip = self.dir().join(dest_rel);
        let target_dir = target_zip
            .parent()
            .expect("target path has a parent")
            .to_path_buf();
        fs::create_dir_all(&target_dir).map_err(|e| io_error(&target_dir, e))?;

        let cleanup = || {
            let _ = fs::remove_file(source);
        };

        let manifest = match read_manifest(source) {
            Ok(m) => m,
            Err(e) => {
                cleanup();
                return Err(e);
            }
        };
        let zip_size_bytes = match fs::metadata(source) {
            Ok(meta) => meta.len(),
            Err(e) => {
                cleanup();
                return Err(io_error(source, e));
            }
        };
        // Same-filesystem rename: no second full copy, no extra disk.
        if let Err(e) = fs::rename(source, &target_zip) {
            cleanup();
            return Err(io_error(&target_zip, e));
        }

        let install_rel = install_rel_dir(dest_rel);
        let embeds = {
            let target_zip = target_zip.clone();
            let install_dir = target_dir.clone();
            let install_rel = install_rel.clone();
            match tokio::task::spawn_blocking(move || {
                extract_embeds(&target_zip, &install_dir, &install_rel)
            })
            .await
            .expect("blocking extract task panicked")
            {
                Ok(v) => v,
                Err(e) => {
                    let _ = fs::remove_dir_all(&target_dir);
                    return Err(e);
                }
            }
        };

        let id = VoicePackId::new();
        let pack = build_pack(
            id,
            manifest,
            zip_size_bytes,
            checksum.to_owned(),
            dest_rel.to_owned(),
            embeds,
        );
        build_caches_eagerly(&pack, &target_zip).await;
        if let Err(e) = self.repo.insert(&pack).await {
            let _ = fs::remove_dir_all(&target_dir);
            return Err(e);
        }

        tracing::info!(%id, zip_size_bytes, "imported downloaded voice pack");
        Ok(pack)
    }
}

/// Blocking: validates disk space, then streams `source` into a temp file inside
/// `target_dir`, hashing as it goes. Returns the checksum and the temp file path.
fn copy_and_hash_into(
    source: &Path,
    target_dir: &Path,
) -> Result<(String, std::path::PathBuf), VoicePackError> {
    let source_size = fs::metadata(source).map_err(|e| io_error(source, e))?.len();
    fs::create_dir_all(target_dir).map_err(|e| io_error(target_dir, e))?;

    let available = fs4::free_space(target_dir).unwrap_or(u64::MAX);
    if available < source_size {
        let _ = fs::remove_dir_all(target_dir);
        return Err(VoicePackError::InsufficientDiskSpace {
            required: source_size,
            available,
        });
    }

    let tmp_zip = target_dir.join("import.tmp");
    match stream_copy_and_hash(source, &tmp_zip) {
        Ok(checksum) => Ok((checksum, tmp_zip)),
        Err(e) => {
            let _ = fs::remove_dir_all(target_dir);
            Err(e)
        }
    }
}

/// Blocking: reads the manifest out of `tmp_zip` and moves it into place at
/// `target_zip`. Returns the parsed manifest and final file size.
fn finalize_import(
    tmp_zip: &Path,
    target_zip: &Path,
) -> Result<(VoicePackManifest, u64), VoicePackError> {
    let manifest = read_manifest(tmp_zip)?;
    let zip_size_bytes = fs::metadata(tmp_zip)
        .map_err(|e| io_error(tmp_zip, e))?
        .len();
    fs::rename(tmp_zip, target_zip).map_err(|e| io_error(target_zip, e))?;
    Ok((manifest, zip_size_bytes))
}

/// Build the on-disk caches session setup reads, so the first selection of a
/// freshly installed pack is instant: the subtitle-language list for every
/// pack, plus the matching sidecar for OCR-capable (preset-bearing) packs.
/// Failures are logged and never fail the import; both caches are rebuilt
/// lazily when missing.
async fn build_caches_eagerly(pack: &VoicePack, zip_path: &Path) {
    let id = pack.id;
    let with_sidecar = pack.preset.is_some();
    let zip_path = zip_path.to_path_buf();
    let task = tokio::task::spawn_blocking(move || {
        if with_sidecar {
            build_sidecar_eagerly(&zip_path);
        }
        if let Err(e) = crate::pack_languages(&zip_path) {
            tracing::warn!(
                error = %e,
                path = %zip_path.display(),
                "failed to eagerly cache voice pack languages"
            );
        }
    });
    if task.await.is_err() {
        tracing::warn!(%id, "eager voice pack cache build task panicked");
    }
}

/// Build the pack's rapidfuzz sidecar from `zip_path` and persist it via
/// `pack_index::sidecar_path_for_zip_language`. Called eagerly at import time
/// for OCR-capable (preset-bearing) packs so first session start is instant.
/// Only the default/fallback language sidecar is built eagerly; switching
/// languages later rebuilds the sidecar lazily. Failure is logged and
/// swallowed, never fails the import — the lazy path in `zip_voice_pack.rs`
/// rebuilds it on first session start if needed.
fn build_sidecar_eagerly(zip_path: &Path) {
    let index = match pack_index::SidecarIndex::build_from_zip(zip_path, None) {
        Ok(index) => index,
        Err(e) => {
            tracing::warn!(
                error = %e,
                path = %zip_path.display(),
                "failed to eagerly build voice pack index sidecar"
            );
            return;
        }
    };
    let sidecar_path = pack_index::sidecar_path_for_zip_language(zip_path, None);
    if let Err(e) = index.write(&sidecar_path) {
        tracing::warn!(
            error = %e,
            path = %sidecar_path.display(),
            "failed to persist eagerly built voice pack index sidecar"
        );
    }
}

pub(crate) fn io_error(path: &Path, source: std::io::Error) -> VoicePackError {
    VoicePackError::IoError {
        path: path.to_path_buf(),
        source,
    }
}

fn file_name_or_default(path: &Path, default: &str) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(default)
        .to_owned()
}

#[allow(clippy::too_many_arguments)]
fn build_pack(
    id: VoicePackId,
    manifest: VoicePackManifest,
    zip_size_bytes: u64,
    checksum: String,
    file_path: String,
    embeds: Embeds,
) -> VoicePack {
    VoicePack {
        id,
        manifest_id: manifest.id,
        name: manifest.name,
        version: manifest.version,
        author: manifest.author,
        tts_engine: manifest.tts_engine,
        zip_size_bytes,
        checksum,
        file_path,
        settings: embeds.settings,
        preset: embeds.preset,
        plugin: embeds.plugin,
        cover_path: embeds.cover_path,
        description: manifest.description,
        locale: manifest.locale,
        tts_voice: manifest.tts_voice,
        requirements: manifest.requirements,
        subtitle_language: None,
    }
}

/// Parent folder of a data-dir-relative pack path (`.../pack.zip` →
/// `.../`), used as the install folder for extracted embeds. Pack paths use
/// forward slashes.
fn install_rel_dir(file_rel_path: &str) -> String {
    match file_rel_path.rfind('/') {
        Some(idx) => file_rel_path[..idx].to_owned(),
        None => String::new(),
    }
}

/// Blocking: opens the finalized pack `.zip` and extracts its capability embeds.
/// The `preset.json` is parsed into a [`Preset`] (stored on the row, never
/// re-read from the zip); the root `plugin.dll` is written to
/// `<install_dir>/plugin.dll` and its arch sniffed; the optional `images/`
/// folder is extracted, with the first of [`COVER_CANDIDATES`] present
/// becoming the cover path; `settings.json` is parsed into
/// [`VoicePackSettings`]. A pack with neither a preset nor a plugin is
/// rejected.
fn extract_embeds(
    zip_path: &Path,
    install_dir_abs: &Path,
    install_rel: &str,
) -> Result<Embeds, VoicePackError> {
    let f = File::open(zip_path).map_err(|e| io_error(zip_path, e))?;
    let mut archive =
        zip::ZipArchive::new(f).map_err(|e| VoicePackError::InvalidZip(e.to_string()))?;

    let mut embeds = Embeds::default();

    // preset.json → Preset (kept in memory, persisted on the pack row).
    if let Ok(mut entry) = archive.by_name(PRESET_ENTRY) {
        let mut buf = String::new();
        entry
            .read_to_string(&mut buf)
            .map_err(|e| VoicePackError::InvalidPreset(e.to_string()))?;
        drop(entry);
        let preset: Preset =
            serde_json::from_str(&buf).map_err(|e| VoicePackError::InvalidPreset(e.to_string()))?;
        embeds.preset = Some(preset);
    }

    // plugin.dll (zip root) → extracted to disk + sniffed arch.
    if let Ok(mut entry) = archive.by_name(PLUGIN_ENTRY) {
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry
            .read_to_end(&mut bytes)
            .map_err(|e| VoicePackError::InvalidPlugin(e.to_string()))?;
        drop(entry);
        let arch = arch_from_pe(&bytes)
            .ok_or_else(|| VoicePackError::InvalidPlugin("not a recognized PE DLL".to_owned()))?;
        fs::create_dir_all(install_dir_abs).map_err(|e| io_error(install_dir_abs, e))?;
        let dll_abs = install_dir_abs.join(PLUGIN_ENTRY);
        fs::write(&dll_abs, &bytes).map_err(|e| io_error(&dll_abs, e))?;
        embeds.plugin = Some(EmbeddedPlugin {
            arch,
            dll_path: join_rel(install_rel, PLUGIN_ENTRY),
        });
    }

    // settings.json → VoicePackSettings (pack-authored overrides applied at
    // session start). Absent → None. Present-but-invalid → rejected install.
    if let Ok(mut entry) = archive.by_name(SETTINGS_ENTRY) {
        let mut buf = String::new();
        entry
            .read_to_string(&mut buf)
            .map_err(|e| VoicePackError::InvalidSettings(e.to_string()))?;
        drop(entry);
        let settings: VoicePackSettings = serde_json::from_str(&buf)
            .map_err(|e| VoicePackError::InvalidSettings(e.to_string()))?;
        settings
            .validate()
            .map_err(|e| VoicePackError::InvalidSettings(e.to_string()))?;
        embeds.settings = Some(settings);
    }

    // Optional images/ folder (cover.jpg + any extra art).
    let image_names: Vec<String> = (0..archive.len())
        .filter_map(|i| {
            archive
                .by_index(i)
                .ok()
                .and_then(|e| e.name().ok().map(|name| name.into_owned()))
        })
        .filter(|n| n.starts_with(IMAGES_DIR) && !n.ends_with('/'))
        .collect();
    for name in &image_names {
        let mut entry = archive
            .by_name(name)
            .map_err(|e| VoicePackError::InvalidZip(e.to_string()))?;
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry
            .read_to_end(&mut bytes)
            .map_err(|e| io_error(zip_path, e))?;
        drop(entry);
        // `name` is `images/<...>`; join under the install dir, guarding against
        // path traversal by rejecting parent components.
        if name.contains("..") {
            continue;
        }
        let rel = name.replace('/', std::path::MAIN_SEPARATOR_STR);
        let out = install_dir_abs.join(&rel);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
        }
        fs::write(&out, &bytes).map_err(|e| io_error(&out, e))?;
    }
    if let Some(cover) = COVER_CANDIDATES
        .iter()
        .find(|candidate| image_names.iter().any(|n| n == *candidate))
    {
        embeds.cover_path = Some(join_rel(install_rel, cover));
    }

    if embeds.preset.is_none() && embeds.plugin.is_none() {
        return Err(VoicePackError::MissingCapability);
    }
    Ok(embeds)
}

fn join_rel(base: &str, tail: &str) -> String {
    if base.is_empty() {
        tail.to_owned()
    } else {
        format!("{base}/{tail}")
    }
}

/// Copies `source` into `dest` in fixed-size chunks, returning the blake3 checksum of
/// the bytes. Peak memory is `COPY_BUF_SIZE`, independent of the file size.
fn stream_copy_and_hash(source: &Path, dest: &Path) -> Result<String, VoicePackError> {
    let mut reader = File::open(source).map_err(|e| VoicePackError::IoError {
        path: source.to_path_buf(),
        source: e,
    })?;
    let mut writer = File::create(dest).map_err(|e| VoicePackError::IoError {
        path: dest.to_path_buf(),
        source: e,
    })?;

    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; COPY_BUF_SIZE];

    loop {
        let read = reader.read(&mut buf).map_err(|e| VoicePackError::IoError {
            path: source.to_path_buf(),
            source: e,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
        writer
            .write_all(&buf[..read])
            .map_err(|e| VoicePackError::IoError {
                path: dest.to_path_buf(),
                source: e,
            })?;
    }

    writer.flush().map_err(|e| VoicePackError::IoError {
        path: dest.to_path_buf(),
        source: e,
    })?;

    Ok(hasher.finalize().to_hex().to_string())
}

fn read_manifest(zip_path: &Path) -> Result<VoicePackManifest, VoicePackError> {
    let f = fs::File::open(zip_path).map_err(|e| VoicePackError::IoError {
        path: zip_path.to_path_buf(),
        source: e,
    })?;
    let mut archive =
        zip::ZipArchive::new(f).map_err(|e| VoicePackError::InvalidZip(e.to_string()))?;
    let mut entry = archive
        .by_name(MANIFEST_ENTRY)
        .map_err(|_| VoicePackError::MissingManifest)?;
    let mut buf = String::new();
    entry
        .read_to_string(&mut buf)
        .map_err(|e| VoicePackError::InvalidManifest {
            field: MANIFEST_ENTRY,
            reason: e.to_string(),
        })?;
    let value: serde_json::Value =
        serde_json::from_str(&buf).map_err(|e| VoicePackError::InvalidManifest {
            field: "<root>",
            reason: e.to_string(),
        })?;
    VoicePackManifest::parse(value).map_err(|e| VoicePackError::InvalidManifest {
        field: e.field(),
        reason: e.to_string(),
    })
}
