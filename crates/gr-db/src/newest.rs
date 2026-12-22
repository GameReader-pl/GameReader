//! "Nowość" ranking: the newest repository publications across every enabled
//! repository, independent of the browse filters, so both Library tabs flag
//! the same packs.

use std::collections::HashSet;

use gr_core::{CatalogItemView, RepositoryId};
use uuid::Uuid;

use crate::catalog_sort::{published_timestamp, tie_key};

/// How many of the latest publications are flagged as new.
pub(crate) const NEWEST_COUNT: usize = 3;

/// `(repository_id, entry_id)` of the [`NEWEST_COUNT`] most recently published
/// entries in `items`. Missing, invalid and future (`> now_nanos`) dates never
/// qualify; equal dates fall back to name, then source identity, exactly like
/// the "Od najnowszych" sort.
pub(crate) fn newest_keys<'a>(
    items: impl IntoIterator<Item = &'a CatalogItemView>,
    now_nanos: i128,
) -> HashSet<(RepositoryId, Uuid)> {
    let mut candidates: Vec<_> = items
        .into_iter()
        .filter_map(|item| {
            let key = (item.repository_id?, item.entry_id?);
            let published = published_timestamp(item).filter(|ts| *ts <= now_nanos)?;
            Some(((-published, item.name.as_str(), tie_key(item)), key))
        })
        .collect();
    candidates.sort_by(|a, b| a.0.cmp(&b.0));
    candidates
        .into_iter()
        .take(NEWEST_COUNT)
        .map(|(_, key)| key)
        .collect()
}

/// The current time in the unit [`newest_keys`] compares against.
pub(crate) fn now_nanos() -> i128 {
    time::OffsetDateTime::now_utc().unix_timestamp_nanos()
}
