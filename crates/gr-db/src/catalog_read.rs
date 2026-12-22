//! Read side of the `catalog` cache shared by both Library feeds.
//!
//! The cache mirrors each repository's index JSON and nothing else: install
//! and update state are derived per read from [`crate::install_state`].

use std::collections::HashSet;

use rusqlite::Connection;
use serde_json::{json, Value};

use gr_core::{CatalogItemView, ContentType, RepositoryError, RepositoryId};

use crate::repository_row::CatalogRow;
use crate::sql_repository_store::{db_error, TABLE_CATALOG, TABLE_REPOSITORIES};

fn catalog_error(e: impl std::fmt::Display) -> RepositoryError {
    db_error(TABLE_CATALOG, e)
}

pub(crate) fn content_type_label(ct: ContentType) -> &'static str {
    match ct {
        ContentType::VoicePacks => "voice_pack",
    }
}

fn field(body: &Value, name: &str) -> Value {
    body.get(name).cloned().unwrap_or(Value::Null)
}

/// Every cached entry of `content_type`, across all repositories (enabled or
/// not), as not-installed views. Legacy rows may still carry the old
/// `body.installed` / `voice_pack_id` mirror; it is not projected.
pub(crate) fn load_catalog(
    conn: &Connection,
    content_type: ContentType,
) -> Result<Vec<CatalogItemView>, RepositoryError> {
    let mut statement = conn
        .prepare(
            "SELECT id, doc FROM catalog \
             WHERE json_extract(doc, '$.content_type') = ?1 \
             ORDER BY id",
        )
        .map_err(catalog_error)?;
    let rows = statement
        .query_map([content_type_label(content_type)], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(catalog_error)?;

    let mut out = Vec::new();
    for row in rows {
        let (id, text) = row.map_err(catalog_error)?;
        let doc: Value = match serde_json::from_str(&text) {
            Ok(doc) => doc,
            Err(error) => {
                tracing::warn!(catalog_id = %id, %error, "skipping unreadable catalog row");
                continue;
            }
        };
        let Some(body) = doc.get("body") else {
            tracing::warn!(catalog_id = %id, "skipping catalog row without body");
            continue;
        };
        let projection = json!({
            "repository_id": doc.get("repository_id").cloned().unwrap_or(Value::Null),
            "repository_name": doc.get("repository_name").cloned().unwrap_or(Value::Null),
            "entry_id": doc.get("entry_id").cloned().unwrap_or(Value::Null),
            "name": field(body, "name"),
            "version": field(body, "version"),
            "published_at": field(body, "published_at"),
            "file_size_bytes": field(body, "file_size_bytes"),
            "description": field(body, "description"),
            "tts_engine": field(body, "tts_engine"),
            "author": field(body, "author"),
            "locale": field(body, "locale"),
            "tts_voice": field(body, "tts_voice"),
            "has_preset": field(body, "has_preset"),
            "has_plugin": field(body, "has_plugin"),
            "cover_url": field(body, "cover_url"),
            "requirements": field(body, "requirements"),
        });
        let view = serde_json::from_value::<CatalogRow>(projection)
            .map_err(|e| RepositoryError::Parse(format!("catalog row: {e}")))
            .and_then(|row| row.into_view(content_type));
        match view {
            Ok(view) => out.push(view),
            Err(error) => {
                tracing::warn!(%error, "skipping unreadable catalog row");
            }
        }
    }
    Ok(out)
}

/// Ids of repositories the user disabled; they drop out of Discover.
pub(crate) fn disabled_repository_ids(
    conn: &Connection,
) -> Result<HashSet<RepositoryId>, RepositoryError> {
    let mut statement = conn
        .prepare(
            "SELECT id FROM repositories \
             WHERE json_extract(doc, '$.enabled') = 0",
        )
        .map_err(|e| db_error(TABLE_REPOSITORIES, e))?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| db_error(TABLE_REPOSITORIES, e))?;
    let mut ids = HashSet::new();
    for row in rows {
        let id = row.map_err(|e| db_error(TABLE_REPOSITORIES, e))?;
        ids.insert(
            RepositoryId::parse(&id)
                .map_err(|e| RepositoryError::Parse(format!("invalid repository id: {e}")))?,
        );
    }
    Ok(ids)
}

/// Case-insensitive name match shared by both feeds; `None` matches all.
pub(crate) fn search_needle(search: Option<&str>) -> Option<String> {
    search
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
}

/// Whether `item` comes from a repository outside `disabled`. Local items
/// have no repository and never count.
pub(crate) fn is_enabled(item: &CatalogItemView, disabled: &HashSet<RepositoryId>) -> bool {
    item.repository_id.is_some_and(|id| !disabled.contains(&id))
}

/// The browse filters both feeds apply: name search, then the repository
/// filter (empty matches every item, local ones included).
pub(crate) fn matches_filters(
    item: &CatalogItemView,
    needle: Option<&str>,
    repository_ids: &[RepositoryId],
) -> bool {
    needle.is_none_or(|n| item.name.as_str().to_lowercase().contains(n))
        && (repository_ids.is_empty()
            || item
                .repository_id
                .is_some_and(|id| repository_ids.contains(&id)))
}
