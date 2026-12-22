//! "Moja Biblioteka" feed: the installed voice packs themselves.
//!
//! Built from `voice_packs`, not the catalog cache, so a pack stays listed
//! (and uninstallable) when its repository is disabled or its entry vanishes
//! upstream. The cached catalog entry, when one still exists, only adds the
//! advertised version, cover and publication date.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use gr_core::{
    CatalogItemView, CatalogSource, ContentType, LibraryQuery, ManifestRequirement, Name,
    RepositoryError, RepositoryId, TtsEngine, Version, VoicePackId,
};

use crate::catalog_read::{is_enabled, load_catalog, matches_filters, search_needle};
use crate::catalog_sort::sort_catalog;
use crate::install_state::{load_ledger, LedgerRow};
use crate::newest::{newest_keys, now_nanos};
use crate::sql_repository_store::{db_error, list_repositories, repo_to_db, SqlRepositoryStore};
use crate::sql_voice_pack_repository::TABLE as TABLE_VOICE_PACKS;

fn voice_packs_error(e: impl std::fmt::Display) -> RepositoryError {
    db_error(TABLE_VOICE_PACKS, e)
}

/// Display fields of an installed pack. Projects capability flags instead of
/// the embedded preset/plugin bodies a full `VoicePack` read carries.
#[derive(Debug, Deserialize)]
struct PackSummary {
    id: VoicePackId,
    name: Name,
    version: Version,
    author: String,
    tts_engine: TtsEngine,
    zip_size_bytes: u64,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    locale: Option<String>,
    #[serde(default)]
    tts_voice: Option<String>,
    #[serde(default)]
    requirements: Option<Vec<ManifestRequirement>>,
    #[serde(default)]
    cover_path: Option<String>,
    #[serde(default)]
    has_preset: Option<bool>,
    #[serde(default)]
    has_plugin: Option<bool>,
}

impl SqlRepositoryStore<'_> {
    /// Every installed voice pack — local imports and repository installs —
    /// filtered and sorted, with update state from the cached catalog entry
    /// it was installed from (whether or not that repository is enabled).
    pub async fn list_library(
        &self,
        query: &LibraryQuery,
    ) -> Result<Vec<CatalogItemView>, RepositoryError> {
        let content_type = ContentType::VoicePacks;
        // One short read transaction keeps the installed packs, ledger,
        // repositories and catalog from different refresh generations.
        let (packs, ledger, repositories, catalog) = self
            .db
            .run(move |connection| {
                let tx = connection.transaction()?;
                let packs = pack_summaries(&tx).map_err(repo_to_db)?;
                let ledger = load_ledger(&tx).map_err(repo_to_db)?;
                let repositories = list_repositories(&tx).map_err(repo_to_db)?;
                let catalog = load_catalog(&tx, content_type).map_err(repo_to_db)?;
                tx.commit()?;
                Ok((packs, ledger, repositories, catalog))
            })
            .await
            .map_err(voice_packs_error)?;

        // A pack installed under several ledger rows (pre-independent-install
        // data) is listed once, under its first row.
        let mut provenance: HashMap<VoicePackId, LedgerRow> = HashMap::new();
        for row in ledger {
            provenance.entry(row.voice_pack_id).or_insert(row);
        }

        // One read of `repositories` serves both the names and the disabled set.
        let disabled: HashSet<RepositoryId> = repositories
            .iter()
            .filter(|repo| !repo.enabled)
            .map(|repo| repo.id)
            .collect();
        let names: HashMap<RepositoryId, String> = repositories
            .into_iter()
            .map(|repo| (repo.id, repo.name))
            .collect();

        let newest = newest_keys(
            catalog.iter().filter(|item| is_enabled(item, &disabled)),
            now_nanos(),
        );
        let cached: HashMap<(RepositoryId, Uuid), &CatalogItemView> = catalog
            .iter()
            .filter_map(|item| Some(((item.repository_id?, item.entry_id?), item)))
            .collect();

        let needle = search_needle(query.search.as_deref());
        let mut items: Vec<CatalogItemView> = packs
            .into_iter()
            .map(|pack| {
                let row = provenance.get(&pack.id).copied();
                let mut item = local_item(content_type, pack);
                if let Some(row) = row {
                    item.source = CatalogSource::Repository;
                    item.repository_id = Some(row.repository_id);
                    item.entry_id = Some(row.entry_id);
                    item.repository_name = names.get(&row.repository_id).cloned();
                    if let Some(entry) = cached.get(&(row.repository_id, row.entry_id)) {
                        let installed = item.version.clone();
                        item.update_available = installed < entry.version;
                        item.version = entry.version.clone();
                        item.published_at = entry.published_at.clone();
                        item.cover_url = entry.cover_url.clone().or(item.cover_url);
                        item.is_new = newest.contains(&(row.repository_id, row.entry_id));
                    }
                }
                item
            })
            .filter(|item| matches_filters(item, needle.as_deref(), &query.repository_ids))
            .collect();

        sort_catalog(&mut items, query.sort, query.sort_dir);
        tracing::debug!(
            items = items.len(),
            from_repositories = items.iter().filter(|i| i.entry_id.is_some()).count(),
            "library feed listed"
        );
        Ok(items)
    }
}

