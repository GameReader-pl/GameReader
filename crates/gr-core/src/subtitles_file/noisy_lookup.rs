//! Finds the pack line a garbled reading most plausibly came from.

use gr_rapidfuzz::details::pattern_match_vector::ToKey;
use gr_rapidfuzz::distance::CachedIndel;
use rayon::prelude::*;

use super::alphabet::Alphabet;
use super::noise_cost::{budget, is_the_same_line, noise_cost, similarity};
use super::noisy_needle::NoisyNeedle;
use super::rows::Rows;

/// Extra line length allowed beyond the Indel band: lost spaces are cheaper
/// than letters, so a match may differ in length by a little more.
const SPACE_SLACK: usize = 3;

/// A line found by its noise cost. `row` indexes the length-ordered rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct NoisyHit {
    pub(super) score: f64,
    pub(super) row: usize,
}

impl Rows<u8> {
    pub(super) fn noisy_lookup(
        &self,
        alphabet: &Alphabet,
        reading: &[char],
        threshold: f64,
    ) -> Option<NoisyHit> {
        let needle = NoisyNeedle::new(reading);
        // Code 0 marks characters absent from the pack, so no row holds it.
        let mut masks: Vec<Option<&[u64]>> = vec![None; 256];
        for (code, mask) in masks.iter_mut().enumerate().skip(1) {
            *mask = alphabet
                .symbol(code as u8)
                .and_then(|symbol| needle.mask(symbol));
        }
        self.cheapest(
            &needle,
            reading,
            &alphabet.encode(reading.iter().copied()),
            alphabet.code(' '),
            |code| masks[usize::from(code)],
            |code| alphabet.decode(code),
            threshold,
        )
    }
}

impl Rows<char> {
    pub(super) fn noisy_lookup(&self, reading: &[char], threshold: f64) -> Option<NoisyHit> {
        let needle = NoisyNeedle::new(reading);
        self.cheapest(
            &needle,
            reading,
            reading,
            ' ',
            |ch| needle.mask(ch),
            |ch| ch,
            threshold,
        )
    }
}

impl<T: Copy + Ord + Sync + ToKey> Rows<T> {
    /// The line with the lowest noise cost within `threshold`.
    ///
    /// Lines of equal cost are settled by plain Indel similarity, then by pack
    /// order. When plain similarity alone would not have accepted any of them,
    /// two different lines explain the reading equally well and picking one
    /// could speak the wrong line, so the answer is `None`.
    #[allow(clippy::too_many_arguments)]
    fn cheapest<'a>(
        &self,
        needle: &NoisyNeedle,
        reading: &[char],
        encoded: &[T],
        space: T,
        mask: impl Fn(T) -> Option<&'a [u64]> + Sync,
        decode: impl Fn(T) -> char + Sync,
        threshold: f64,
    ) -> Option<NoisyHit> {
        let candidates: Vec<(u32, usize)> = self
            .similar_lengths(reading.len(), threshold)
            .into_par_iter()
            .map_init(Vec::new, |state, row| {
                let line = self.get(row);
                let budget = budget(reading.len() + line.len(), threshold);
                if line.is_empty() || !needle.may_fit(line, space, &mask, budget, state) {
                    return None;
                }
                let line: Vec<char> = line.iter().map(|&symbol| decode(symbol)).collect();
                let cost = noise_cost(reading, &line, budget)?;
                is_the_same_line(reading, &line).then_some((cost, row))
            })
            .flatten()
            .collect();

        let score =
            |&(cost, row): &(u32, usize)| similarity(cost, reading.len() + self.get(row).len());
        let best = candidates.iter().map(score).max_by(f64::total_cmp)?;
        let indel = CachedIndel::new(encoded);
        let tied: Vec<(f64, usize)> = candidates
            .iter()
            .filter(|candidate| score(candidate) == best)
            .map(|&(_, row)| (indel.normalized_similarity(self.get(row), 0.0), row))
            .collect();
        let &(plain, row) = tied.iter().max_by(|(a, i), (b, j)| {
            a.total_cmp(b)
                .then_with(|| self.original(*j).cmp(&self.original(*i)))
        })?;
        let ambiguous = tied
            .iter()
            .any(|&(_, other)| self.get(other) != self.get(row));
        (plain >= threshold || !ambiguous).then_some(NoisyHit { score: best, row })
    }

    /// Rows whose length alone does not rule them out. Normalized Indel
    /// similarity is at most `2·min(n, m) / (n + m)`; on a 396k-entry pack this
    /// skips most of the pack before any scoring.
    fn similar_lengths(&self, len: usize, threshold: f64) -> std::ops::Range<usize> {
        if threshold <= 0.0 || threshold >= 2.0 {
            return self.band(0, usize::MAX);
        }
        let len = len as f64;
        let shortest = (len * threshold / (2.0 - threshold)).floor() as usize;
        let longest = (len * (2.0 - threshold) / threshold).ceil() as usize;
        self.band(
            shortest.saturating_sub(SPACE_SLACK),
            longest.saturating_add(SPACE_SLACK),
        )
    }
}
