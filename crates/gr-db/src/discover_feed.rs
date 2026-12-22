//! Discover feed: the cached catalogs of enabled repositories.

use gr_core::{CatalogPage, CatalogQuery, RepositoryError};

use crate::catalog_read::{
    disabled_repository_ids, is_enabled, load_catalog, matches_filters, search_needle,
};
use crate::catalog_sort::sort_catalog;
use crate::install_state::InstallState;
use crate::newest::{newest_keys, now_nanos};
use crate::sql_repository_store::{db_error, repo_to_db, SqlRepositoryStore, TABLE_CATALOG};

impl SqlRepositoryStore<'_> {
    /// Lists what the enabled repositories' indexes advertise, with install,
    /// update and "Nowość" state derived at read time. Sorting runs in Rust:
    /// publication dates need parsed ordering, not lexicographic SQL order.
    pub async fn query_discover(
        &self,
        query: &CatalogQuery,
    ) -> Result<CatalogPage, RepositoryError> {
        let content_type = query.content_type;
        // One short read transaction keeps the repository set, catalog cache
        // and install ledger from different refresh generations.
        let (disabled, mut items, installs) = self
            .db
            .run(move |connection| {
                let tx = connection.transaction()?;
                let disabled = disabled_repository_ids(&tx).map_err(repo_to_db)?;
                let items = load_catalog(&tx, content_type).map_err(repo_to_db)?;
                let installs = InstallState::load(&tx).map_err(repo_to_db)?;
                tx.commit()?;
                Ok((disabled, items, installs))
            })
            .await
            .map_err(|e| db_error(TABLE_CATALOG, e))?;

        items.retain(|item| is_enabled(item, &disabled));

        // Ranked over the whole enabled catalog, before the browse filters.
        let newest = newest_keys(&items, now_nanos());
        let needle = search_needle(query.search.as_deref());
        items.retain(|item| matches_filters(item, needle.as_deref(), &query.repository_ids));

        for item in &mut items {
            let (Some(repository_id), Some(entry_id)) = (item.repository_id, item.entry_id) else {
                continue;
            };
            item.is_new = newest.contains(&(repository_id, entry_id));
            if let Some(installed) = installs.get(repository_id, entry_id) {
                item.installed = true;
                item.voice_pack_id = Some(installed.voice_pack_id);
                item.update_available = installed.version < item.version;
                item.installed_version = Some(installed.version.clone());
            }
        }

        sort_catalog(&mut items, query.sort, query.sort_dir);
        let total = items.len() as u32;
        let start = (query.offset as usize).min(items.len());
        let end = start.saturating_add(query.limit as usize).min(items.len());
        items.truncate(end);
        items.drain(..start);
        tracing::debug!(total, returned = items.len(), "discover feed queried");
        Ok(CatalogPage { items, total })
    }
}
