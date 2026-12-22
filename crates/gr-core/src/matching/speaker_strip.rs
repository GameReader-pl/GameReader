//! Decides, against the loaded pack, whether the OCR provider's speaker-prefix
//! strip was right.
//!
//! `strip_speaker_prefix` runs in the OCR provider, long before the pack is in
//! reach, so it has to guess from the shape of the text alone. It cannot tell
//! `"Dutch van der Linde! Zabieramy się."` (a speaker label misread by OCR,
//! where `:` came out as `!`) from `"Ale ja nie... Ja nie! Ani trochę!"` (one
//! character talking). Guessing wrong is expensive: the mangled text misses the
//! pack and no audio plays at all.
//!
//! By match time the pack *is* in reach, and it is the authority on what the
//! game can say. So rather than tighten the guess, this asks the pack which
//! reading it recognises and hands the matcher that one. A wrong strip can then
//! no longer cost a subtitle, which is what lets the heuristic upstream stay
//! permissive enough for long character names.
//!
//! The matcher is stateful — `TypewriterMatcher` keeps the observed text across
//! frames and `StartsWithMatcher` tracks what is playing — so this deliberately
//! resolves *before* the matcher runs. The matcher sees one text, once.

use crate::SubtitlesFile;

/// Picks between the stripped and unstripped readings of one detection.
///
/// `stripped` is what the provider produced; `unstripped` is the same line
/// before the speaker-prefix strip. Call only when a strip actually fired —
/// there is nothing to arbitrate otherwise. Returns the reading the pack
/// recognises, preferring `stripped` whenever the two are equally supported,
/// which keeps the previous behaviour as the default and makes this purely
/// additive.
///
/// # Cost
///
/// An exact probe on `stripped` settles the common case (a real speaker label,
/// read cleanly) for the price of one normalized binary search. Beyond that,
/// [`SubtitlesFile::find_by_text_fuzzy_with_score`] scans the whole pack, so
/// `unstripped` — the only reading that can still win — is scored first and a
/// miss ends it there; the second scan runs only when both readings are live
/// candidates.
#[must_use]
pub fn resolve_speaker_strip<'a>(
    stripped: &'a str,
    unstripped: &'a str,
    subtitles: &SubtitlesFile,
    threshold: f64,
) -> &'a str {
    if subtitles.find_by_text(stripped).is_some() {
        return stripped;
    }
    // No exact probe for `unstripped`: `find_by_text_fuzzy_with_score` opens with
    // the same lookup and reports an exact hit as a score of 1.0, which no fuzzy
    // score can beat.
    let Some((unstripped_score, _)) =
        subtitles.find_by_text_fuzzy_with_score(unstripped, threshold)
    else {
        return stripped;
    };
    match subtitles.find_by_text_fuzzy_with_score(stripped, threshold) {
        Some((stripped_score, _)) if stripped_score >= unstripped_score => stripped,
        _ => unstripped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SubtitleEntry, SubtitleId};

    fn pack(lines: &[&str]) -> SubtitlesFile {
        SubtitlesFile::from_entries(
            lines
                .iter()
                .enumerate()
                .map(|(i, text)| SubtitleEntry {
                    id: SubtitleId::new(format!("s{i}")),
                    text: (*text).to_owned(),
                    texts: Default::default(),
                })
                .collect(),
        )
    }

    #[test]
    fn keeps_the_strip_when_the_pack_holds_the_stripped_line() {
        // A real speaker label: the pack stores dialogue without it.
        let subs = pack(&["Zabieramy się stąd."]);
        assert_eq!(
            resolve_speaker_strip(
                "Zabieramy się stąd.",
                "Dutch van der Linde! Zabieramy się stąd.",
                &subs,
                0.85
            ),
            "Zabieramy się stąd."
        );
    }

    #[test]
    fn undoes_the_strip_when_the_pack_holds_the_whole_line() {
        // Not a speaker label at all — the "name" was an opening clause, and
        // the pack proves it by containing the full sentence.
        let whole = "Ale ja nie... Ja nie! Ani trochę!";
        let subs = pack(&[whole]);
        assert_eq!(
            resolve_speaker_strip("Ani trochę!", whole, &subs, 0.85),
            whole
        );
    }

    /// The case that motivated this: OCR garbled a character too, so neither
    /// reading is in the pack verbatim and only the fuzzy score can decide.
    #[test]
    fn undoes_the_strip_on_fuzzy_evidence_when_neither_is_exact() {
        let whole = "Ale ja nie... Ja nie! Ani trochę! Tu... w tej starej głowie już nic nie ma!";
        let subs = pack(&[whole, "Zupełnie inna kwestia."]);
        // `troche` for `trochę` — an exact probe finds nothing either way.
        let ocr_whole =
            "Ale ja nie... Ja nie! Ani troche! Tu... w tej starej głowie już nic nie ma!";
        let ocr_stripped = "Ani troche! Tu... w tej starej głowie już nic nie ma!";
        assert!(subs.find_by_text(ocr_whole).is_none());
        assert!(subs.find_by_text(ocr_stripped).is_none());

        assert_eq!(
            resolve_speaker_strip(ocr_stripped, ocr_whole, &subs, 0.85),
            ocr_whole,
            "the unstripped reading is much closer to the pack line"
        );
    }

    #[test]
    fn keeps_the_strip_when_neither_reading_resembles_the_pack() {
        // Nothing matches: fall back to the provider's reading rather than
        // silently changing behaviour on unmatched text.
        let subs = pack(&["zupełnie co innego"]);
        assert_eq!(
            resolve_speaker_strip("body", "Name! body", &subs, 0.85),
            "body"
        );
    }

    /// A name printed on its own line is folded into the pre-strip reading as
    /// `NAME + dialogue`; a pack holding the bare dialogue keeps the strip.
    #[test]
    fn keeps_a_separate_name_line_strip() {
        let subs = pack(&["Oczywiście, że tak. Złodziejaszek nie stawiał oporu."]);
        assert_eq!(
            resolve_speaker_strip(
                "Oczywiście, że tak. Złodziejaszek nie stawiał oporu.",
                "EDWARD KENWAY Oczywiście, że tak. Złodziejaszek nie stawiał oporu.",
                &subs,
                0.85
            ),
            "Oczywiście, że tak. Złodziejaszek nie stawiał oporu."
        );
    }

    /// The top line of wrapped dialogue can look like a short name. The pack
    /// holds the whole sentence, so the fold is undone.
    #[test]
    fn undoes_a_name_line_strip_that_ate_dialogue() {
        let whole = "Tak to prawda i nic więcej nie powiem.";
        let subs = pack(&[whole, "Zupełnie inna kwestia."]);
        assert_eq!(
            resolve_speaker_strip("i nic więcej nie powiem.", whole, &subs, 0.85),
            whole
        );
    }
}
