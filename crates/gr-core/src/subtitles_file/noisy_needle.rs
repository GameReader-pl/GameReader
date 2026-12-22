//! Fast filter in front of [`super::noise_cost`].
//!
//! A bit-parallel longest common subsequence in which a pack character matches
//! every needle position it could have been misread as. That undercounts the
//! real cost and never overcounts it, so a row it rejects cannot qualify.

use std::collections::HashMap;

use super::ocr_confusion::{confusable_with, LETTER};

pub(super) struct NoisyNeedle {
    masks: HashMap<char, Box<[u64]>>,
    words: usize,
    letters: usize,
}

impl NoisyNeedle {
    pub(super) fn new(needle: &[char]) -> Self {
        let letters: Vec<char> = needle.iter().copied().filter(|&ch| ch != ' ').collect();
        let words = letters.len().div_ceil(64);
        let mut masks: HashMap<char, Box<[u64]>> = HashMap::new();
        for (i, &letter) in letters.iter().enumerate() {
            for ch in confusable_with(letter) {
                let mask = masks
                    .entry(ch)
                    .or_insert_with(|| vec![0; words].into_boxed_slice());
                mask[i / 64] |= 1 << (i % 64);
            }
        }
        Self {
            masks,
            words,
            letters: letters.len(),
        }
    }

    /// Needle positions `ch` may stand for; `None` when there are none.
    pub(super) fn mask(&self, ch: char) -> Option<&[u64]> {
        self.masks.get(&ch).map(|mask| &**mask)
    }

    /// Whether `row` could cost no more than `budget`, ignoring everything a
    /// slip might add. `state` is scratch space reused between rows.
    pub(super) fn may_fit<'a, T: Copy + Eq>(
        &self,
        row: &[T],
        space: T,
        mask: impl Fn(T) -> Option<&'a [u64]>,
        budget: u32,
        state: &mut Vec<u64>,
    ) -> bool {
        let allowed = (budget / LETTER) as usize;
        state.clear();
        state.resize(self.words, u64::MAX);
        let mut letters = 0;
        for chunk in row.chunks(CHECK_EVERY) {
            for &symbol in chunk {
                if symbol == space {
                    continue;
                }
                letters += 1;
                if let Some(mask) = mask(symbol) {
                    advance(state, mask);
                }
            }
            // Row letters left unmatched so far stay unmatched, which rejects
            // most rows long before their end.
            if letters - common(state) > allowed {
                return false;
            }
        }
        self.letters + letters - 2 * common(state) <= allowed
    }
}

/// Row symbols between two checks of the budget.
const CHECK_EVERY: usize = 8;

/// One step of the bit-parallel longest common subsequence.
fn advance(state: &mut [u64], mask: &[u64]) {
    let mut carry = false;
    for (word, &positions) in state.iter_mut().zip(mask) {
        let matched = *word & positions;
        let (sum, first) = word.overflowing_add(matched);
        let (sum, second) = sum.overflowing_add(u64::from(carry));
        carry = first || second;
        *word = sum | (*word - matched);
    }
}

/// Length of the common subsequence. Bits past the needle never match, so they
/// stay set.
fn common(state: &[u64]) -> usize {
    state.iter().map(|word| word.count_zeros() as usize).sum()
}

#[cfg(test)]
mod tests {
    use super::super::noise_cost::noise_cost;
    use super::*;

    #[test]
    fn never_rejects_a_row_within_budget() {
        // Long enough to cross a machine word, with a cheap linear generator.
        let alphabet: Vec<char> = "aąeęlłtiosz 10".chars().collect();
        let mut seed = 7_u32;
        let mut line = |len: usize| -> Vec<char> {
            (0..len)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    alphabet[(seed >> 16) as usize % alphabet.len()]
                })
                .collect()
        };
        for len in [1, 5, 40, 63, 64, 65, 130, 200] {
            for _ in 0..20 {
                let (reading, row) = (line(len), line(len + 3));
                let needle = NoisyNeedle::new(&reading);
                let fits = |row: &[char], budget| {
                    needle.may_fit(row, ' ', |ch| needle.mask(ch), budget, &mut Vec::new())
                };
                let real = noise_cost(&reading, &row, u32::MAX).expect("no budget");
                assert!(fits(&row, real), "{real}: {reading:?} {row:?}");
                assert!(fits(&reading, 0));
                let foreign = vec!['x'; len];
                assert!(!fits(&foreign, 0));
            }
        }
    }
}
