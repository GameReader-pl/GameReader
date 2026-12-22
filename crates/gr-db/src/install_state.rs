//! Install state derived at read time: the install ledger (which catalog entry
//! a pack came from) joined against the `voice_packs` rows that actually
//! exist. Nothing here is stored on the catalog cache, so a refresh can never
//! desync it.

use std::collections::HashMap;

use rusqlite::Connection;
use uuid::Uuid;

use gr_core::{RepositoryError, RepositoryId, Version, VoicePackId};

use crate::sql_repository_store::{db_error, TABLE_INSTALLED_VP};
use crate::sql_voice_pack_repository::TABLE as TABLE_VOICE_PACKS;

/// One install-ledger row: catalog entry `entry_id` of `repository_id` is
/// installed as the local pack `voice_pack_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LedgerRow {
    pub repository_id: RepositoryId,
    pub entry_id: Uuid,
    pub voice_pack_id: VoicePackId,
}

/// Every parsable install-ledger row, ordered by `(repository_id, entry_id)`
/// so callers that pick one row per pack do so deterministically.
pub(crate) fn load_ledger(conn: &Connection) -> Result<Vec<LedgerRow>, RepositoryError> {
    let mut statement = conn
        .prepare(
            "SELECT json_extract(doc, '$.repository_id'), \
                    json_extract(doc, '$.entry_id'), \
                    json_extract(doc, '$.voice_pack_id') \
             FROM installed_voice_packs",
        )
        .map_err(|e| db_error(TABLE_INSTALLED_VP, e))?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(|e| db_error(TABLE_INSTALLED_VP, e))?;
    let mut ledger: Vec<LedgerRow> = Vec::new();
    for row in rows {
        let (repository_id, entry_id, voice_pack_id) =
            row.map_err(|e| db_error(TABLE_INSTALLED_VP, e))?;
        let Some(row) = LedgerRow::parse(repository_id, entry_id, voice_pack_id) else {
            continue;
        };
        ledger.push(row);
    }
    ledger.sort_by_cached_key(|row| (row.repository_id.to_string(), row.entry_id));
    Ok(ledger)
}

impl LedgerRow {
    fn parse(
        repository_id: Option<String>,
        entry_id: Option<String>,
        voice_pack_id: Option<String>,
    ) -> Option<Self> {
        Some(Self {
            repository_id: RepositoryId::parse(repository_id.as_deref()?).ok()?,
            entry_id: Uuid::parse_str(entry_id.as_deref()?).ok()?,
            voice_pack_id: VoicePackId::from_uuid(Uuid::parse_str(voice_pack_id.as_deref()?).ok()?),
        })
    }
}

/// The installed pack behind a catalog entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstalledPack {
    pub voice_pack_id: VoicePackId,
    pub version: Version,
}

/// `(repository_id, entry_id) → installed pack`, built from ledger rows whose
/// pack row still exists. A ledger row pointing at a deleted pack (left by an
/// update that failed after removing the old version) counts as not installed.
#[derive(Debug, Default)]
pub(crate) struct InstallState {
    by_entry: HashMap<(RepositoryId, Uuid), InstalledPack>,
}

impl InstallState {
    pub(crate) fn load(conn: &Connection) -> Result<Self, RepositoryError> {
        let ledger = load_ledger(conn)?;
        if ledger.is_empty() {
            return Ok(Self::default());
        }
        let versions = installed_versions(conn)?;
        let mut orphans = 0usize;
        let by_entry = ledger
            .into_iter()
            .filter_map(|row| {
                let Some(version) = versions.get(&row.voice_pack_id) else {
                    orphans += 1;
                    return None;
                };
                Some((
                    (row.repository_id, row.entry_id),
                    InstalledPack {
                        voice_pack_id: row.voice_pack_id,
                        version: version.clone(),
                    },
                ))
            })
            .collect();
        if orphans > 0 {
            tracing::debug!(orphans, "install ledger rows point at missing packs");
        }
        Ok(Self { by_entry })
    }

    pub(crate) fn get(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
    ) -> Option<&InstalledPack> {
        self.by_entry.get(&(repository_id, entry_id))
    }
}

/// `voice_pack_id → version` of every installed pack, without the embedded
/// preset/plugin bodies a full `voice_packs` read would carry.
pub(crate) fn installed_versions(
    conn: &Connection,
) -> Result<HashMap<VoicePackId, Version>, RepositoryError> {
    let mut statement = conn
        .prepare("SELECT id, json_extract(doc, '$.version') FROM voice_packs")
        .map_err(|e| db_error(TABLE_VOICE_PACKS, e))?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .map_err(|e| db_error(TABLE_VOICE_PACKS, e))?;
    let mut versions = HashMap::new();
    for row in rows {
        let (id, version) = row.map_err(|e| db_error(TABLE_VOICE_PACKS, e))?;
        let Some(version) = version else {
            continue;
        };
        let Ok(id) = Uuid::parse_str(&id) else {
            continue;
        };
        let Ok(version) = Version::parse(&version) else {
            continue;
        };
        versions.insert(VoicePackId::from_uuid(id), version);
    }
    Ok(versions)
}
