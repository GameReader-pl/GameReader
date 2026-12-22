//! Recovers a lowercase `ł` the recognizer scored just behind `t`.
//!
//! PP-OCRv6 reads `ł` as `t` in several game fonts ("znikło" → "znikto"), with
//! `t` at 0.97 or more, so no confidence floor can catch it. The runner-up
//! tells the two apart: a real `t` leaves `ł` a probability around 1e-5, while
//! a misread `ł` keeps 0.003–0.03. The measurements behind
//! [`MIN_RIVAL_RATIO`] are in the crate's `AGENTS.md`.

use crate::charset::Charset;

const CROSSED_L: &str = "ł";
const LOOKALIKE: &str = "t";

/// Smallest `p(ł) / p(t)` at which a winning `t` is read as `ł`.
///
/// A ratio rather than an absolute probability, because it does not depend on
/// how many classes the model's softmax was sliced to.
const MIN_RIVAL_RATIO: f32 = 0.002;

/// The two classes involved, resolved once per decode.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CrossedL {
    crossed: usize,
    lookalike: usize,
}

impl CrossedL {
    /// `None` when the charset lacks either letter, which disables the rule.
    pub(crate) fn for_charset(charset: &Charset) -> Option<Self> {
        let index_of = |wanted: &str| charset.labels().position(|label| label == wanted);
        Some(Self {
            crossed: index_of(CROSSED_L)?,
            lookalike: index_of(LOOKALIKE)?,
        })
    }

    /// Whether the winning class `best` of one timestep is a misread `ł`.
    pub(crate) fn is_misread(self, step: &[f32], best: usize) -> bool {
        best == self.lookalike && step[self.crossed] >= step[self.lookalike] * MIN_RIVAL_RATIO
    }
}

/// Collects decoded labels, restoring misread `ł`s as they arrive.
///
/// Polish has no "łł", and a neighbouring `ł` leaks probability into a real
/// `t` ("żółty", "światło"), so a `t` that touches an `ł` is never replaced.
#[derive(Debug, Default)]
pub(crate) struct LineText {
    text: String,
    /// Whether the last character is an `ł` this type put in place of a `t`.
    restored_last: bool,
}

impl LineText {
    /// Appends `label`; `misread` marks a `t` that looks like an `ł`.
    pub(crate) fn push(&mut self, label: &str, misread: bool) {
        if label == CROSSED_L && self.restored_last {
            self.text.truncate(self.text.len() - CROSSED_L.len());
            self.text.push_str(LOOKALIKE);
        }
        self.restored_last = misread && !self.text.ends_with(CROSSED_L);
        self.text
            .push_str(if self.restored_last { CROSSED_L } else { label });
    }

    pub(crate) fn into_string(self) -> String {
        self.text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(labels: &[(&str, bool)]) -> String {
        let mut text = LineText::default();
        for (label, misread) in labels {
            text.push(label, *misread);
        }
        text.into_string()
    }

    #[test]
    fn a_misread_t_becomes_a_crossed_l() {
        assert_eq!(line(&[("b", false), ("y", false), ("t", true)]), "był");
        assert_eq!(line(&[("b", false), ("y", false), ("t", false)]), "byt");
    }

    #[test]
    fn a_t_beside_a_crossed_l_is_kept() {
        assert_eq!(line(&[("t", true), ("ł", false), ("o", false)]), "tło");
        assert_eq!(line(&[("ó", false), ("ł", false), ("t", true)]), "ółt");
    }

    #[test]
    fn the_threshold_separates_a_misread_from_a_real_t() {
        // Labels: 0 blank, 1 't', 2 'ł'.
        let charset = Charset::from_text("t\nł\n", 0, false).expect("valid charset");
        let rule = CrossedL::for_charset(&charset).expect("both letters present");
        assert!(rule.is_misread(&[0.0, 0.995, 0.0043], 1));
        assert!(!rule.is_misread(&[0.0, 0.999, 0.000_05], 1));
        assert!(!rule.is_misread(&[0.9, 0.05, 0.05], 0), "blank won");
    }

    #[test]
    fn a_charset_without_the_letter_disables_the_rule() {
        let charset = Charset::from_text("t\nl\n", 0, false).expect("valid charset");
        assert!(CrossedL::for_charset(&charset).is_none());
    }
}
