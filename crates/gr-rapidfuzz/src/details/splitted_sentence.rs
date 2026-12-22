//! `SplittedSentenceView<CharT>` — pre-tokenised view of a string used by the
//! `token_sort_*` / `token_set_*` scorers. The view stores ranges of the
//! underlying `&str` (the C++ version stores `RangeVec<InputIt>`).

use crate::details::is_space_byte;

/// A view over a list of whitespace-separated tokens.
#[derive(Clone, Debug, Default)]
pub struct SplittedSentenceView<'a> {
    words: Vec<&'a str>,
}

impl<'a> SplittedSentenceView<'a> {
    pub fn new(words: Vec<&'a str>) -> Self {
        Self { words }
    }

    pub fn words(&self) -> &[&'a str] {
        &self.words
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn word_count(&self) -> usize {
        self.words.len()
    }

    /// Remove duplicate words (sorted + unique).
    pub fn dedupe(&mut self) -> usize {
        let old = self.words.len();
        self.words.sort();
        self.words.dedup();
        old - self.words.len()
    }

    /// Sum of all word lengths (not counting the inter-word spaces — this
    /// matches the C++ `size()` definition).
    pub fn size(&self) -> usize {
        if self.words.is_empty() {
            return 0;
        }
        // `word_count() - 1` spaces + sum of all word lengths.
        self.words.iter().map(|w| w.len()).sum::<usize>() + self.words.len().saturating_sub(1)
    }

    /// Join all words with single spaces (the C++ `join()` appends `0x20`
    /// between consecutive words).
    pub fn join(&self) -> String {
        if self.words.is_empty() {
            return String::new();
        }
        let total: usize = self.size();
        let mut out = String::with_capacity(total);
        for (i, w) in self.words.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            out.push_str(w);
        }
        out
    }
}

/// Result of splitting the two strings, deduplicating both, then computing
/// the set-difference in both directions and the intersection.
#[derive(Clone, Debug)]
pub struct DecomposedSet<'a> {
    pub difference_ab: SplittedSentenceView<'a>,
    pub difference_ba: SplittedSentenceView<'a>,
    pub intersection: SplittedSentenceView<'a>,
}

/// Sort-and-dedupe the words of `s`, returning a `SplittedSentenceView`.
pub fn sorted_split(s: &str) -> SplittedSentenceView<'_> {
    let mut words: Vec<&str> = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && is_space_byte(bytes[i]) {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && !is_space_byte(bytes[i]) {
            i += 1;
        }
        if i > start {
            // Need a `&str` slice for the original UTF-8 string. Take from
            // the byte indices we computed.
            words.push(&s[start..i]);
        }
    }
    words.sort();
    SplittedSentenceView { words }
}

/// Set-difference / intersection. Both inputs are expected to be already
/// sorted (the C++ version dedupes in place first). The inputs are taken
/// by `&mut` so the caller can still read them after the call (the C++
/// signature takes them by value but the C++ `SplittedSentenceView`
/// exposes `words()` non-destructively — we preserve that property).
pub fn set_decomposition<'a>(
    a: &SplittedSentenceView<'a>,
    b: &SplittedSentenceView<'a>,
) -> DecomposedSet<'a> {
    let mut a_owned = a.clone();
    let mut b_owned = b.clone();
    let a = &mut a_owned;
    let b = &mut b_owned;
    a.dedupe();
    b.dedupe();

    // Iterative merge: words in both go to `intersection`; words only in `a`
    // go to `difference_ab`; words only in `b` go to `difference_ba`.
    let mut intersection: Vec<&'a str> = Vec::new();
    let mut difference_ab: Vec<&'a str> = Vec::new();
    let mut difference_ba: Vec<&'a str> = b.words().to_vec();

    for word in a.words() {
        if let Some(pos) = difference_ba.iter().position(|w| *w == *word) {
            difference_ba.swap_remove(pos);
            intersection.push(word);
        } else {
            difference_ab.push(word);
        }
    }

    DecomposedSet {
        difference_ab: SplittedSentenceView::new(difference_ab),
        difference_ba: SplittedSentenceView::new(difference_ba),
        intersection: SplittedSentenceView::new(intersection),
    }
}
