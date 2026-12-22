//! Length index for [`SubtitlesFile`](super::SubtitlesFile)'s whole-text
//! scan: entries ordered by normalized char length so the scan can visit only
//! the band of lengths that can still reach its similarity threshold.

/// Builds the length index from character counts: entry
/// indices sorted by normalized char length (a counting sort, so ties keep
/// index order), plus the start position of each length.
pub(super) fn length_index(lengths: &[usize]) -> (Box<[u32]>, Box<[u32]>) {
    let longest = lengths.iter().copied().max().unwrap_or(0);
    // `starts[len]` counts entries shorter than `len`; `starts[longest + 1]`
    // is the total.
    let mut starts = vec![0u32; longest + 2];
    for &len in lengths {
        starts[len + 1] += 1;
    }
    for len in 1..starts.len() {
        starts[len] += starts[len - 1];
    }
    let mut next = starts.clone();
    let mut by_length = vec![0u32; lengths.len()];
    for (index, &len) in lengths.iter().enumerate() {
        by_length[next[len] as usize] =
            u32::try_from(index).expect("subtitle entry index overflow");
        next[len] += 1;
    }
    (by_length.into_boxed_slice(), starts.into_boxed_slice())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::length_index;
    use crate::SubtitlesFile;

    #[test]
    fn orders_by_length_then_index_with_per_length_starts() {
        // Entry lengths 3, 1, 3, 0, 2.
        let (by_length, starts) = length_index(&[3, 1, 3, 0, 2]);
        assert_eq!(&*by_length, &[3, 1, 4, 0, 2]);
        // starts[len] = entries shorter than len; the last slot is the total.
        assert_eq!(&*starts, &[0, 1, 2, 3, 5]);
    }

    #[test]
    fn an_empty_pack_has_an_empty_index() {
        let (by_length, starts) = length_index(&[]);
        assert!(by_length.is_empty());
        assert_eq!(&*starts, &[0, 0]);
    }

    /// The band must keep every entry the old full scan could match,
    /// including those at the exact edge of the length bound.
    #[test]
    fn fuzzy_scan_still_finds_entries_at_the_edges_of_the_length_band() {
        // One letter per word is all a misreading may lose or gain, so four
        // short words give the widest length gap a match can have: 19 chars
        // against 15 and 23.
        let pack = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "far_short", "text": "abcd efg" },
                { "id": "short_edge", "text": "abc efg ijk mno" },
                { "id": "far_long", "text": "abcd efgh ijkl mnop qrst uvwx yzab" },
            ]
        }))
        .expect("valid pack");
        let (score, entry) = pack
            .find_by_text_fuzzy_with_score("abcd efgh ijkl mnop", 0.85)
            .expect("15 of 19 chars in order is 0.882");
        assert_eq!(entry.id.as_str(), "short_edge");
        assert!(score >= 0.85);

        let pack = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "long_edge", "text": "abcdx efghx ijklx mnopx" },
            ]
        }))
        .expect("valid pack");
        assert_eq!(
            pack.find_by_text_fuzzy_with_score("abcd efgh ijkl mnop", 0.85)
                .map(|(_, entry)| entry.id.as_str()),
            Some("long_edge"),
            "an entry a few chars longer than the needle is inside the band"
        );
    }

    #[test]
    fn ties_still_resolve_to_the_lowest_index() {
        let pack = SubtitlesFile::parse(json!({
            "entries": [
                { "id": "longer_first", "text": "Gdzie go znajdziesz" },
                { "id": "second", "text": "Gdzie go znajdzie" },
                { "id": "third", "text": "Gdzie go znajdzie" },
            ]
        }))
        .expect("valid pack");
        let (_, entry) = pack
            .find_by_text_fuzzy_with_score("Gdzie go znajdziee", 0.85)
            .expect("one-char noise matches");
        assert_eq!(entry.id.as_str(), "second");
    }
}
