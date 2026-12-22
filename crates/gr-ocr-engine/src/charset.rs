//! The recognizer's label table.
//!
//! PaddleOCR builds its CTC label list as `['blank'] + dict + [' ']`
//! (`CTCLabelDecode::add_special_char` prepends the blank;
//! `BaseRecLabelDecode` appends the space when `use_space_char` is set). The
//! file on disk holds only the middle part — one entry per line — so this type
//! owns reconstructing the two synthetic labels around it.

use std::path::Path;

use crate::error::{EngineError, EngineResult};

/// A CTC label table: index → output string.
///
/// The labels are stored flattened — one `String` holding every label
/// back to back, plus a `bounds` table where label `i` is
/// `text[bounds[i]..bounds[i + 1]]`. A `Vec<String>` is the obvious
/// representation and the wrong one here: the full multilingual PP-OCR
/// dictionary is 18,708 entries averaging about three bytes, so per-label
/// `String`s over it spend roughly 1 MB of heap and 18,708 allocations on
/// ~56 KB of text. Flattened it is two allocations and ~131 KB (text plus the
/// 4-byte offset table), and `label` stays a pair of index reads. The shipped
/// Polish and English model set is 142 entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Charset {
    /// Every label concatenated. Index 0 is the blank (empty); the trailing
    /// space is appended when configured.
    text: String,
    /// `bounds.len()` is the label count plus one; `bounds[0]` is always 0.
    bounds: Vec<u32>,
    blank_index: usize,
}

