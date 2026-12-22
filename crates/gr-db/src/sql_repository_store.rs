use async_trait::async_trait;
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use uuid::Uuid;

use gr_core::{
    is_official_repository_url, CatalogItemView, CatalogPage, CatalogQuery, ContentType,
    LibraryQuery, Repository, RepositoryCatalog, RepositoryError, RepositoryId,
    RepositoryStore as RepositoryStoreTrait, VoicePackEntry, VoicePackId,
};

use crate::catalog_read::content_type_label;
use crate::error::DbError;
use crate::sqlite::{document, Collection, SqlDatabase};

pub(crate) const TABLE_REPOSITORIES: &str = "repositories";
pub(crate) const TABLE_CATALOG: &str = "catalog";
pub(crate) const TABLE_INSTALLED_VP: &str = "installed_voice_packs";

pub(crate) fn repo_serde_error(e: impl std::fmt::Display) -> RepositoryError {
    RepositoryError::Parse(format!("stored row deser: {e}"))
}

pub(crate) fn db_error(table: &'static str, e: impl std::fmt::Display) -> RepositoryError {
    RepositoryError::Database {
        table,
        message: e.to_string(),
    }
}

fn db_error_any(e: impl std::fmt::Display) -> RepositoryError {
    db_error(TABLE_REPOSITORIES, e)
}

fn classify_url_error(error: DbError, url: &str) -> RepositoryError {
    match &error {
        DbError::UniqueConstraint { message, .. } if message.contains("idx_repositories_url") => {
            RepositoryError::DuplicateUrl(url.to_owned())
        }
        _ => db_error_any(error),
    }
}

pub(crate) fn decode_repository(id: &str, doc: Value) -> Result<Repository, RepositoryError> {
    let mut doc = doc;
    let Some(object) = doc.as_object_mut() else {
        return Err(repo_serde_error("stored repository is not a JSON object"));
    };
    object.insert("id".to_owned(), Value::String(id.to_owned()));
    match object.get("enabled") {
        None | Some(Value::Null) => {
            object.insert("enabled".to_owned(), Value::Bool(true));
        }
        _ => {}
    }
    match object.get("built_in") {
        None | Some(Value::Null) => {
            object.insert("built_in".to_owned(), Value::Bool(false));
        }
        _ => {}
    }
    serde_json::from_value(doc).map_err(repo_serde_error)
}

/// Reads every repository row in one query. Shared by the adapter and the
/// feed snapshots so both use the same ordering and `enabled` defaulting.
pub(crate) fn list_repositories(
    conn: &rusqlite::Connection,
) -> Result<Vec<Repository>, RepositoryError> {
    let mut statement = conn
        .prepare(
            "SELECT id, doc FROM repositories \
             ORDER BY json_extract(doc, '$.added_at'), id",
        )
        .map_err(|e| db_error(TABLE_REPOSITORIES, e))?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| db_error(TABLE_REPOSITORIES, e))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, text) = row.map_err(|e| db_error(TABLE_REPOSITORIES, e))?;
        let doc: Value = serde_json::from_str(&text).map_err(repo_serde_error)?;
        out.push(decode_repository(&id, doc)?);
    }
    Ok(out)
}

pub(crate) fn repo_to_db(error: RepositoryError) -> DbError {
    DbError::Serialize(error.to_string())
}

fn repository_doc(repository: &Repository) -> Result<Value, RepositoryError> {
    let mut doc = serde_json::to_value(repository).map_err(repo_serde_error)?;
    if let Some(object) = doc.as_object_mut() {
        object.remove("id");
    } else {
        return Err(repo_serde_error(
            "repository did not serialize as a JSON object",
        ));
    }
    Ok(doc)
}

#[derive(Debug)]
pub struct SqlRepositoryStore<'a> {
    pub(crate) db: &'a SqlDatabase,
}

