//! Startup seed, adoption and historical-alias consolidation for the
//! backend-owned official repository.
//!
//! The official source is one logical repository, but a profile can contain
//! several rows that differ only in URL spelling (host case, explicit `:443`,
//! trailing slashes). The seed keeps one canonical row and folds every other
//! equivalent row into it:
//!
//! - the survivor keeps its id and timestamps;
//! - catalog entries and install-ledger rows are re-keyed to the survivor;
//! - installed `voice_packs` rows and their `file_path`s are never touched, so
//!   packs installed from an alias remain usable and uninstallable;
//! - an alias repository row is deleted only after its dependencies have been
//!   merged, so no catalog or ledger row points at a missing repository.
//!
//! When two ledger rows collide on the same `(survivor, entry)` key, the
//! survivor's row wins if its pack row still exists; otherwise the alias's row
//! is promoted. The pack row that loses the ledger remains in `voice_packs` and
//! appears as a local install, preserving its file and metadata.

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::Value;

use gr_core::{
    is_official_repository_url, Repository, OFFICIAL_REPOSITORY_NAME, OFFICIAL_REPOSITORY_URL,
};

use crate::error::DbError;
use crate::sqlite::document::{self, Collection};
use crate::util::now_rfc3339;

#[derive(Debug)]
struct OfficialRow {
    id: String,
    url: String,
    added_at: Option<String>,
    last_refreshed_at: Option<String>,
}

#[derive(Debug)]
struct OfficialState {
    name: Option<String>,
    url: Option<String>,
    enabled: Option<bool>,
    built_in: Option<bool>,
    last_refreshed_at: Option<String>,
}

/// Seeds one official repository, or adopts/consolidates every equivalent row.
///
/// Runs inside the same startup transaction as the settings defaults, which is
/// always after the legacy SurrealKV reset and schema bootstrap. That ordering
/// is load-bearing on a profile migrating from the legacy store: a seed written
/// before the reset would otherwise be discarded.
pub(crate) fn seed_official_repository(tx: &Transaction<'_>) -> Result<(), DbError> {
    let candidates = official_candidates(tx)?;
    if candidates.is_empty() {
        return insert_official_repository(tx);
    }

    let survivor = &candidates[survivor_index(&candidates)];
    let latest_refresh = candidates
        .iter()
        .filter_map(|row| row.last_refreshed_at.as_deref())
        .max();

    adopt_official_repository(tx, &survivor.id, latest_refresh)?;
    for row in candidates.iter().filter(|row| row.id != survivor.id) {
        consolidate_alias(tx, &survivor.id, &row.id)?;
    }
    Ok(())
}

fn official_candidates(tx: &Transaction<'_>) -> Result<Vec<OfficialRow>, DbError> {
    let mut statement = tx.prepare(
        "SELECT id, json_extract(doc, '$.url'), json_extract(doc, '$.added_at'), \
                json_extract(doc, '$.last_refreshed_at') \
         FROM repositories ORDER BY id",
    )?;
    let mapped = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;

    let mut candidates = Vec::new();
    for row in mapped {
        let (id, url, added_at, last_refreshed_at) = row?;
        let Some(url) = url else {
            continue;
        };
        if is_official_repository_url(&url) {
            candidates.push(OfficialRow {
                id,
                url,
                added_at,
                last_refreshed_at,
            });
        }
    }
    Ok(candidates)
}

/// Prefers an already canonical URL, then the earliest real `added_at`, then
/// the lowest id. That keeps a sole alias's id and makes repeated startups
/// converge on the same survivor.
fn survivor_index(rows: &[OfficialRow]) -> usize {
    rows.iter()
        .enumerate()
        .min_by_key(|(_, row)| {
            (
                row.url != OFFICIAL_REPOSITORY_URL,
                row.added_at.is_none(),
                row.added_at.clone().unwrap_or_default(),
                row.id.clone(),
            )
        })
        .map(|(index, _)| index)
        .unwrap_or(0)
}

fn adopt_official_repository(
    tx: &Transaction<'_>,
    id: &str,
    latest_refresh: Option<&str>,
) -> Result<(), DbError> {
    let state: OfficialState = tx.query_row(
        "SELECT json_extract(doc, '$.name'), json_extract(doc, '$.url'), \
                json_extract(doc, '$.enabled'), json_extract(doc, '$.built_in'), \
                json_extract(doc, '$.last_refreshed_at') \
         FROM repositories WHERE id = ?1",
        [id],
        |row| {
            Ok(OfficialState {
                name: row.get(0)?,
                url: row.get(1)?,
                enabled: row.get(2)?,
                built_in: row.get(3)?,
                last_refreshed_at: row.get(4)?,
            })
        },
    )?;

    // Keep the newest refresh timestamp found on any equivalent row.
    let desired_refresh = match (state.last_refreshed_at.as_deref(), latest_refresh) {
        (Some(current), Some(latest)) => Some(current.max(latest)),
        (Some(current), None) => Some(current),
        (None, Some(latest)) => Some(latest),
        (None, None) => None,
    };
    let refresh_is_current = match (state.last_refreshed_at.as_deref(), desired_refresh) {
        (None, None) => true,
        (Some(current), Some(desired)) => current == desired,
        _ => false,
    };

    if state.name.as_deref() == Some(OFFICIAL_REPOSITORY_NAME)
        && state.url.as_deref() == Some(OFFICIAL_REPOSITORY_URL)
        && state.enabled == Some(true)
        && state.built_in == Some(true)
        && refresh_is_current
    {
        return Ok(());
    }

    // Narrow JSON updates: no delete/reinsert, so the cached catalog and
    // install ledger (both keyed by this id) cannot be orphaned or cascaded
    // away.
    tx.execute(
        "UPDATE repositories \
         SET doc = json_set(doc, \
             '$.name', ?1, \
             '$.url', ?2, \
             '$.enabled', json('true'), \
             '$.built_in', json('true')) \
         WHERE id = ?3",
        params![OFFICIAL_REPOSITORY_NAME, OFFICIAL_REPOSITORY_URL, id],
    )?;
    if let Some(refresh) = desired_refresh {
        if state.last_refreshed_at.as_deref() != Some(refresh) {
            tx.execute(
                "UPDATE repositories \
                 SET doc = json_set(doc, '$.last_refreshed_at', ?1) \
                 WHERE id = ?2",
                params![refresh, id],
            )?;
        }
    }
    Ok(())
}

