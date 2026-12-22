//! How expensive it is to explain one character of a reading by another.
//!
//! The recognizer rarely invents letters. It drops the ogonek of `ę`, the
//! stroke of `ł` or a space, and it swaps a few shapes that look alike. These
//! weights make such slips cheap, while a different letter keeps the full price
//! it has in plain Indel similarity.

/// Price of inserting or deleting one character. Other weights are relative.
pub(super) const LETTER: u32 = 4;
/// Price of a space lost or gained between letters that are all accounted for.
pub(super) const SPACE: u32 = 1;
/// Same letter, different or missing diacritic.
const DIACRITIC: u32 = 1;
/// Different letters with nearly the same shape.
const LOOKALIKE: u32 = 2;

/// Lowercase letters grouped by base letter, which comes first.
const DIACRITICS: [&str; 15] = [
    "aąáàâäãåāă",
    "cćčç",
    "dďđ",
    "eęéèêëēěė",
    "gğģ",
    "iíìîïīįı",
    "lłľĺļ",
    "nńñňņ",
    "oóòôöõőøō",
    "rřŕ",
    "sśšşș",
    "tťţț",
    "uúùûüůűūų",
    "yýÿ",
    "zżźž",
];

/// Characters drawn almost alike. Relations here do not chain across groups:
/// `ł` is read as `t` and as `l`, yet `t` is never taken for `l`.
const LOOKALIKES: [&str; 4] = ["łt", "ąq", "il1", "o0"];

/// `ch` without its diacritic: `ę` becomes `e`, `ł` becomes `l`.
pub(crate) fn base_letter(ch: char) -> char {
    if ch.is_ascii() {
        return ch;
    }
    DIACRITICS
        .iter()
        .find(|group| group.contains(ch))
        .and_then(|group| group.chars().next())
        .unwrap_or(ch)
}

/// Price of reading `a` where the pack has `b`, or the reverse.
pub(super) fn substitution_cost(a: char, b: char) -> u32 {
    if a == b {
        0
    } else if base_letter(a) == base_letter(b) {
        DIACRITIC
    } else if LOOKALIKES
        .iter()
        .any(|group| group.contains(a) && group.contains(b))
    {
        LOOKALIKE
    } else {
        2 * LETTER
    }
}

/// Every character `ch` can be confused with, itself included.
pub(super) fn confusable_with(ch: char) -> impl Iterator<Item = char> {
    let related = DIACRITICS
        .iter()
        .chain(&LOOKALIKES)
        .filter(move |group| group.contains(ch))
        .flat_map(|group| group.chars());
    std::iter::once(ch).chain(related.filter(move |&other| other != ch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slips_are_cheap_and_other_letters_keep_the_full_price() {
        assert_eq!(substitution_cost('ę', 'ę'), 0);
        assert_eq!(substitution_cost('e', 'ę'), DIACRITIC);
        assert_eq!(substitution_cost('ż', 'ź'), DIACRITIC);
        assert_eq!(substitution_cost('t', 'ł'), LOOKALIKE);
        assert_eq!(substitution_cost('t', 'l'), 2 * LETTER);
        assert_eq!(substitution_cost('a', 'e'), 2 * LETTER);
        assert_eq!(substitution_cost('ą', 'ę'), 2 * LETTER);
    }

    #[test]
    fn confusable_lists_every_cheap_substitution() {
        let letters: Vec<char> = DIACRITICS
            .iter()
            .chain(&LOOKALIKES)
            .flat_map(|group| group.chars())
            .chain(['b', 'w', '7'])
            .collect();
        for &a in &letters {
            let listed: Vec<char> = confusable_with(a).collect();
            for &b in &letters {
                assert_eq!(
                    listed.contains(&b),
                    substitution_cost(a, b) < 2 * LETTER,
                    "{a} {b}"
                );
            }
        }
    }
}
