//! AOB (array-of-bytes) pattern scanning over a module's image.
//!
//! Patterns are space-separated hex bytes with `?` / `??` wildcards, e.g.
//! `48 8B 05 ?? ?? ?? ?? 48 85 C0`.

use crate::modules::module_size;

struct Pattern {
    bytes: Vec<u8>,
    /// `true` where the corresponding byte must match; `false` for a wildcard.
    mask: Vec<bool>,
}

fn parse(pattern: &str) -> Option<Pattern> {
    let mut bytes = Vec::new();
    let mut mask = Vec::new();
    for token in pattern.split_whitespace() {
        if token == "?" || token == "??" {
            bytes.push(0);
            mask.push(false);
        } else {
            bytes.push(u8::from_str_radix(token, 16).ok()?);
            mask.push(true);
        }
    }
    if bytes.is_empty() {
        None
    } else {
        Some(Pattern { bytes, mask })
    }
}

/// Scan the module loaded at `module_base` for the first occurrence of `pattern`, returning
/// the absolute address of the match. Returns `None` on a malformed pattern, an unknown
/// module, or no match.
pub fn scan_aob(module_base: usize, pattern: &str) -> Option<usize> {
    scan_aob_all(module_base, pattern).into_iter().next()
}

/// Scan the module loaded at `module_base` for every occurrence of `pattern`, in ascending
/// address order. Empty on a malformed pattern, an unknown module, or no match.
pub fn scan_aob_all(module_base: usize, pattern: &str) -> Vec<usize> {
    let Some(pat) = parse(pattern) else {
        return Vec::new();
    };
    let Some(size) = module_size(module_base) else {
        return Vec::new();
    };
    let plen = pat.bytes.len();
    if size < plen {
        return Vec::new();
    }
    // Image sections are mapped and readable; scan the committed image range directly.
    let region = unsafe { core::slice::from_raw_parts(module_base as *const u8, size) };
    let mut matches = Vec::new();
    'outer: for i in 0..=(size - plen) {
        for j in 0..plen {
            if pat.mask[j] && region[i + j] != pat.bytes[j] {
                continue 'outer;
            }
        }
        matches.push(module_base + i);
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::{parse, Pattern};

    fn matches_at(pat: &Pattern, hay: &[u8], at: usize) -> bool {
        pat.bytes
            .iter()
            .enumerate()
            .all(|(j, b)| !pat.mask[j] || hay.get(at + j).copied() == Some(*b))
    }

    #[test]
    fn parses_bytes_and_wildcards() {
        let pat = parse("48 8B ?? C0 ??").expect("parse");
        assert_eq!(pat.bytes.len(), 5);
        assert_eq!(pat.mask, vec![true, true, false, true, false]);
    }

    #[test]
    fn rejects_garbage_and_empty() {
        assert!(parse("").is_none());
        assert!(parse("zz").is_none());
    }

    #[test]
    fn wildcards_match_any_byte() {
        let pat = parse("DE AD ?? EF").expect("parse");
        let hay = [0x00, 0xDE, 0xAD, 0x99, 0xEF, 0x00];
        assert!(matches_at(&pat, &hay, 1));
        assert!(!matches_at(&pat, &hay, 0));
    }
}
