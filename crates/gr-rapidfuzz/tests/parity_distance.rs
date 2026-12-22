//! Parity tests for the distance metrics — mirrors the C++ `test/distance/*.cpp`
//! and the vendored `rapidfuzz_reference/` implementations.

use gr_rapidfuzz::common::LevenshteinWeightTable;
use gr_rapidfuzz::distance::{
    damerau_levenshtein_distance, hamming_distance, indel_distance, jaro_similarity,
    jaro_winkler_similarity, lcs_seq_editops, levenshtein_distance, osa_distance, prefix_distance,
    prefix_similarity, CachedIndel, CachedJaroWinkler, CachedLCSseq, CachedPrefix,
};
use gr_rapidfuzz::edit_ops::editops_apply_vec;

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

#[test]
fn levenshtein_basic() {
    let w = LevenshteinWeightTable::new(1, 1, 1);
    assert_eq!(
        levenshtein_distance(&chars(""), &chars(""), w, usize::MAX),
        0
    );
    assert_eq!(
        levenshtein_distance(&chars("a"), &chars(""), w, usize::MAX),
        1
    );
    assert_eq!(
        levenshtein_distance(&chars(""), &chars("a"), w, usize::MAX),
        1
    );
    // "lewenstein" -> "levenshtein" needs (1) sub w->v and (2) insert 'h'
    // before the trailing 'tein' suffix: 2 edits total.
    assert_eq!(
        levenshtein_distance(&chars("lewenstein"), &chars("levenshtein"), w, usize::MAX),
        2
    );
    // kitten -> sitting: 3 (sub k->s, sub e->i, insert g).
    assert_eq!(
        levenshtein_distance(&chars("kitten"), &chars("sitting"), w, usize::MAX),
        3
    );
}

#[test]
fn levenshtein_cutoff() {
    let w = LevenshteinWeightTable::new(1, 1, 1);
    // Cutoff returns `cutoff + 1` sentinel.
    let r = levenshtein_distance(&chars("kitten"), &chars("sitting"), w, 2);
    assert!(r >= 3, "got {}", r);
}

#[test]
fn indel_basic() {
    // Indel is (len1 + len2) - 2 * LCS. For "lewenstein" (10) vs "levenshtein" (11):
    // longest common subsequence is "leenshtein" (9) or "levensetin" — but actually
    // we need to compute. The C++ Indel distance for this pair is the LCS complement.
    // Test the empty / identical cases first.
    assert_eq!(indel_distance(&chars("aa"), &chars("aa"), usize::MAX), 0);
    // Cutoff boundary — distance exceeds cutoff so `cutoff + 1` is returned.
    let r = indel_distance(&chars("abcdef"), &chars("azcfgh"), 2);
    assert!(r >= 3, "got {}", r);
}

#[test]
fn hamming_basic() {
    assert_eq!(
        hamming_distance(&chars(""), &chars(""), true, usize::MAX),
        0
    );
    assert_eq!(
        hamming_distance(&chars("abc"), &chars("abc"), true, usize::MAX),
        0
    );
    assert_eq!(
        hamming_distance(&chars("abc"), &chars("abd"), true, usize::MAX),
        1
    );
    // Pad case: trailing extra char on `s2` counts as 1 edit.
    assert_eq!(
        hamming_distance(&chars("abc"), &chars("abcd"), true, usize::MAX),
        1
    );
}

#[test]
fn prefix_basic() {
    assert_eq!(prefix_distance(&chars(""), &chars(""), usize::MAX), 0);
    assert_eq!(
        prefix_distance(&chars("hello"), &chars("helloworld"), usize::MAX),
        5
    );
    // "foo" vs "bar" share no leading chars.
    assert_eq!(prefix_distance(&chars("foo"), &chars("bar"), usize::MAX), 0);
    let s = prefix_similarity(&chars("helloworld"), &chars("hello"), 0);
    assert_eq!(s, 5);
}

#[test]
fn osa_basic() {
    // OSA counts transpositions as one edit (vs Damerau-Levenshtein which
    // allows multiple). The C++ `OSA_distance("ab", "ba") == 1`.
    assert_eq!(osa_distance(&chars("ab"), &chars("ba"), usize::MAX), 1);
    // Same answer as Levenshtein for the lewenstein fixture.
    assert_eq!(
        osa_distance(&chars("lewenstein"), &chars("levenshtein"), usize::MAX),
        2
    );
}

