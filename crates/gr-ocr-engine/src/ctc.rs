//! Greedy CTC decoding.
//!
//! PP-OCR recognizers emit `[N, T, C]` post-softmax probabilities. Decoding is
//! the standard best-path collapse: take the arg-max class at each timestep,
//! drop repeats of the previous class, drop blanks, and average the winning
//! probabilities over the timesteps that actually contributed a character.
//!
//! One departure from best-path: a `t` whose runner-up shows it is really an
//! `ł` is emitted as `ł` (see `crossed_l`).

use crate::charset::Charset;
use crate::crossed_l::{CrossedL, LineText};
use crate::error::{EngineError, EngineResult};
use crate::tensor::TensorView;

/// One decoded line: its text and mean per-character confidence.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedLine {
    /// The recognized text.
    pub text: String,
    /// Mean probability across the timesteps that emitted a character, or `0.0`
    /// for an empty line.
    pub confidence: f32,
}

/// Decodes a `[N, T, C]` probability tensor against a charset.
#[derive(Debug, Clone, Copy)]
pub struct CtcDecode;

impl CtcDecode {
    /// Decodes every row of `logits`, returning one entry per batch item.
    ///
    /// `logits` must be `[N, T, C]` with `C == charset.len()`. PP-OCR applies
    /// softmax inside the graph, so values are treated as probabilities; the
    /// arg-max is unaffected either way and only `confidence` depends on it.
    ///
    /// # Errors
    /// Returns [`EngineError::OutputShape`] if the tensor is not rank 3 or its
    /// class count disagrees with the charset.
    pub fn decode(logits: &TensorView<'_>, charset: &Charset) -> EngineResult<Vec<DecodedLine>> {
        let shape = logits.shape();
        if shape.rank() != 3 {
            return Err(EngineError::OutputShape(format!(
                "recognizer output {shape} is not [N, T, C]"
            )));
        }
        let (batch, steps, classes) = (
            shape.dim(0).unwrap_or(0),
            shape.dim(1).unwrap_or(0),
            shape.dim(2).unwrap_or(0),
        );
        if classes != charset.len() {
            return Err(EngineError::OutputShape(format!(
                "recognizer emits {classes} classes but the charset has {} labels — \
                 model and keys.txt disagree",
                charset.len()
            )));
        }

        let data = logits.data();
        let crossed_l = CrossedL::for_charset(charset);
        let mut out = Vec::with_capacity(batch);
        for n in 0..batch {
            out.push(Self::decode_one(
                &data[n * steps * classes..(n + 1) * steps * classes],
                classes,
                charset,
                crossed_l,
            ));
        }
        Ok(out)
    }

    fn decode_one(
        row: &[f32],
        classes: usize,
        charset: &Charset,
        crossed_l: Option<CrossedL>,
    ) -> DecodedLine {
        let blank = charset.blank_index();
        let mut text = LineText::default();
        let mut score_sum = 0.0_f32;
        let mut emitted = 0_usize;
        let mut previous = usize::MAX;

        for step in row.chunks_exact(classes) {
            let (best, prob) = arg_max(step);

            // Collapse repeats first, then drop blanks — a repeat separated by a
            // blank is two distinct characters, which is the whole point of CTC.
            if best != previous && best != blank {
                if let Some(label) = charset.label(best) {
                    let misread = crossed_l.is_some_and(|rule| rule.is_misread(step, best));
                    text.push(label, misread);
                    score_sum += prob;
                    emitted += 1;
                }
            }
            previous = best;
        }

        let confidence = if emitted == 0 {
            0.0
        } else {
            score_sum / emitted as f32
        };
        DecodedLine {
            text: text.into_string(),
            confidence,
        }
    }
}

/// Lanes the max reduction keeps in flight. Eight `f32`s is one AVX register;
/// on a machine without AVX the loop still unrolls to two SSE registers.
const ARGMAX_LANES: usize = 8;

