use std::cell::Cell;

use gr_rapidfuzz::details::pattern_match_vector::ToKey;
use gr_rapidfuzz::distance::{CachedIndel, CachedLCSseq};

#[derive(Clone, Copy)]
struct CountedChar<'a> {
    value: char,
    reads: &'a Cell<usize>,
}

impl PartialEq for CountedChar<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl ToKey for CountedChar<'_> {
    fn to_key(self) -> u64 {
        self.reads.set(self.reads.get() + 1);
        self.value as u64
    }
}

#[test]
fn repeated_scoring_never_rebuilds_the_source_pattern() {
    for len in [32, 64, 65, 130] {
        let source_reads = Cell::new(0);
        let target_reads = Cell::new(0);
        let source = vec![
            CountedChar {
                value: 'ł',
                reads: &source_reads
            };
            len
        ];
        let target = vec![
            CountedChar {
                value: 'a',
                reads: &target_reads
            };
            len
        ];
        let scorer = CachedIndel::new(&source);
        assert_eq!(source_reads.get(), len);
        for _ in 0..3 {
            assert_eq!(scorer.normalized_similarity(&target, 0.85), 0.0);
            assert_eq!(scorer.distance(&target, usize::MAX), 2 * len);
        }
        assert_eq!(
            source_reads.get(),
            len,
            "source pattern rebuilt at length {len}"
        );
    }
}

#[test]
fn cached_cutoffs_preserve_long_unicode_matches_across_word_boundaries() {
    for len in [0, 1, 63, 64, 65, 127, 128, 129, 193, 512, 513] {
        let source: Vec<char> = ('一'..).take(len).collect();
        let lcs = CachedLCSseq::new(&source);
        let indel = CachedIndel::new(&source);
        assert_eq!(lcs.similarity(&source, len), len);
        assert_eq!(indel.normalized_similarity(&source, 1.0), 1.0);
        assert_eq!(indel.similarity(&source, 2 * len), 2 * len);
        let mut target = source.clone();
        target.insert(len.min(64), 'ę');
        assert_eq!(lcs.similarity(&target, len), len);
        assert_eq!(lcs.similarity(&target, len + 1), 0);
        assert_eq!(indel.distance(&target, 1), 1);
        assert_eq!(indel.similarity(&target, 2 * len + 1), 0);
        let distance = 1.0 / (2 * len + 1) as f64;
        let score = 1.0 - distance;
        assert_eq!(indel.normalized_distance(&target, distance), distance);
        assert_eq!(
            indel.normalized_distance(&target, distance.next_down()),
            1.0
        );
        assert_eq!(indel.normalized_similarity(&target, score), score);
        assert_eq!(indel.normalized_similarity(&target, score.next_up()), 0.0);
    }
}