#[test]
fn damerau_levenshtein_basic() {
    // Single adjacent transposition.
    assert_eq!(
        damerau_levenshtein_distance(&chars("ab"), &chars("ba"), usize::MAX),
        1
    );
    // Same as Levenshtein when no transposition helps.
    assert_eq!(
        damerau_levenshtein_distance(&chars("lewenstein"), &chars("levenshtein"), usize::MAX),
        2
    );
    // "caa" vs "aac" — two non-adjacent substitutions; no DL transposition
    // can fix it in fewer than 2 edits.
    assert_eq!(
        damerau_levenshtein_distance(&chars("caa"), &chars("aac"), usize::MAX),
        2
    );
}

#[test]
fn jaro_basic() {
    // Same string → 1.0.
    assert!((jaro_similarity(&chars(""), &chars(""), 0.0) - 1.0).abs() < 1e-9);
    assert!((jaro_similarity(&chars("MARTHA"), &chars("MARTHA"), 0.0) - 1.0).abs() < 1e-9);
    // C++ reference Jaro(MARTHA, MARHTA) ≈ 0.944.
    let s = jaro_similarity(&chars("MARTHA"), &chars("MARHTA"), 0.0);
    assert!((s - 0.9444444).abs() < 0.01, "jaro(MARTHA, MARHTA) = {}", s);
    // Empty vs non-empty is 0.
    assert_eq!(jaro_similarity(&chars(""), &chars("abc"), 0.0), 0.0);
}

#[test]
fn jaro_winkler_basic() {
    // Jaro-Winkler gives a prefix boost; same strings → 1.0.
    assert!(
        (jaro_winkler_similarity(&chars("MARTHA"), &chars("MARTHA"), 0.1, 0.0) - 1.0).abs() < 1e-9
    );
    // Jaro-Winkler(DIXON, DICKSONX) ≈ 0.813.
    let s = jaro_winkler_similarity(&chars("DIXON"), &chars("DICKSONX"), 0.1, 0.0);
    assert!(s > 0.7 && s < 0.9, "jaro_winkler(DIXON, DICKSONX) = {}", s);
}

#[test]
fn levenshtein_weighted_hand_computed() {
    // insert=2, delete=3, replace=1: "a" -> "" costs one delete (3);
    // "" -> "a" costs one insert (2); "ab" -> "ba" (2 replaces, since a
    // straight substitution ladder is cheaper here than delete+insert:
    // 2*replace=2 vs delete+insert=5) costs 2*1=2.
    let w = LevenshteinWeightTable::new(2, 3, 1);
    assert_eq!(
        levenshtein_distance(&chars("a"), &chars(""), w, usize::MAX),
        3
    );
    assert_eq!(
        levenshtein_distance(&chars(""), &chars("a"), w, usize::MAX),
        2
    );
    assert_eq!(
        levenshtein_distance(&chars("ab"), &chars("ba"), w, usize::MAX),
        2
    );
    // Multi-char empty side must scale by the per-char cost, not just
    // return the raw length (see the fix in distance/levenshtein.rs).
    assert_eq!(
        levenshtein_distance(&chars(""), &chars("abcde"), w, usize::MAX),
        5 * 2
    );
    assert_eq!(
        levenshtein_distance(&chars("abcde"), &chars(""), w, usize::MAX),
        5 * 3
    );
}

#[test]
fn prefix_cached_and_normalized_similarity() {
    let s1 = chars("helloworld");
    let s2 = chars("hello");
    let cached = CachedPrefix::new(&s1);
    assert_eq!(
        cached.distance(&s2, usize::MAX),
        prefix_distance(&s1, &s2, usize::MAX)
    );
    assert_eq!(cached.similarity(&s2, 0), prefix_similarity(&s1, &s2, 0));
    let norm = cached.normalized_similarity(&s2, 0.0);
    // min(len1,len2) = 5, all 5 chars match -> normalized similarity 1.0.
    assert!((norm - 1.0).abs() < 1e-9);

    // No shared prefix at all.
    let s3 = chars("zzz");
    assert_eq!(prefix_distance(&s1, &s3, usize::MAX), 0);
    assert_eq!(
        gr_rapidfuzz::distance::prefix_normalized_similarity(&s1, &s3, 0.0),
        0.0
    );
}

