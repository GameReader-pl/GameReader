use gr_core::{CatalogItemView, SortDir, SortField};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

/// Source identity used to break ties, so equal names/dates order stably.
pub(crate) fn tie_key(item: &CatalogItemView) -> impl Ord {
    (
        item.repository_id.map(|id| id.to_string()),
        item.entry_id,
        item.voice_pack_id.map(|id| *id.as_uuid()),
    )
}

/// Parsed publication instant (Unix nanoseconds). `None` for missing or
/// unparsable RFC 3339 values, which sort last and never count as new.
pub(crate) fn published_timestamp(item: &CatalogItemView) -> Option<i128> {
    item.published_at
        .as_deref()
        .and_then(|value| OffsetDateTime::parse(value, &Rfc3339).ok())
        .map(|date| date.unix_timestamp_nanos())
}

pub(crate) fn sort_catalog(items: &mut [CatalogItemView], field: SortField, dir: SortDir) {
    match field {
        SortField::PublishedAt => items.sort_by_cached_key(|item| {
            let timestamp = published_timestamp(item);
            (
                timestamp.is_none(),
                timestamp.map(|value| match dir {
                    SortDir::Asc => value,
                    SortDir::Desc => -value,
                }),
                item.name.as_str().to_owned(),
                tie_key(item),
            )
        }),
        SortField::Title => items.sort_by(|a, b| {
            let name = a.name.as_str().cmp(b.name.as_str());
            let name = match dir {
                SortDir::Asc => name,
                SortDir::Desc => name.reverse(),
            };
            name.then_with(|| tie_key(a).cmp(&tie_key(b)))
        }),
    }
}
