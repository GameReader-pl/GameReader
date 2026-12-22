use super::index::Index;
use super::noisy_lookup::NoisyHit;
use super::rows::Rows;
use super::{normalize, SubtitleEntry, SubtitlesFile};

impl SubtitlesFile {
    /// Finds the entry `text` most plausibly is a reading of, at or above
    /// `threshold` (0.0–1.0). Used by the OCR provider, where an exact match is
    /// too strict: the recognizer drops an ogonek or a space, or reads `ł` as
    /// `t`. Such slips cost little; a different letter costs as much as in
    /// normalized Indel similarity (rapidfuzz), so short lines survive a lost
    /// diacritic without matching other words. Text is normalized (case,
    /// punctuation and whitespace) on both sides before scoring.
    ///
    /// Returns `None` when two different lines explain the reading equally well
    /// and neither would pass on plain similarity: `mąz` is as close to `maz`
    /// as to `mąż`, and silence is better than the wrong line.
    pub fn find_by_text_fuzzy(&self, text: &str, threshold: f64) -> Option<&SubtitleEntry> {
        self.find_by_text_fuzzy_with_score(text, threshold)
            .map(|(_, entry)| entry)
    }

    /// Like [`Self::find_by_text_fuzzy`] but also returns the winning score
    /// (0.0–1.0), which is never below the plain Indel similarity. The session
    /// pump logs it as `fuzzy_score`.
    pub fn find_by_text_fuzzy_with_score(
        &self,
        text: &str,
        threshold: f64,
    ) -> Option<(f64, &SubtitleEntry)> {
        let needle: Vec<char> = normalize(text).chars().collect();
        if needle.is_empty() {
            return None;
        }

        match &self.index {
            Index::Compact(alphabet, rows) => {
                let encoded = alphabet.encode(needle.iter().copied());
                self.whole_text(rows, &encoded, text, || {
                    rows.noisy_lookup(alphabet, &needle, threshold)
                })
            }
            Index::Unicode(rows) => self.whole_text(rows, &needle, text, || {
                rows.noisy_lookup(&needle, threshold)
            }),
        }
    }

    fn whole_text<T: Ord>(
        &self,
        rows: &Rows<T>,
        needle: &[T],
        text: &str,
        noisy: impl FnOnce() -> Option<NoisyHit>,
    ) -> Option<(f64, &SubtitleEntry)> {
        if let Some(index) = self.resolve_exact(rows.exact_group(needle), text) {
            return Some((1.0, &self.entries[index]));
        }
        let NoisyHit { score, row } = noisy()?;
        // Equal normalized lines share a score. Settle punctuation collisions
        // using the raw reading, just as on the exact path.
        let group = rows.exact_group(rows.get(row));
        let index = self.resolve_exact(group, text)?;
        Some((score, &self.entries[index]))
    }
}