/// Index and value of the largest element. Ties go to the lowest index, matching
/// numpy's `argmax` — which is what PaddleOCR's `CTCLabelDecode` does.
///
/// Deliberately two passes. A single-pass argmax has to carry the winning
/// *index* through the loop, and that dependency keeps it scalar at roughly one
/// element per cycle; a pure max reduction over independent lanes vectorizes,
/// and the index scan that follows re-reads a row already resident in cache. A
/// PP-OCR recognizer emits >10,000 classes per timestep and ~80 timesteps per
/// line, so this loop sees several million elements per frame.
///
/// NaNs are ignored rather than propagated, exactly as the scalar `>` compare
/// this replaces did: `NaN > lane` is false, so a NaN never becomes the max and
/// never matches in the index scan.
fn arg_max(values: &[f32]) -> (usize, f32) {
    let mut lanes = [f32::NEG_INFINITY; ARGMAX_LANES];
    let (chunks, remainder) = values.as_chunks::<ARGMAX_LANES>();
    for chunk in chunks {
        for (lane, v) in lanes.iter_mut().zip(chunk) {
            if *v > *lane {
                *lane = *v;
            }
        }
    }

    let mut best_value = f32::NEG_INFINITY;
    for v in lanes.iter().chain(remainder) {
        if *v > best_value {
            best_value = *v;
        }
    }

    // A scalar `position` branches for each class. Check whole blocks with a
    // non-short-circuiting reduction so LLVM can vectorize the comparisons;
    // only the winning block needs a scalar search to preserve first-index ties.
    let (blocks, tail) = values.as_chunks::<16>();
    for (i, block) in blocks.iter().enumerate() {
        if block
            .iter()
            .fold(false, |found, value| found | (*value == best_value))
        {
            let within = block
                .iter()
                .position(|value| *value == best_value)
                .expect("the matching block contains the maximum");
            return (i * 16 + within, best_value);
        }
    }
    let best = tail
        .iter()
        .position(|v| *v == best_value)
        .map(|i| blocks.len() * 16 + i)
        .unwrap_or_default();
    (best, best_value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tensor::Shape;

    /// Labels: 0 blank, 1 'a', 2 'b', 3 'c', 4 ' '.
    fn charset() -> Charset {
        Charset::from_text("a\nb\nc\n", 0, true).expect("valid charset")
    }

    /// Builds `[1, T, C]` from per-step one-hot-ish class/probability pairs.
    fn logits(steps: &[(usize, f32)], classes: usize) -> (Vec<f32>, Shape) {
        let mut data = vec![0.0_f32; steps.len() * classes];
        for (t, (class, prob)) in steps.iter().enumerate() {
            data[t * classes + class] = *prob;
        }
        let shape = Shape::new(&[1, steps.len() as i32, classes as i32]).expect("valid shape");
        (data, shape)
    }

    fn decode(steps: &[(usize, f32)]) -> DecodedLine {
        let cs = charset();
        let (data, shape) = logits(steps, cs.len());
        let view = TensorView::new(&data, shape).expect("matching lengths");
        CtcDecode::decode(&view, &cs)
            .expect("decodes")
            .pop()
            .expect("one row")
    }

    #[test]
    fn collapses_repeats_and_drops_blanks() {
        // a a _ b -> "ab"
        let line = decode(&[(1, 0.9), (1, 0.8), (0, 0.99), (2, 0.7)]);
        assert_eq!(line.text, "ab");
    }

    #[test]
    fn a_blank_between_repeats_yields_two_characters() {
        // a _ a -> "aa"; this is the case that separates CTC from naive dedup.
        let line = decode(&[(1, 0.9), (0, 0.99), (1, 0.9)]);
        assert_eq!(line.text, "aa");
    }

    #[test]
    fn confidence_averages_only_emitting_timesteps() {
        // Emits at 0.9 and 0.7; the 0.99 blank must not drag the mean up.
        let line = decode(&[(1, 0.9), (0, 0.99), (2, 0.7)]);
        assert_eq!(line.text, "ab");
        assert!(
            (line.confidence - 0.8).abs() < 1e-6,
            "expected 0.8, got {}",
            line.confidence
        );
    }

    #[test]
    fn an_all_blank_row_decodes_to_empty_with_zero_confidence() {
        let line = decode(&[(0, 0.99), (0, 0.98)]);
        assert_eq!(line.text, "");
        assert_eq!(line.confidence, 0.0);
    }

    #[test]
    fn the_appended_space_label_decodes_to_a_space() {
        let line = decode(&[(1, 0.9), (4, 0.8), (2, 0.7)]);
        assert_eq!(line.text, "a b");
    }

    #[test]
    fn a_t_with_a_crossed_l_runner_up_decodes_to_the_crossed_l() {
        // Labels: 0 blank, 1 't', 2 'ł', 3 'o'.
        let cs = Charset::from_text("t\nł\no\n", 0, false).expect("valid charset");
        let read = |rival: f32| {
            let data = [
                0.0, 0.99, rival, 0.0, 0.0, 0.99, 0.0, 0.0, 0.0, 0.0, 0.0, 0.9,
            ];
            let shape = Shape::new(&[1, 3, 4]).expect("valid shape");
            let view = TensorView::new(&data, shape).expect("matching lengths");
            CtcDecode::decode(&view, &cs).expect("decodes").remove(0)
        };
        assert_eq!(read(0.004).text, "ło");
        assert_eq!(read(0.0001).text, "to");
        assert_eq!(read(0.004).confidence, read(0.0001).confidence);
    }

    #[test]
    fn every_batch_row_is_decoded_independently() {
        let cs = charset();
        let classes = cs.len();
        // Row 0: "a", row 1: "b".
        let mut data = vec![0.0_f32; 2 * 2 * classes];
        data[1] = 0.9; // n=0, t=0, class 1
        data[classes] = 0.9; // n=0, t=1, class 0 (blank)
        data[2 * classes + 2] = 0.8; // n=1, t=0, class 2
        data[3 * classes] = 0.9; // n=1, t=1, blank
        let shape = Shape::new(&[2, 2, classes as i32]).expect("valid shape");
        let view = TensorView::new(&data, shape).expect("matching lengths");
        let lines = CtcDecode::decode(&view, &cs).expect("decodes");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "a");
        assert_eq!(lines[1].text, "b");
    }

    #[test]
    fn a_class_count_mismatch_is_reported_rather_than_mis_decoded() {
        let cs = charset();
        let shape = Shape::new(&[1, 2, 99]).expect("valid shape");
        let data = vec![0.0_f32; 2 * 99];
        let view = TensorView::new(&data, shape).expect("matching lengths");
        let err = CtcDecode::decode(&view, &cs).expect_err("mismatch is fatal");
        assert!(matches!(err, EngineError::OutputShape(_)));
    }

    #[test]
    fn a_non_rank_3_tensor_is_rejected() {
        let cs = charset();
        let shape = Shape::new(&[1, 2]).expect("valid shape");
        let data = vec![0.0_f32; 2];
        let view = TensorView::new(&data, shape).expect("matching lengths");
        assert!(CtcDecode::decode(&view, &cs).is_err());
    }

    #[test]
    fn arg_max_breaks_ties_toward_the_lowest_index() {
        assert_eq!(arg_max(&[0.5, 0.5, 0.1]), (0, 0.5));
    }

    #[test]
    fn arg_max_agrees_with_a_scalar_scan_across_the_lane_boundary() {
        /// The obvious one-pass argmax, kept here as the oracle.
        fn scalar(values: &[f32]) -> (usize, f32) {
            let mut best = 0_usize;
            let mut best_value = f32::NEG_INFINITY;
            for (i, v) in values.iter().enumerate() {
                if *v > best_value {
                    best_value = *v;
                    best = i;
                }
            }
            (best, best_value)
        }

        // Lengths either side of ARGMAX_LANES so both the vector body and the
        // remainder carry the winner in turn.
        for len in 0..40_usize {
            for winner in 0..len.max(1) {
                let mut values: Vec<f32> = (0..len).map(|i| i as f32 * 0.001).collect();
                if winner < len {
                    values[winner] = 9.0;
                }
                assert_eq!(
                    arg_max(&values),
                    scalar(&values),
                    "len {len} winner {winner}"
                );
            }
        }
    }

    #[test]
    fn arg_max_ignores_nans_rather_than_letting_them_win() {
        assert_eq!(arg_max(&[0.1, f32::NAN, 0.7, f32::NAN]), (2, 0.7));
        // A row that is nothing but NaN has no winner; index 0 with the
        // sentinel is what the scalar compare produced too.
        let all_nan = [f32::NAN; 12];
        let (index, value) = arg_max(&all_nan);
        assert_eq!(index, 0);
        assert_eq!(value, f32::NEG_INFINITY);
    }

    #[test]
    fn arg_max_of_an_empty_row_is_the_sentinel() {
        assert_eq!(arg_max(&[]), (0, f32::NEG_INFINITY));
    }

    #[test]
    fn arg_max_keeps_the_first_tie_across_search_blocks_and_the_tail() {
        let mut values = vec![0.1; 51];
        for winner in [50, 48, 47, 32, 31, 16, 15, 0] {
            values[winner] = 0.9;
            assert_eq!(arg_max(&values), (winner, 0.9));
        }
    }

    #[test]
    fn arg_max_preserves_infinite_and_nan_only_block_semantics() {
        let mut values = vec![f32::NAN; 51];
        assert_eq!(arg_max(&values), (0, f32::NEG_INFINITY));
        values[50] = f32::NEG_INFINITY;
        assert_eq!(arg_max(&values), (50, f32::NEG_INFINITY));
        values[31] = f32::INFINITY;
        values[48] = f32::INFINITY;
        assert_eq!(arg_max(&values), (31, f32::INFINITY));
    }

    #[test]
    fn arg_max_matches_a_scalar_oracle_on_model_sized_rows() {
        let mut seed = 17_u32;
        for len in [1, 15, 16, 17, 31, 32, 33, 18_710] {
            for _ in 0..32 {
                let values: Vec<_> = (0..len)
                    .map(|_| {
                        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        f32::from_bits(seed)
                    })
                    .collect();
                let maximum =
                    values.iter().copied().fold(
                        f32::NEG_INFINITY,
                        |a, b| {
                            if b > a {
                                b
                            } else {
                                a
                            }
                        },
                    );
                let first = values.iter().position(|v| *v == maximum).unwrap_or(0);
                assert_eq!(arg_max(&values), (first, maximum));
            }
        }
    }
}