/// Lean `voice_packs` projection: no embedded preset/plugin bodies.
fn pack_summaries(conn: &Connection) -> Result<Vec<PackSummary>, RepositoryError> {
    let mut statement = conn
        .prepare(
            "SELECT id, \
                    json_extract(doc, '$.name'), \
                    json_extract(doc, '$.version'), \
                    json_extract(doc, '$.author'), \
                    json_extract(doc, '$.tts_engine'), \
                    json_extract(doc, '$.zip_size_bytes'), \
                    json_extract(doc, '$.description'), \
                    json_extract(doc, '$.locale'), \
                    json_extract(doc, '$.tts_voice'), \
                    json_extract(doc, '$.requirements'), \
                    json_extract(doc, '$.cover_path'), \
                    CASE WHEN json_type(doc, '$.preset') IS NOT NULL \
                              AND json_type(doc, '$.preset') != 'null' \
                         THEN 1 ELSE 0 END, \
                    CASE WHEN json_type(doc, '$.plugin') IS NOT NULL \
                              AND json_type(doc, '$.plugin') != 'null' \
                         THEN 1 ELSE 0 END \
             FROM voice_packs ORDER BY id",
        )
        .map_err(voice_packs_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<String>>(9)?,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, i64>(11)?,
                row.get::<_, i64>(12)?,
            ))
        })
        .map_err(voice_packs_error)?;

    let mut out = Vec::new();
    for row in rows {
        let (
            id,
            name,
            version,
            author,
            tts_engine,
            zip_size_bytes,
            description,
            locale,
            tts_voice,
            requirements,
            cover_path,
            has_preset,
            has_plugin,
        ) = row.map_err(voice_packs_error)?;
        let requirements = match requirements {
            Some(raw) => serde_json::from_str::<Value>(&raw).map_err(voice_packs_error)?,
            None => Value::Null,
        };
        let projection = json!({
            "id": id,
            "name": name,
            "version": version,
            "author": author,
            "tts_engine": tts_engine,
            "zip_size_bytes": zip_size_bytes,
            "description": description,
            "locale": locale,
            "tts_voice": tts_voice,
            "requirements": requirements,
            "cover_path": cover_path,
            "has_preset": has_preset != 0,
            "has_plugin": has_plugin != 0,
        });
        out.push(serde_json::from_value::<PackSummary>(projection).map_err(voice_packs_error)?);
    }
    Ok(out)
}

/// An installed pack as a local item: no upstream, so `installed_version`
/// mirrors `version` and no update is ever available.
fn local_item(content_type: ContentType, pack: PackSummary) -> CatalogItemView {
    CatalogItemView {
        content_type,
        source: CatalogSource::Local,
        repository_id: None,
        repository_name: None,
        entry_id: None,
        voice_pack_id: Some(pack.id),
        name: pack.name,
        installed_version: Some(pack.version.clone()),
        version: pack.version,
        published_at: None,
        file_size_bytes: pack.zip_size_bytes,
        installed: true,
        update_available: false,
        is_new: false,
        description: pack.description,
        tts_engine: Some(pack.tts_engine),
        author: Some(pack.author),
        locale: pack.locale,
        tts_voice: pack.tts_voice,
        has_preset: pack.has_preset.unwrap_or(false),
        has_plugin: pack.has_plugin.unwrap_or(false),
        cover_url: pack.cover_path,
        requirements: pack.requirements.unwrap_or_default(),
    }
}
