use rusqlite::TransactionBehavior;

use gr_core::{PackIdentity, VoicePack, VoicePackError};

use crate::sql_voice_pack_repository::{classify_insert_error, db_error, SqlVoicePackRepository};
use crate::sqlite::{document, Collection};
use crate::util::now_rfc3339;

impl SqlVoicePackRepository<'_> {
    pub async fn insert(&self, pack: &VoicePack) -> Result<(), VoicePackError> {
        // The record id is authoritative outside the document. Embedded author
        // metadata is cached for catalog/detail queries; settings/reset and
        // session startup still read the installed ZIP.
        let mut doc =
            serde_json::to_value(pack).map_err(|e| db_error(format!("serde voice pack: {e}")))?;
        if let Some(object) = doc.as_object_mut() {
            object.remove("id");
            // `VoicePack`'s frontend serializer clamps this field to u32 for
            // JS safe-integer compatibility. The storage document must keep
            // the original byte size so multi-GB packs survive a reopen.
            object.insert(
                "zip_size_bytes".to_owned(),
                serde_json::json!(pack.zip_size_bytes),
            );
            object.insert("installed_at".to_owned(), serde_json::json!(now_rfc3339()));
        } else {
            return Err(db_error("voice pack did not serialize as a JSON object"));
        }

        let id = pack.id;
        let checksum = pack.checksum.clone();
        let identity = PackIdentity::from_pack(pack.manifest_id, pack.id);
        let result = self
            .db
            .run(move |connection| {
                let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
                document::insert(&tx, Collection::VoicePacks, &id.to_string(), &doc)?;
                // Older app versions left overrides behind after uninstall. A
                // fresh install must not revive them. A failure above drops the
                // transaction without committing, so existing overrides stay.
                document::delete(&tx, Collection::PackOverrides, &identity.to_string())?;
                tx.commit()?;
                Ok(())
            })
            .await;
        result.map_err(|error| classify_insert_error(error, &checksum))
    }
}