#[test]
fn jaro_winkler_score_cutoff_above_0_7_adjusts_the_inner_jaro_cutoff() {
    // "MARTHA"/"MARHTA": jaro ~0.944, prefix=3 ("MAR"), boosted jaro-winkler
    // ~ 0.961 with the default prefix_weight 0.1.
    let s1 = chars("MARTHA");
    let s2 = chars("MARHTA");
    let sim = jaro_winkler_similarity(&s1, &s2, 0.1, 0.0);
    assert!(sim > 0.95, "sim={sim}");

    // A score_cutoff above 0.7 exercises the branch that tightens the
    // *inner* Jaro cutoff before boosting; the boosted result must still
    // clear it.
    let sim_cut = jaro_winkler_similarity(&s1, &s2, 0.1, 0.9);
    assert!(
        (sim_cut - sim).abs() < 1e-9,
        "cutoff below true value must not zero it"
    );

    // A cutoff above the true (boosted) similarity must floor to 0.0.
    let sim_too_high = jaro_winkler_similarity(&s1, &s2, 0.1, 0.999);
    assert_eq!(sim_too_high, 0.0);

    // `prefix_sim >= 1.0` branch: `prefix_weight * prefix` (capped at the
    // first 4 chars) reaching >= 1.0 forces `jaro_score_cutoff` to clamp
    // directly to 0.7 rather than solving the ratio. Two identical 8-char
    // strings make Jaro itself trivially 1.0 (via its own full-prefix-strip
    // early return), so this must come back as a clean 1.0, not zeroed by
    // the clamp.
    let s3 = chars("ABCDEFGH");
    let s4 = chars("ABCDEFGH");
    let sim_big_prefix = jaro_winkler_similarity(&s3, &s4, 0.5, 0.75);
    assert!(
        (sim_big_prefix - 1.0).abs() < 1e-9,
        "sim_big_prefix={sim_big_prefix}"
    );

    let cached = CachedJaroWinkler::new(&s1);
    assert!((cached.similarity(&s2, 0.1, 0.9) - sim_cut).abs() < 1e-9);
    assert_eq!(cached.similarity(&s2, 0.1, 0.999), 0.0);
}

#[test]
fn cached_lcs_seq_and_indel_match_their_free_functions() {
    let s1 = chars("lewenstein");
    let s2 = chars("levenshtein");

    let cached_lcs = CachedLCSseq::new(&s1);
    assert_eq!(cached_lcs.source(), s1.as_slice());
    let sim = cached_lcs.similarity(&s2, 0);
    assert_eq!(sim, gr_rapidfuzz::distance::lcs_seq_similarity(&s1, &s2, 0));

    let cached_indel = CachedIndel::new(&s1);
    assert_eq!(cached_indel.source(), s1.as_slice());
    assert_eq!(
        cached_indel.distance(&s2, usize::MAX),
        indel_distance(&s1, &s2, usize::MAX)
    );
    assert_eq!(
        cached_indel.similarity(&s2, 0),
        gr_rapidfuzz::distance::indel_similarity(&s1, &s2, 0)
    );
    assert!(
        (cached_indel.normalized_distance(&s2, 1.0)
            - gr_rapidfuzz::distance::indel_normalized_distance(&s1, &s2, 1.0))
        .abs()
            < 1e-9
    );
    assert!(
        (cached_indel.normalized_similarity(&s2, 0.0)
            - gr_rapidfuzz::distance::indel_normalized_similarity(&s1, &s2, 0.0))
        .abs()
            < 1e-9
    );

    // `editops` round-trips through the `Indel`/`LCSseq` alignment path
    // (distinct from the `Levenshtein` editops recovery already covered in
    // `tests/parity_editops.rs`).
    let ops = cached_indel.editops(&s2);
    let out = editops_apply_vec(&s1, &s2, &ops);
    assert_eq!(out, s2);
}

#[test]
fn lcs_seq_editops_round_trip_for_long_strings_hits_the_block_matrix_path() {
    // > 64 chars forces `lcs_matrix` to build its `BlockPatternMatchVector`
    // / multi-word `ShiftedBitMatrix` path instead of the single-word one.
    let a: String = "abcdefghij".repeat(8); // 80 chars
    let mut b_chars: Vec<char> = a.chars().collect();
    b_chars[10] = 'Z'; // one substitution-shaped edit deep inside
    b_chars.truncate(70); // plus a truncated tail
    let s1: Vec<char> = a.chars().collect();
    let s2 = b_chars;
    assert!(s1.len() > 64);

    let ops = lcs_seq_editops(&s1, &s2);
    let out = editops_apply_vec(&s1, &s2, &ops);
    assert_eq!(out, s2, "long-string LCSseq editops round-trip");
}

#[test]
fn empty_inputs_safe() {
    // Verify the empty-input paths across all metrics.
    let w = LevenshteinWeightTable::new(1, 1, 1);
    assert_eq!(
        levenshtein_distance(&chars(""), &chars(""), w, usize::MAX),
        0
    );
    assert_eq!(indel_distance(&chars(""), &chars(""), usize::MAX), 0);
    assert_eq!(osa_distance(&chars(""), &chars(""), usize::MAX), 0);
    assert_eq!(
        damerau_levenshtein_distance(&chars(""), &chars(""), usize::MAX),
        0
    );
}
