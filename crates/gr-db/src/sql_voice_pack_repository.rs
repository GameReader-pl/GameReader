use async_trait::async_trait;
use serde_json::Value;

use gr_core::VoicePackRepository as VoicePackRepositoryTrait;
use gr_core::{VoicePack, VoicePackError, VoicePackId};

use crate::error::DbError;
use crate::sqlite::{Collection, SqlDatabase, StoredDocument};

pub(crate) const TABLE: &str = "voice_packs";

pub(crate) fn db_error(e: impl std::fmt::Display) -> VoicePackError {
    VoicePackError::Database {
        table: TABLE,
        message: e.to_string(),
    }
}

pub(crate) fn decode_pack(id: &str, doc: Value) -> Result<VoicePack, VoicePackError> {
    let stored_size = doc.get("zip_size_bytes").and_then(Value::as_u64);
    let mut doc = doc;
    let Some(object) = doc.as_object_mut() else {
        return Err(db_error("stored voice-pack document is not a JSON object"));
    };
    // The record key outside the document is authoritative.
    object.insert("id".to_owned(), Value::String(id.to_owned()));
    let mut pack: VoicePack =
        serde_json::from_value(doc).map_err(|e| db_error(format!("serde: {e}")))?;
    // The domain deserializer clamps to u32 for the TS boundary. Restore the
    // persisted u64 so reads and file reopen keep the real archive size.
    if let Some(size) = stored_size {
        pack.zip_size_bytes = size;
    }
    Ok(pack)
}

pub(crate) fn decode_pack_row(row: StoredDocument) -> Result<VoicePack, VoicePackError> {
    decode_pack(&row.id, row.doc)
}

pub(crate) fn classify_insert_error(error: DbError, checksum: &str) -> VoicePackError {
    match &error {
        DbError::UniqueConstraint { message, .. }
            if message.contains("idx_voice_packs_checksum") =>
        {
            VoicePackError::DuplicateByChecksum(checksum.to_owned())
        }
        _ => db_error(error),
    }
}

#[derive(Debug)]
pub struct SqlVoicePackRepository<'a> {
    pub(crate) db: &'a SqlDatabase,
}

impl SqlVoicePackRepository<'_> {
    pub async fn list(&self) -> Result<Vec<VoicePack>, VoicePackError> {
        let mut rows = self
            .db
            .list_documents(Collection::VoicePacks)
            .await
            .map_err(db_error)?;
        // The fixed UTC timestamp is lexically sortable. Keep the existing ID
        // order for ties and put legacy rows without a timestamp last.
        rows.sort_by(|a, b| {
            let a_time = a.doc.get("installed_at").and_then(Value::as_str);
            let b_time = b.doc.get("installed_at").and_then(Value::as_str);
            b_time.cmp(&a_time)
        });
        rows.into_iter().map(decode_pack_row).collect()
    }

    pub async fn find_by_id(&self, id: VoicePackId) -> Result<Option<VoicePack>, VoicePackError> {
        let doc = self
            .db
            .get_document(Collection::VoicePacks, &id.to_string())
            .await
            .map_err(db_error)?;
        doc.map(|doc| decode_pack(&id.to_string(), doc)).transpose()
    }

    pub async fn find_by_checksum(
        &self,
        checksum: &str,
    ) -> Result<Option<VoicePack>, VoicePackError> {
        let checksum = checksum.to_owned();
        let id: Option<String> = self
            .db
            .run(move |connection| {
                let mut statement = connection.prepare(
                    "SELECT id FROM voice_packs \
                     WHERE json_extract(doc, '$.checksum') = ?1 \
                     ORDER BY id LIMIT 1",
                )?;
                let mut rows = statement.query([checksum.as_str()])?;
                Ok(rows
                    .next()?
                    .map(|row| row.get::<_, String>(0))
                    .transpose()?)
            })
            .await
            .map_err(db_error)?;
        let Some(id) = id else {
            return Ok(None);
        };
        let doc = self
            .db
            .get_document(Collection::VoicePacks, &id)
            .await
            .map_err(db_error)?;
        doc.map(|doc| decode_pack(&id, doc)).transpose()
    }
}

#[async_trait]
impl VoicePackRepositoryTrait for SqlVoicePackRepository<'_> {
    async fn list(&self) -> Result<Vec<VoicePack>, VoicePackError> {
        SqlVoicePackRepository::list(self).await
    }

    async fn find_by_id(&self, id: VoicePackId) -> Result<Option<VoicePack>, VoicePackError> {
        SqlVoicePackRepository::find_by_id(self, id).await
    }

    async fn find_by_checksum(&self, checksum: &str) -> Result<Option<VoicePack>, VoicePackError> {
        SqlVoicePackRepository::find_by_checksum(self, checksum).await
    }

    async fn insert(&self, pack: &VoicePack) -> Result<(), VoicePackError> {
        SqlVoicePackRepository::insert(self, pack).await
    }

    async fn delete(&self, id: VoicePackId) -> Result<bool, VoicePackError> {
        SqlVoicePackRepository::delete(self, id).await
    }
}