fn consolidate_alias(
    tx: &Transaction<'_>,
    survivor_id: &str,
    alias_id: &str,
) -> Result<(), DbError> {
    merge_install_ledger(tx, survivor_id, alias_id)?;
    merge_catalog(tx, survivor_id, alias_id)?;
    document::delete(tx, Collection::Repositories, alias_id)?;
    Ok(())
}

fn merge_install_ledger(
    tx: &Transaction<'_>,
    survivor_id: &str,
    alias_id: &str,
) -> Result<(), DbError> {
    for (old_id, doc) in rows_for_repository(tx, Collection::InstalledVoicePacks, alias_id)? {
        let Some(entry_id) = doc.get("entry_id").and_then(Value::as_str) else {
            // A malformed legacy ledger row cannot be addressed by the app;
            // leave it untouched rather than inventing a key for it.
            continue;
        };
        let new_id = format!("{survivor_id}:{entry_id}");
        match document::get(tx, Collection::InstalledVoicePacks, &new_id)? {
            None => move_ledger_row(tx, survivor_id, &new_id, &old_id)?,
            Some(target_doc) => {
                let target_usable = ledger_pack_exists(tx, &target_doc)?;
                let source_usable = ledger_pack_exists(tx, &doc)?;
                if !target_usable && source_usable {
                    // The survivor's ledger points at a deleted pack; promote
                    // the alias row so the installed pack stays linked.
                    document::delete(tx, Collection::InstalledVoicePacks, &new_id)?;
                    move_ledger_row(tx, survivor_id, &new_id, &old_id)?;
                } else {
                    // The survivor stays authoritative. The alias pack row, if
                    // any, remains a local install with its file untouched.
                    document::delete(tx, Collection::InstalledVoicePacks, &old_id)?;
                }
            }
        }
    }
    Ok(())
}

fn move_ledger_row(
    tx: &Transaction<'_>,
    survivor_id: &str,
    new_id: &str,
    old_id: &str,
) -> Result<(), DbError> {
    tx.execute(
        "UPDATE installed_voice_packs \
         SET id = ?1, doc = json_set(doc, '$.repository_id', ?2) \
         WHERE id = ?3",
        params![new_id, survivor_id, old_id],
    )?;
    Ok(())
}

fn ledger_pack_exists(conn: &Connection, doc: &Value) -> Result<bool, DbError> {
    let Some(pack_id) = doc.get("voice_pack_id").and_then(Value::as_str) else {
        return Ok(false);
    };
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM voice_packs WHERE id = ?1",
            [pack_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

fn merge_catalog(tx: &Transaction<'_>, survivor_id: &str, alias_id: &str) -> Result<(), DbError> {
    for (old_id, doc) in rows_for_repository(tx, Collection::Catalog, alias_id)? {
        let Some(entry_id) = doc.get("entry_id").and_then(Value::as_str) else {
            // An unaddressable cached row would otherwise remain visible as an
            // active catalog from a repository row that no longer exists.
            document::delete(tx, Collection::Catalog, &old_id)?;
            continue;
        };
        let new_id = format!("{survivor_id}:{entry_id}");
        if document::get(tx, Collection::Catalog, &new_id)?.is_some() {
            // The survivor already has this entry. Keep its cached body.
            document::delete(tx, Collection::Catalog, &old_id)?;
        } else {
            tx.execute(
                "UPDATE catalog \
                 SET id = ?1, doc = json_set(doc, \
                     '$.repository_id', ?2, \
                     '$.repository_name', ?3) \
                 WHERE id = ?4",
                params![new_id, survivor_id, OFFICIAL_REPOSITORY_NAME, old_id],
            )?;
        }
    }
    Ok(())
}

fn rows_for_repository(
    tx: &Transaction<'_>,
    collection: Collection,
    repository_id: &str,
) -> Result<Vec<(String, Value)>, DbError> {
    let sql = format!(
        "SELECT id, doc FROM {} \
         WHERE json_extract(doc, '$.repository_id') = ?1 ORDER BY id",
        collection.table()
    );
    let mut statement = tx.prepare(&sql)?;
    let mapped = statement.query_map([repository_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;

    let mut rows = Vec::new();
    for row in mapped {
        let (id, text) = row?;
        let doc = serde_json::from_str(&text).map_err(|error| DbError::CorruptDocument {
            collection: collection.name(),
            id: id.clone(),
            message: error.to_string(),
        })?;
        rows.push((id, doc));
    }
    Ok(rows)
}

fn insert_official_repository(tx: &Transaction<'_>) -> Result<(), DbError> {
    let repository = Repository::official(now_rfc3339());
    let mut doc = serde_json::to_value(&repository).map_err(json_error)?;
    let object = doc
        .as_object_mut()
        .ok_or_else(|| DbError::Serialize("official repository is not a JSON object".to_owned()))?;
    object.remove("id");
    document::insert(
        tx,
        Collection::Repositories,
        &repository.id.to_string(),
        &doc,
    )
}

fn json_error(error: serde_json::Error) -> DbError {
    DbError::Serialize(format!("seed JSON: {error}"))
}
