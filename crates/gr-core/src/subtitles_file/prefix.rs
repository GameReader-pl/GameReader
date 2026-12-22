use gr_rapidfuzz::details::pattern_match_vector::ToKey;
use gr_rapidfuzz::distance::CachedIndel;
use rayon::prelude::*;

use super::index::Index;
use super::rows::Rows;
use super::top_candidates::{ScanCandidate, TopCandidates};
use super::{normalize, PrefixHit, SubtitlesFile};

impl SubtitlesFile {
    /// Returns the best prefix-match for `text` (highest normalized Indel
    /// similarity against any entry's `needle_chars_len` leading chars) and
    /// the runner-up, when one clears `rival_cutoff`. The session pump's
    /// typewriter matcher uses this to disambiguate growing detections.
    #[must_use]
    pub fn find_prefix_best(
        &self,
        text: &str,
        fire_cutoff: f64,
        rival_cutoff: f64,
    ) -> Option<(PrefixHit, Option<PrefixHit>)> {
        let needle = normalize(text);
        if needle.is_empty() {
            return None;
        }

        match &self.index {
            Index::Compact(alphabet, rows) => {
                rows.prefix_best(&alphabet.encode(needle.chars()), fire_cutoff, rival_cutoff)
            }
            Index::Unicode(rows) => rows.prefix_best(
                &needle.chars().collect::<Vec<_>>(),
                fire_cutoff,
                rival_cutoff,
            ),
        }
    }
}

impl<T: Copy + Ord + Sync + ToKey + Default> Rows<T> {
    fn prefix_best(
        &self,
        needle: &[T],
        fire_cutoff: f64,
        rival_cutoff: f64,
    ) -> Option<(PrefixHit, Option<PrefixHit>)> {
        let needle_len = needle.len();
        let scorer = CachedIndel::new(needle);
        let candidates = (0..self.len())
            .into_par_iter()
            .map(|row| {
                let entry_chars = self.get(row);
                let prefix_chars = &entry_chars[..needle_len.min(entry_chars.len())];
                if prefix_chars.is_empty() {
                    return TopCandidates::default();
                }
                let upper = 2.0 * needle_len.min(prefix_chars.len()) as f64
                    / (needle_len + prefix_chars.len()) as f64;
                if upper < rival_cutoff {
                    return TopCandidates::default();
                }
                let score = scorer.normalized_similarity(prefix_chars, rival_cutoff);
                if score < rival_cutoff {
                    return TopCandidates::default();
                }
                TopCandidates::from_candidate(ScanCandidate {
                    score,
                    index: self.original(row),
                    normalized: entry_chars,
                    coverage: (needle_len as f64 / entry_chars.len() as f64).min(1.0),
                })
            })
            .reduce(TopCandidates::default, TopCandidates::merge);
        let best = candidates.best.filter(|best| best.score >= fire_cutoff)?;
        Some((best.into(), candidates.rival.map(Into::into)))
    }
}
