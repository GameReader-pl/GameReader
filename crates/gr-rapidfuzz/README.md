# gr-rapidfuzz

Pure-Rust port of the vendored `modules/rapidfuzz-cpp` v3.3.3 (`v3.3.3-6-gb5830af`,
May 2026). Source-of-truth: <https://github.com/maxbachmann/RapidFuzz>.

## Attribution

Every algorithm and many comments in this crate are translated from the C++
implementation by Max Bachmann, MIT licensed. The MIT license text is reproduced
in `LICENSE-MIT`. The vendored C++ tree at `modules/rapidfuzz-cpp` is the
upstream reference for parity tests.

## API

`gr-rapidfuzz` mirrors the C++ shape:

- `gr_rapidfuzz::distance::*` — Hamming, Levenshtein, Indel, LCSseq,
  Damerau-Levenshtein, OSA, Jaro, Jaro-Winkler, Prefix, Postfix (each ships a
  free function pair + a `Cached*` struct).
- `gr_rapidfuzz::fuzz::*` — `ratio`, `partial_ratio`, `partial_ratio_alignment`,
  `token_sort_ratio`, `partial_token_sort_ratio`, `token_set_ratio`,
  `partial_token_set_ratio`, `token_ratio`, `partial_token_ratio`, `WRatio`,
  `QRatio`.
- `gr_rapidfuzz::experimental::Multi*` — multi-query SIMD-ready scorers
  (safe scalar implementation, gated on the `simd-x86` feature for `unsafe`
  acceleration).

Fuzz scores are reported in the C++ 0..100 scale; normalised scores stay on
0..1.

## Workspace rules

- `#![forbid(unsafe_code)]` at the crate root.
- All work goes through static dispatch (generics), no `Arc<dyn …>`.
- `crates/gr-rapidfuzz` is **not** exposed to the Tauri layer; do not add
  `tauri-specta` bindings here.

See `AGENTS.md` for the per-file layout and the list of consumers.