/// Reads the built-in flag without decoding the whole repository row. Used by
/// the protected mutation guards, which must not fail on unrelated fields of a
/// legacy row.
fn is_built_in_in_tx(conn: &rusqlite::Connection, id: &str) -> Result<bool, DbError> {
    let built_in: Option<Option<bool>> = conn
        .query_row(
            "SELECT json_extract(doc, '$.built_in') FROM repositories WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(built_in.flatten().unwrap_or(false))
}

impl SqlRepositoryStore<'_> {
    pub async fn list(&self) -> Result<Vec<Repository>, RepositoryError> {
        self.db
            .run(|connection| list_repositories(connection).map_err(repo_to_db))
            .await
            .map_err(db_error_any)
    }

    pub async fn get(&self, id: RepositoryId) -> Result<Option<Repository>, RepositoryError> {
        let doc = self
            .db
            .get_document(Collection::Repositories, &id.to_string())
            .await
            .map_err(db_error_any)?;
        doc.map(|doc| decode_repository(&id.to_string(), doc))
            .transpose()
    }

    pub async fn add(&self, repository: &Repository) -> Result<(), RepositoryError> {
        // The unique URL index only catches byte-identical URLs. The official
        // source has several equivalent root spellings (host case, explicit
        // :443, trailing slashes), so reject those here before they become a
        // second, removable repository row.
        if is_official_repository_url(repository.url.as_str()) {
            return Err(RepositoryError::DuplicateUrl(
                repository.url.as_str().to_owned(),
            ));
        }
        let doc = repository_doc(repository)?;
        self.db
            .insert_document(Collection::Repositories, &repository.id.to_string(), &doc)
            .await
            .map_err(|error| classify_url_error(error, repository.url.as_str()))
    }

    pub async fn remove(&self, id: RepositoryId) -> Result<bool, RepositoryError> {
        let id = id.to_string();
        self.db
            .run(move |connection| {
                // App-level cascade: the built-in guard, the voice-pack install
                // ledger, the catalog cache and the repository row all run
                // inside the same immediate transaction. A guard read in a
                // separate operation could race a mutation and cascade a
                // protected row away.
                let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                if is_built_in_in_tx(&tx, &id)? {
                    return Ok(Err(RepositoryError::ProtectedBuiltIn));
                }
                tx.execute(
                    "DELETE FROM installed_voice_packs \
                     WHERE json_extract(doc, '$.repository_id') = ?1",
                    [id.as_str()],
                )?;
                tx.execute(
                    "DELETE FROM catalog WHERE json_extract(doc, '$.repository_id') = ?1",
                    [id.as_str()],
                )?;
                let existed = document::delete(&tx, Collection::Repositories, &id)?;
                tx.commit()?;
                Ok(Ok(existed))
            })
            .await
            .map_err(db_error_any)?
    }

    pub async fn set_enabled(
        &self,
        id: RepositoryId,
        enabled: bool,
    ) -> Result<bool, RepositoryError> {
        let id = id.to_string();
        let value = if enabled { "true" } else { "false" };
        self.db
            .run(move |connection| {
                // The built-in read and the update share one immediate
                // transaction, so a disable can never slip between them.
                let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                if !enabled && is_built_in_in_tx(&tx, &id)? {
                    return Ok(Err(RepositoryError::ProtectedBuiltIn));
                }
                let changed = tx.execute(
                    "UPDATE repositories \
                     SET doc = json_set(doc, '$.enabled', json(?1)) \
                     WHERE id = ?2",
                    params![value, id],
                )?;
                tx.commit()?;
                Ok(Ok(changed > 0))
            })
            .await
            .map_err(db_error_any)?
    }

    pub async fn replace_catalog(
        &self,
        repository_id: RepositoryId,
        catalog: &RepositoryCatalog,
    ) -> Result<(), RepositoryError> {
        let rid = repository_id.to_string();
        let entries: Vec<(String, Value)> = catalog
            .voice_packs
            .iter()
            .map(|entry| {
                let entry_id = entry.meta.id.to_string();
                let body = serde_json::to_value(entry).map_err(repo_serde_error)?;
                Ok((entry_id, body))
            })
            .collect::<Result<_, RepositoryError>>()?;
        self.db
            .run(move |connection| {
                let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let repo_name: Option<String> = tx
                    .query_row(
                        "SELECT json_extract(doc, '$.name') FROM repositories WHERE id = ?1",
                        [rid.as_str()],
                        |row| row.get(0),
                    )
                    .optional()?
                    .flatten();
                let repo_name = repo_name.unwrap_or_default();
                tx.execute(
                    "DELETE FROM catalog WHERE json_extract(doc, '$.repository_id') = ?1",
                    [rid.as_str()],
                )?;
                for (entry_id, body) in entries {
                    let id = format!("{rid}:{entry_id}");
                    let doc = json!({
                        "repository_id": rid,
                        "content_type": content_type_label(ContentType::VoicePacks),
                        "entry_id": entry_id,
                        "repository_name": repo_name,
                        "body": body,
                    });
                    document::insert(&tx, Collection::Catalog, &id, &doc)?;
                }
                tx.commit()?;
                Ok(())
            })
            .await
            .map_err(|error| db_error(TABLE_CATALOG, error))
    }

    pub async fn set_last_refreshed(
        &self,
        repository_id: RepositoryId,
        timestamp: &str,
    ) -> Result<(), RepositoryError> {
        let id = repository_id.to_string();
        let timestamp = timestamp.to_owned();
        self.db
            .run(move |connection| {
                connection.execute(
                    "UPDATE repositories \
                     SET doc = json_set(doc, '$.last_refreshed_at', ?1) \
                     WHERE id = ?2",
                    params![timestamp, id],
                )?;
                Ok(())
            })
            .await
            .map_err(db_error_any)
    }

    pub async fn voice_pack_entry(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
    ) -> Result<Option<VoicePackEntry>, RepositoryError> {
        let rid = repository_id.to_string();
        let eid = entry_id.to_string();
        let row: Option<String> = self
            .db
            .run(move |connection| {
                Ok(connection
                    .query_row(
                        "SELECT json_extract(doc, '$.body') FROM catalog \
                         WHERE json_extract(doc, '$.repository_id') = ?1 \
                           AND json_extract(doc, '$.content_type') = 'voice_pack' \
                           AND json_extract(doc, '$.entry_id') = ?2 \
                         LIMIT 1",
                        params![rid, eid],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .await
            .map_err(db_error_any)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let body: Value = serde_json::from_str(&row).map_err(repo_serde_error)?;
        serde_json::from_value(body)
            .map(Some)
            .map_err(repo_serde_error)
    }

    pub async fn record_voice_pack_install(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
        voice_pack_id: VoicePackId,
        installed_at: &str,
    ) -> Result<(), RepositoryError> {
        let key = format!("{rid}:{eid}", rid = repository_id, eid = entry_id);
        let doc = json!({
            "repository_id": repository_id.to_string(),
            "entry_id": entry_id.to_string(),
            "voice_pack_id": voice_pack_id.to_string(),
            "installed_at": installed_at,
        });
        self.db
            .upsert_document(Collection::InstalledVoicePacks, &key, &doc)
            .await
            .map_err(|error| db_error(TABLE_INSTALLED_VP, error))
    }

    pub async fn voice_pack_install(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
    ) -> Result<Option<VoicePackId>, RepositoryError> {
        let key = format!("{rid}:{eid}", rid = repository_id, eid = entry_id);
        let value: Option<String> = self
            .db
            .run(move |connection| {
                Ok(connection
                    .query_row(
                        "SELECT json_extract(doc, '$.voice_pack_id') \
                         FROM installed_voice_packs WHERE id = ?1",
                        [key.as_str()],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .await
            .map_err(db_error_any)?;
        match value {
            Some(raw) => Uuid::parse_str(&raw)
                .map(VoicePackId::from_uuid)
                .map(Some)
                .map_err(|e| RepositoryError::Parse(format!("invalid voice_pack_id: {e}"))),
            None => Ok(None),
        }
    }

    pub async fn remove_voice_pack_install(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
    ) -> Result<bool, RepositoryError> {
        let key = format!("{rid}:{eid}", rid = repository_id, eid = entry_id);
        self.db
            .delete_document(Collection::InstalledVoicePacks, &key)
            .await
            .map_err(|error| db_error(TABLE_INSTALLED_VP, error))
    }

    pub async fn count_installs_for_pack(
        &self,
        voice_pack_id: VoicePackId,
    ) -> Result<u32, RepositoryError> {
        let voice_pack_id = voice_pack_id.to_string();
        self.db
            .run(move |connection| {
                let count: i64 = connection.query_row(
                    "SELECT count(*) FROM installed_voice_packs \
                     WHERE json_extract(doc, '$.voice_pack_id') = ?1",
                    [voice_pack_id],
                    |row| row.get(0),
                )?;
                u32::try_from(count).map_err(|_| {
                    DbError::Schema("installed_voice_packs returned a negative count".to_owned())
                })
            })
            .await
            .map_err(db_error_any)
    }
}

#[async_trait]
impl RepositoryStoreTrait for SqlRepositoryStore<'_> {
    async fn list(&self) -> Result<Vec<Repository>, RepositoryError> {
        SqlRepositoryStore::list(self).await
    }
    async fn get(&self, id: RepositoryId) -> Result<Option<Repository>, RepositoryError> {
        SqlRepositoryStore::get(self, id).await
    }
    async fn add(&self, repository: &Repository) -> Result<(), RepositoryError> {
        SqlRepositoryStore::add(self, repository).await
    }
    async fn remove(&self, id: RepositoryId) -> Result<bool, RepositoryError> {
        SqlRepositoryStore::remove(self, id).await
    }
    async fn set_enabled(&self, id: RepositoryId, enabled: bool) -> Result<bool, RepositoryError> {
        SqlRepositoryStore::set_enabled(self, id, enabled).await
    }
    async fn replace_catalog(
        &self,
        repository_id: RepositoryId,
        catalog: &RepositoryCatalog,
    ) -> Result<(), RepositoryError> {
        SqlRepositoryStore::replace_catalog(self, repository_id, catalog).await
    }
    async fn set_last_refreshed(
        &self,
        repository_id: RepositoryId,
        timestamp: &str,
    ) -> Result<(), RepositoryError> {
        SqlRepositoryStore::set_last_refreshed(self, repository_id, timestamp).await
    }
    async fn query_discover(&self, query: &CatalogQuery) -> Result<CatalogPage, RepositoryError> {
        SqlRepositoryStore::query_discover(self, query).await
    }
    async fn list_library(
        &self,
        query: &LibraryQuery,
    ) -> Result<Vec<CatalogItemView>, RepositoryError> {
        SqlRepositoryStore::list_library(self, query).await
    }
    async fn voice_pack_entry(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
    ) -> Result<Option<VoicePackEntry>, RepositoryError> {
        SqlRepositoryStore::voice_pack_entry(self, repository_id, entry_id).await
    }
    async fn record_voice_pack_install(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
        voice_pack_id: VoicePackId,
        installed_at: &str,
    ) -> Result<(), RepositoryError> {
        SqlRepositoryStore::record_voice_pack_install(
            self,
            repository_id,
            entry_id,
            voice_pack_id,
            installed_at,
        )
        .await
    }
    async fn voice_pack_install(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
    ) -> Result<Option<VoicePackId>, RepositoryError> {
        SqlRepositoryStore::voice_pack_install(self, repository_id, entry_id).await
    }
    async fn remove_voice_pack_install(
        &self,
        repository_id: RepositoryId,
        entry_id: Uuid,
    ) -> Result<bool, RepositoryError> {
        SqlRepositoryStore::remove_voice_pack_install(self, repository_id, entry_id).await
    }
    async fn count_installs_for_pack(
        &self,
        voice_pack_id: VoicePackId,
    ) -> Result<u32, RepositoryError> {
        SqlRepositoryStore::count_installs_for_pack(self, voice_pack_id).await
    }
}
