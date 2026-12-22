//! `remove_common_prefix` / `remove_common_suffix` / `remove_common_affix` —
//! trim the matching leading / trailing runs from two slices in place. Mirrors
//! the C++ `common_impl.hpp` helpers.

/// Remove the common prefix of `s1` and `s2`. Returns the number of chars
/// removed.
pub fn remove_common_prefix<T: PartialEq>(s1: &mut &[T], s2: &mut &[T]) -> usize {
    let mut prefix = 0usize;
    while !s1.is_empty() && !s2.is_empty() && s1[0] == s2[0] {
        *s1 = &s1[1..];
        *s2 = &s2[1..];
        prefix += 1;
    }
    prefix
}

/// Remove the common suffix of `s1` and `s2`. Returns the number of chars
/// removed.
pub fn remove_common_suffix<T: PartialEq>(s1: &mut &[T], s2: &mut &[T]) -> usize {
    let mut suffix = 0usize;
    while !s1.is_empty() && !s2.is_empty() && s1[s1.len() - 1] == s2[s2.len() - 1] {
        *s1 = &s1[..s1.len() - 1];
        *s2 = &s2[..s2.len() - 1];
        suffix += 1;
    }
    suffix
}

/// Remove both common prefix and common suffix. Returns the (prefix, suffix)
/// pair.
pub fn remove_common_affix<T: PartialEq>(s1: &mut &[T], s2: &mut &[T]) -> (usize, usize) {
    let prefix = remove_common_prefix(s1, s2);
    let suffix = remove_common_suffix(s1, s2);
    (prefix, suffix)
}
