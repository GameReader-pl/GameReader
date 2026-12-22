//! Tail tolerance for recognising a page of the entry that is already playing.
//!
//! A capture region often overhangs the subtitle: a HUD label, a licence plate
//! or a watermark is read as a few extra characters glued onto the caption's
//! end. Those characters belong to no pack entry, so they lower the alignment
//! score of an otherwise exact page below the match floor. The pack scan
//! already admits trailing content; this lets the continuation check do the
//! same, within tight limits so the remaining text still proves the page.

/// Most whole trailing tokens that may be set aside.
const MAX_TRAILING_TOKENS: usize = 2;

/// Largest share of the detection the set-aside tail may make up.
const MAX_TRAILING_SHARE: f64 = 0.25;

/// Fewest characters the remaining text must keep — the same order of proof
/// that lets a detection align anywhere in an entry.
const MIN_TRIMMED_CHARS: usize = 20;

/// Prefixes of the normalized `needle` that leave off its last one, then last
/// two, whole tokens, nearest cut first. Yields nothing once a cut would set
/// aside too large a share or leave too little text.
pub(crate) fn without_trailing_tokens(needle: &[char]) -> impl Iterator<Item = &[char]> {
    let max_removed = (needle.len() as f64 * MAX_TRAILING_SHARE) as usize;
    needle
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, c)| **c == ' ')
        .map(|(cut, _)| cut)
        .take(MAX_TRAILING_TOKENS)
        .take_while(move |&cut| cut >= MIN_TRIMMED_CHARS && needle.len() - cut <= max_removed)
        .map(move |cut| &needle[..cut])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trims(text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        without_trailing_tokens(&chars)
            .map(|trimmed| trimmed.iter().collect())
            .collect()
    }

    #[test]
    fn drops_one_then_two_trailing_tokens() {
        assert_eq!(
            trims("zamknij brame wszyscy beda bezpieczni hud xy"),
            [
                "zamknij brame wszyscy beda bezpieczni hud",
                "zamknij brame wszyscy beda bezpieczni"
            ]
        );
    }

    #[test]
    fn single_junk_token_yields_one_cut() {
        assert_eq!(
            trims("zamknij brame wszyscy beda bezpieczni xyzabc"),
            ["zamknij brame wszyscy beda bezpieczni"]
        );
    }

    #[test]
    fn a_tail_over_a_quarter_of_the_text_is_not_set_aside() {
        assert!(trims("zamknij brame wszyscy beda bezpieczni wyjatkowodlugiesloweczko").is_empty());
        assert_eq!(
            trims("zamknij brame wszyscy beda bezpieczni co teraz zrobimy"),
            ["zamknij brame wszyscy beda bezpieczni co teraz"]
        );
    }

    #[test]
    fn keeps_enough_text_to_prove_the_page() {
        assert!(trims("kilka slow a b").is_empty());
    }

    #[test]
    fn a_detection_without_spaces_has_no_cut() {
        assert!(trims("jednosloweczkowykrzyczacyzapis").is_empty());
    }
}
