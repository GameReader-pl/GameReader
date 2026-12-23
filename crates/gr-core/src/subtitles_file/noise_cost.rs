//! Weighted edit distance between a reading and a pack line.

use super::lost_fragment::differs_by_a_fragment;
use super::ocr_confusion::{substitution_cost, LETTER, SPACE};
use super::word_check::{is_cut_in_the_last_word, says_the_same};

/// Largest cost two lines of `total_len` characters together may have and
/// still reach `threshold`.
pub(super) fn budget(total_len: usize, threshold: f64) -> u32 {
    // The epsilon keeps a line sitting exactly on the threshold.
    ((1.0 - threshold) * f64::from(LETTER) * total_len as f64 + 1e-9).max(0.0) as u32
}

/// Cost as a similarity in `0.0..=1.0`, on the scale of normalized Indel. With
/// no cheap slips involved the two are equal.
pub(super) fn similarity(cost: u32, total_len: usize) -> f64 {
    if total_len == 0 {
        return 1.0;
    }
    1.0 - f64::from(cost) / (f64::from(LETTER) * total_len as f64)
}

/// Cheapest way to turn `reading` into `line`, or `None` above `budget`.
pub(super) fn noise_cost(reading: &[char], line: &[char], budget: u32) -> Option<u32> {
    let edits = edit_cost(reading, line, budget);
    let slips = slip_cost(reading, line).filter(|&cost| cost <= budget);
    match (edits, slips) {
        (Some(edits), Some(slips)) => Some(edits.min(slips)),
        (cost, None) | (None, cost) => cost,
    }
}

/// Cost when every letter is present and only shapes and spaces differ.
///
/// Spaces are cheap here and nowhere else. If they were cheap next to a missing
/// letter too, a whole missing word would get a discount and "to dla mnie"
/// would pass for "to nie dla mnie".
fn slip_cost(reading: &[char], line: &[char]) -> Option<u32> {
    let (mut read, mut expected) = (reading, line);
    let mut cost = 0;
    loop {
        match (read, expected) {
            ([], []) => return Some(cost),
            ([a, read_rest @ ..], [b, expected_rest @ ..]) if (*a == ' ') == (*b == ' ') => {
                if !is_slip(*a, *b) {
                    return None;
                }
                cost += substitution_cost(*a, *b);
                (read, expected) = (read_rest, expected_rest);
            }
            ([' ', rest @ ..], _) => {
                cost += SPACE;
                read = rest;
            }
            (_, [' ', rest @ ..]) => {
                cost += SPACE;
                expected = rest;
            }
            _ => return None,
        }
    }
}

/// Weighted edit distance in which a gap always costs a full character.
fn edit_cost(reading: &[char], line: &[char], budget: u32) -> Option<u32> {
    let mut row: Vec<u32> = (0..=line.len() as u32).map(|i| i * LETTER).collect();
    for &read in reading {
        let mut diagonal = row[0];
        row[0] += LETTER;
        let mut cheapest = row[0];
        for (i, &ch) in line.iter().enumerate() {
            let above = row[i + 1];
            row[i + 1] = (diagonal + substitution_cost(read, ch))
                .min(above + LETTER)
                .min(row[i] + LETTER);
            diagonal = above;
            cheapest = cheapest.min(row[i + 1]);
        }
        if cheapest > budget {
            return None;
        }
    }
    row.last().copied().filter(|&cost| cost <= budget)
}

/// Whether `a` and `b` are the same letter or are drawn almost alike.
pub(super) fn is_slip(a: char, b: char) -> bool {
    substitution_cost(a, b) < 2 * LETTER
}

/// Whether `reading` is `line` as the recognizer could have garbled it.
pub(crate) fn is_noisy_reading_of(reading: &[char], line: &[char], threshold: f64) -> bool {
    noise_cost(reading, line, budget(reading.len() + line.len(), threshold)).is_some()
        && is_the_same_line(reading, line)
}

/// Whether what differs is a misreading and not another sentence. Similarity
/// says how much differs; this says whether the recognizer could have done it,
/// or the pack stores the line with its end cut off.
pub(super) fn is_the_same_line(reading: &[char], line: &[char]) -> bool {
    says_the_same(reading, line)
        || is_cut_in_the_last_word(reading, line)
        || differs_by_a_fragment(reading, line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(reading: &str, line: &str) -> f64 {
        let reading: Vec<char> = reading.chars().collect();
        let line: Vec<char> = line.chars().collect();
        let cost = noise_cost(&reading, &line, u32::MAX).expect("no budget");
        similarity(cost, reading.len() + line.len())
    }

    #[test]
    fn equals_normalized_indel_when_no_slip_is_cheap() {
        for (a, b) in [("dom", "tom"), ("czekaj", "czeka"), ("kowal", "krowa")] {
            let (x, y): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
            let indel = gr_rapidfuzz::distance::indel_normalized_similarity(&x, &y, 0.0);
            assert!((score(a, b) - indel).abs() < 1e-9, "{a} {b}");
        }
    }

    #[test]
    fn lost_diacritics_and_spaces_cost_less_than_letters() {
        assert_eq!(score("beda", "będą"), 1.0 - 2.0 / 32.0);
        assert_eq!(score("byt", "był"), 1.0 - 2.0 / 24.0);
        assert_eq!(score("coto", "co to"), 1.0 - 1.0 / 36.0);
    }

    #[test]
    fn a_missing_word_gets_no_discount_for_its_space() {
        for (reading, line) in [("to dla mnie", "to nie dla mnie"), ("masz", "a masz")] {
            let missing = (line.len() - reading.len()) as f64;
            let expected = 1.0 - missing / (line.len() + reading.len()) as f64;
            assert!((score(reading, line) - expected).abs() < 1e-9, "{reading}");
        }
    }

    #[test]
    fn stops_above_the_budget() {
        let (a, b): (Vec<char>, Vec<char>) = ("dom".chars().collect(), "tom".chars().collect());
        assert_eq!(noise_cost(&a, &b, 7), None);
        assert_eq!(noise_cost(&a, &b, 8), Some(8));
    }
}
