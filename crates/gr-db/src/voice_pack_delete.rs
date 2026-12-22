use rusqlite::TransactionBehavior;

use gr_core::{PackIdentity, VoicePackError, VoicePackId};

use crate::sql_voice_pack_repository::{db_error, decode_pack, SqlVoicePackRepository};
use crate::sqlite::{document, Collection};

impl SqlVoicePackRepository<'_> {
    pub async fn delete(&self, id: VoicePackId) -> Result<bool, VoicePackError> {
        let id_string = id.to_string();
        self.db
            .run(move |connection| {
                let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let Some(doc) = document::get(&tx, Collection::VoicePacks, &id_string)? else {
                    tx.commit()?;
                    return Ok(false);
                };
                let pack = decode_pack(&id_string, doc)
                    .map_err(|error| crate::error::DbError::Serialize(error.to_string()))?;
                let identity = PackIdentity::from_pack(pack.manifest_id, pack.id);
                document::delete(&tx, Collection::VoicePacks, &id_string)?;
                document::delete(&tx, Collection::PackOverrides, &identity.to_string())?;
                // The ledger only records where an existing pack came from; a
                // row outliving its pack would point the catalog at nothing.
                tx.execute(
                    "DELETE FROM installed_voice_packs \
                     WHERE json_extract(doc, '$.voice_pack_id') = ?1",
                    [id_string.as_str()],
                )?;
                tx.commit()?;
                Ok(true)
            })
            .await
            .map_err(db_error)
    }
}
