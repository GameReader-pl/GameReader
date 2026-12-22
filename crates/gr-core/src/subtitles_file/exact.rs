use super::index::Index;
use super::{normalize, SubtitleEntry, SubtitlesFile};

impl SubtitlesFile {
    /// Finds the entry whose text matches `text` **exactly**, ignoring case and
    /// collapsing surrounding/internal whitespace. Used by the HOOK provider,
    /// which reads the game's own subtitle buffer and therefore emits text that
    /// is character-for-character correct — an exact match is both sufficient
    /// and the safest (no false positives). OCR sessions use
    /// [`Self::find_by_text_fuzzy`] instead.
    pub fn find_by_text(&self, text: &str) -> Option<&SubtitleEntry> {
        let needle = normalize(text);
        if needle.is_empty() {
            return None;
        }

        let index = match &self.index {
            Index::Compact(alphabet, rows) => {
                self.resolve_exact(rows.exact_group(&alphabet.encode(needle.chars())), text)
            }
            Index::Unicode(rows) => {
                self.resolve_exact(rows.exact_group(&needle.chars().collect::<Vec<_>>()), text)
            }
        }?;
        self.entries.get(index)
    }

    /// Resolves an exact-match group against the **raw** `text`, punctuation
    /// included, and returns the winning index into [`Self::entries`].
    ///
    /// [`normalize`] drops punctuation on purpose — it is the noisiest part of
    /// OCR output, and matching on words is what makes the scan robust. The
    /// cost is that lines differing only in punctuation become one needle, and
    /// the lower-index one would win every time, leaving the other unreachable
    /// by any input. The raw texts are the only signal that separates them, so
    /// they decide — but only for the rare group of more than one.
    ///
    /// Scoring runs over [`fold_confusables`], not the raw code points: the
    /// recognizer reads `„Przymknij się, co?”.` as `Przymknij się, co?".`,
    /// dropping the opening quote and flattening the closing one. Against the
    /// raw text that reading scores *worse* against its own entry (0.93) than
    /// against the unquoted line beside it (0.95), so the tie-break would pick
    /// the wrong recording — the opposite of its purpose.
    ///
    /// A group of one (the overwhelming case) returns immediately, so the
    /// common path costs exactly what the old lowest-index short-circuit did.
    pub(super) fn resolve_exact(
        &self,
        mut group: impl Iterator<Item = usize>,
        text: &str,
    ) -> Option<usize> {
        let first = group.next()?;
        let Some(second) = group.next() else {
            return Some(first);
        };
        let needle: Vec<char> = fold_confusables(text).collect();
        let scorer = gr_rapidfuzz::distance::CachedIndel::new(&needle);
        let mut best: Option<(f64, usize)> = None;
        for index in [first, second].into_iter().chain(group) {
            let hay: Vec<char> = fold_confusables(&self.entries[index].text).collect();
            let score = scorer.normalized_similarity(&hay, 0.0);
            // Strict `>` with an ascending group means ties resolve to
            // the lowest index, as everywhere else in this file.
            if best.is_none_or(|(best_score, _)| score > best_score) {
                best = Some((score, index));
            }
        }
        best.map(|(_, index)| index)
    }
}

/// Folds glyph classes the recognizer routinely confuses down to one
/// representative each, keeping punctuation *shape* while discarding which
/// exact code point was read.
///
/// Used only by the exact-group tie-break, which is the one place that must
/// compare punctuation at all — [`normalize`] deliberately discards it. Quote
/// marks are the case that matters: OCR drops the Polish opening `„` and reads
/// the closing `”` as `"`, so comparing raw code points punishes a quoted entry
/// against its own reading.
fn fold_confusables(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().map(|c| match c {
        '„' | '“' | '”' | '‟' | '«' | '»' | '‹' | '›' => '"',
        '‚' | '‘' | '’' | '`' | '´' => '\'',
        '–' | '—' | '‑' | '−' => '-',
        c => c,
    })
}
