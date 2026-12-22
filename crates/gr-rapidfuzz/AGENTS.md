# AGENTS.md

`gr-rapidfuzz` — pure-Rust port of the vendored `modules/rapidfuzz-cpp` v3.3.3.

## Hard rules

- `#![forbid(unsafe_code)]` at the top of `src/lib.rs`. The `simd-x86` feature
  is **not** wired in this port — see `src/lib.rs` for the gate.
- `src/lib.rs` is a module map only. All code lives in sibling files.
- Follow the workspace lint set; `cargo clippy --workspace --all-targets -- -D
  warnings` must pass.
- Zero runtime dependencies; hand-rolled helpers in `details/` only.

## File layout

```
src/
├── lib.rs                 # module map + #![forbid(unsafe_code)]
├── common.rs              # Range<Iter>, LevenshteinWeightTable, StringAffix, NoScoreCutoff/WithScoreCutoff, NormSim_to_NormDist, ceil_div, abs_diff, popcount, rotl, countr_zero, blsi, blsr, addc64
├── edit_ops.rs            # EditType, EditOp, Editops, Opcode, Opcodes, editops_apply_*, opcodes_apply_*
├── details/
│   ├── mod.rs             # module map
│   ├── pattern_match_vector.rs   # PatternMatchVector + BlockPatternMatchVector (and BitvectorHashmap)
│   ├── char_set.rs                # CharSet<CharT>
│   ├── growing_hashmap.rs         # GrowingHashmap + HybridGrowingHashmap (Damerau transposition)
│   ├── splitted_sentence.rs       # SplittedSentenceView<Iter> + sorted_split + is_space
│   ├── affix.rs                   # remove_common_prefix / suffix / affix
│   └── metrics.rs                 # DistanceBase, SimilarityBase, NormalizedMetricBase, CachedDistanceBase, CachedSimilarityBase, MultiDistanceBase, MultiSimilarityBase, ShiftedBitMatrix
├── distance/
│   ├── mod.rs             # module map
│   ├── hamming.rs         # CachedHamming + free fns
│   ├── lcs_seq.rs         # CachedLCSseq + free fns (Hyyrö bit-parallel, mbleven, editops)
│   ├── lcs_seq/cached_indel.rs # CachedIndel over a shared CachedLCSseq
│   ├── indel.rs           # Re-exports CachedIndel + free fns from lcs_seq
│   ├── levenshtein.rs     # CachedLevenshtein + free fns (Wagner-Fischer / Hyyrö / Myers blockwise / mbleven)
│   ├── damerau_levenshtein.rs  # CachedDamerauLevenshtein (GrowingHashmap DPR)
│   ├── osa.rs             # CachedOSA (banded Hyyrö)
│   ├── jaro.rs            # CachedJaro
│   ├── jaro_winkler.rs    # CachedJaroWinkler
│   ├── prefix.rs          # CachedPrefix
│   └── postfix.rs         # CachedPostfix
└── fuzz/
    ├── mod.rs             # module map
    ├── ratio.rs           # CachedRatio (Indel-backed)
    ├── partial_ratio.rs   # CachedPartialRatio (CharSet-windowed) + containment
    ├── token_sort.rs      # CachedTokenSortRatio
    ├── token_set.rs       # CachedTokenSetRatio / CachedPartialTokenSetRatio
    ├── token_ratio.rs     # CachedTokenRatio / CachedPartialTokenRatio
    ├── wratio.rs          # CachedWRatio
    └── qratio.rs          # CachedQRatio
```

## Tests

- `tests/cached_indel.rs` counts source-key reads to catch repeated pattern
  construction and checks Unicode cutoffs across 64-character boundaries.
  Cached LCS uses one pattern per word to keep each wide-character table bounded.
  The blockwise scan must activate the next word as soon as the inclusive
  upper bound reaches its first column.
- `tests/parity_distance.rs` — mirrors `test/distance/tests-*.cpp` and the
  vendored `rapidfuzz_reference/` for Levenshtein / Hamming / Indel / LCSseq /
  OSA / Damerau-Levenshtein / Jaro / Jaro-Winkler.
- `tests/parity_fuzz.rs` — mirrors `test/tests-fuzz.cpp` (ratio, partial_ratio,
  token_*, WRatio, QRatio), plus the local `CachedPartialRatio` extensions.

- `tests/parity_reference_fuzz.rs` — seeded Unicode parity checks against independent reference distance/scorer implementations. Matrix boundary initialization uses enumerated mutable rows/cells; preserve the reference recurrences and cutoff expectations when linting these tests.

- `tests/unit_internal.rs` checks bit-matrix offsets, including set/unset bits and both defaults below the offset.

## Local extensions beyond the C++ port

`CachedPartialRatio` carries three additions used by the subtitle scan in
`gr-core`, where one needle is compared against every entry of a pack:

- `alignment(s2, cutoff)` — the same answer as `partial_ratio_alignment` but
  reusing this instance's preprocessed `s1`, instead of rebuilding its Indel
  block pattern and `CharSet` (a `BTreeSet` for wide chars) per candidate.
- `containment(s2, cutoff)` — best alignment over windows of `s2` **as long as
  `s1`** only. `partial_ratio` also scores every leading and trailing *partial*
  overlap, which costs `2·|s1|` extra alignments per candidate and lets a
  fragment of `s1` hanging off an end of `s2` score high; containment asks the
  narrower question "does the whole of `s1` sit in here".
- `may_contain(s2, cutoff)` — linear-time upper bound gating the above. For
  equal-length strings the normalized Indel similarity is exactly `LCS / n`, so
  a cutoff `c` implies `LCS >= c·n` and an indel distance `d <= 2n(1 - c)`;
  a window must therefore contain at least `c·n` characters that occur in `s1`,
  and at least `(n - 1) - 2d` bigrams that occur in `s1`. Both are rolled across
  `s2` against fixed-size bit sketches. The sketches only ever over-count (hash
  collisions, repeated q-grams), so the test never rejects a window that would
  have scored. The bigram bound is what carries it — unrelated prose shares an
  alphabet but few bigrams.
- `tests/parity_editops.rs` — round-trip reapply (apply editops / opcodes back
  onto a source string and confirm equality with the destination).