impl Charset {
    /// Reads a charset file: one entry per line, UTF-8, in CTC label order and
    /// excluding both the blank and the trailing space.
    ///
    /// A trailing newline is ignored, but a genuinely blank line in the middle
    /// is preserved — some PaddleOCR dictionaries encode the space that way.
    ///
    /// # Errors
    /// Returns [`EngineError::Charset`] if the file cannot be read or is empty.
    pub fn load(path: &Path, blank_index: usize, has_space_char: bool) -> EngineResult<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| EngineError::Charset(format!("{}: {e}", path.display())))?;
        Self::from_text(&text, blank_index, has_space_char).map_err(|e| match e {
            EngineError::Charset(what) => {
                EngineError::Charset(format!("{}: {what}", path.display()))
            }
            other => other,
        })
    }

    /// Builds a charset from the contents of a charset file.
    ///
    /// # Errors
    /// Returns [`EngineError::Charset`] if no entries are present or
    /// `blank_index` falls outside the resulting table.
    pub fn from_text(text: &str, blank_index: usize, has_space_char: bool) -> EngineResult<Self> {
        // Strip one trailing line ending only, CRLF included — otherwise a CRLF
        // file leaves a stray `\r` on its last entry, since `lines()` only
        // strips `\r` when it is followed by `\n`.
        let body = match text.strip_suffix('\n') {
            Some(without_lf) => without_lf.strip_suffix('\r').unwrap_or(without_lf),
            None => text,
        };
        let entries: Vec<&str> = body.lines().collect();
        if entries.is_empty() {
            return Err(EngineError::Charset("no entries".into()));
        }

        // Assemble every non-blank label first — dict entries, then the
        // optional trailing space — and insert the blank at `blank_index`
        // afterwards. Inserting (rather than prepending then overwriting a
        // slot) is what keeps every other index aligned with the model's
        // class order: the model's non-blank classes are the dict entries in
        // order, with the blank class spliced in at its own position.
        let mut labels: Vec<&str> = Vec::with_capacity(entries.len() + 2);
        labels.extend_from_slice(&entries);
        if has_space_char {
            labels.push(" ");
        }

        if blank_index > labels.len() {
            return Err(EngineError::Charset(format!(
                "blank_index {blank_index} is outside a {}-label table",
                labels.len() + 1
            )));
        }
        labels.insert(blank_index, ""); // the blank, which never reaches the output

        let total: usize = labels.iter().map(|l| l.len()).sum();
        if u32::try_from(total).is_err() {
            return Err(EngineError::Charset(format!(
                "{total} bytes of labels exceeds the 4 GiB the offset table addresses"
            )));
        }

        let mut text = String::with_capacity(total);
        let mut bounds = Vec::with_capacity(labels.len() + 1);
        bounds.push(0);
        for label in labels {
            text.push_str(label);
            bounds.push(text.len() as u32);
        }

        Ok(Self {
            text,
            bounds,
            blank_index,
        })
    }

    /// Number of labels, including the blank and any appended space. This must
    /// equal the recognizer's output channel count.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bounds.len().saturating_sub(1)
    }

    /// Whether the table is empty. Never true for a constructed `Charset`.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The CTC blank label index.
    #[must_use]
    pub fn blank_index(&self) -> usize {
        self.blank_index
    }

    /// The string emitted for `index`, or `None` when out of range.
    #[must_use]
    pub fn label(&self, index: usize) -> Option<&str> {
        let end = *self.bounds.get(index + 1)? as usize;
        let start = self.bounds[index] as usize;
        // Bounds always land on label boundaries, which are char boundaries.
        self.text.get(start..end)
    }

    /// Every label in index order.
    pub fn labels(&self) -> impl Iterator<Item = &str> {
        (0..self.len()).filter_map(|i| self.label(i))
    }

    /// Whether every character in `text` can be produced by this charset.
    /// Used by tests and tooling to catch a model/language mismatch early.
    #[must_use]
    pub fn covers(&self, text: &str) -> bool {
        let mut buf = [0_u8; 4];
        text.chars().all(|c| {
            let needle: &str = c.encode_utf8(&mut buf);
            self.labels().any(|label| label == needle)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn charset(entries: &str, space: bool) -> Charset {
        Charset::from_text(entries, 0, space).expect("valid charset")
    }

    #[test]
    fn blank_is_prepended_and_space_appended() {
        let cs = charset("a\nb\nc\n", true);
        assert_eq!(cs.len(), 5);
        assert_eq!(cs.label(0), Some(""));
        assert_eq!(cs.label(1), Some("a"));
        assert_eq!(cs.label(3), Some("c"));
        assert_eq!(cs.label(4), Some(" "));
        assert_eq!(cs.label(5), None);
        assert_eq!(cs.blank_index(), 0);
    }

    #[test]
    fn space_is_omitted_when_not_configured() {
        let cs = charset("a\nb\n", false);
        assert_eq!(cs.len(), 3);
        assert_eq!(cs.label(2), Some("b"));
    }

    #[test]
    fn only_one_trailing_newline_is_stripped() {
        // A blank line in the middle is a real entry in some PaddleOCR dicts.
        let cs = charset("a\n\nb\n", false);
        assert_eq!(cs.len(), 4);
        assert_eq!(cs.label(2), Some(""));
    }

    #[test]
    fn crlf_files_parse_the_same_as_lf() {
        let lf = charset("a\nb\n", true);
        let crlf = charset("a\r\nb\r\n", true);
        assert_eq!(lf, crlf);
    }

    #[test]
    fn multi_character_entries_are_preserved() {
        let cs = charset("ss\nae\n", false);
        assert_eq!(cs.label(1), Some("ss"));
    }

    #[test]
    fn empty_input_is_rejected() {
        assert!(matches!(
            Charset::from_text("", 0, true),
            Err(EngineError::Charset(_))
        ));
    }

    #[test]
    fn multi_byte_labels_survive_the_flattening() {
        // The offset table is in bytes, so a charset of anything but ASCII is
        // where a slicing mistake would show up as a panic or mojibake. Real
        // PP-OCR dictionaries are mostly CJK.
        let cs = charset("ź\nę\n中\n한\nss\n", true);
        assert_eq!(cs.len(), 7);
        assert_eq!(cs.label(1), Some("ź"));
        assert_eq!(cs.label(2), Some("ę"));
        assert_eq!(cs.label(3), Some("中"));
        assert_eq!(cs.label(4), Some("한"));
        assert_eq!(cs.label(5), Some("ss"));
        assert_eq!(cs.label(6), Some(" "));
        assert_eq!(cs.label(7), None);
        assert!(cs.covers("中한ź"));
        assert!(!cs.covers("中x"));
    }

    #[test]
    fn labels_enumerates_the_whole_table_in_order() {
        let cs = charset("a\nb\n", true);
        assert_eq!(cs.labels().collect::<Vec<_>>(), vec!["", "a", "b", " "]);
    }

    #[test]
    fn a_non_zero_blank_index_splices_the_blank_in_without_shifting_entries() {
        // Not what PaddleOCR emits, but supported rather than silently
        // mis-decoded. The blank slot must be empty and every entry either
        // side of it must keep its own class index — none may be dropped or
        // aliased to a neighbour.
        let cs = Charset::from_text("a\nb\nc\n", 2, false).expect("valid charset");
        assert_eq!(cs.blank_index(), 2);
        assert_eq!(cs.label(0), Some("a"));
        assert_eq!(cs.label(1), Some("b"), "must not be aliased to 'a'");
        assert_eq!(cs.label(2), Some(""), "the blank slot is emptied");
        assert_eq!(cs.label(3), Some("c"));
        assert_eq!(cs.len(), 4, "the table is not resized");
    }

    #[test]
    fn out_of_range_blank_index_is_rejected() {
        assert!(matches!(
            Charset::from_text("a\nb\n", 99, false),
            Err(EngineError::Charset(_))
        ));
    }

    #[test]
    fn covers_reports_language_support() {
        let polish = charset("W\ne\nź\nl\ni\nm\nu\nz\nyn\nę\n", false);
        assert!(polish.covers("Weź"));
        assert!(!polish.covers("Weźż"));
    }
}
