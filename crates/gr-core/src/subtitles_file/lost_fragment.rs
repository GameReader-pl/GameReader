//! Recognizes a long line that lost, or gained, one run of whole words.
//!
//! The detector cuts a row into boxes and now and then drops one of them, or
//! takes in a word from the game's own interface. The words that were read
//! still have to agree, and there have to be enough of them that no other line
//! is likely to share them all.

use super::word_check::says_the_same;

/// Shortest text both sides must share. Shorter lines often differ by a word
/// on purpose: "Co robisz?" and "Co ty robisz?".
const MIN_SHARED_CHARS: usize = 40;
/// Shortest run that may be lost inside a line. Keeps "nie" from disappearing
/// unnoticed. At either end a short word does get lost: the detector's box
/// starts too late and "11 lipca" is read as "lipca".
const MIN_INNER_FRAGMENT_CHARS: usize = 4;
/// Letters the rest of the line may gain or lose around the run.
const LENGTH_SLACK: usize = 2;

/// Whether the two normalized texts agree once one run of whole words is
/// removed from the longer one.
pub(super) fn differs_by_a_fragment(reading: &[char], line: &[char]) -> bool {
    let reading_is_longer = reading.len() > line.len();
    let (short, long) = if reading_is_longer {
        (line, reading)
    } else {
        (reading, line)
    };
    if short.len() < MIN_SHARED_CHARS {
        return false;
    }
    // The run goes together with one of the spaces around it.
    let missing = long.len() - short.len();
    let run = missing.saturating_sub(LENGTH_SLACK + 1)..=missing + LENGTH_SLACK;
    let starts = word_starts(long);
    starts.iter().any(|&start| {
        ends_of_words(long)
            .filter(|&end| end > start && run.contains(&(end - start)))
            .filter(|&end| {
                start == 0 || end == long.len() || end - start >= MIN_INNER_FRAGMENT_CHARS
            })
            .any(|end| {
                let rest = without(long, start, end);
                if reading_is_longer {
                    says_the_same(&rest, line)
                } else {
                    says_the_same(reading, &rest)
                }
            })
    })
}

fn word_starts(text: &[char]) -> Vec<usize> {
    (0..text.len())
        .filter(|&i| text[i] != ' ' && (i == 0 || text[i - 1] == ' '))
        .collect()
}

fn ends_of_words(text: &[char]) -> impl Iterator<Item = usize> + '_ {
    (1..=text.len()).filter(|&i| text[i - 1] != ' ' && text.get(i).is_none_or(|&ch| ch == ' '))
}

/// `text` without the words in `start..end`, still separated by single spaces.
fn without(text: &[char], start: usize, end: usize) -> Vec<char> {
    let (head, tail) = (&text[..start], &text[end..]);
    let tail = if head.is_empty() {
        tail.strip_prefix(&[' ']).unwrap_or(tail)
    } else {
        tail
    };
    let head = head.strip_suffix(&[' ']).unwrap_or(head);
    [head, tail].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn differs(reading: &str, line: &str) -> bool {
        let reading: Vec<char> = reading.chars().collect();
        let line: Vec<char> = line.chars().collect();
        differs_by_a_fragment(&reading, &line)
    }

    #[test]
    fn a_long_line_may_lose_or_gain_one_run_of_words() {
        let line = "no dalej wymieniaj filtr mało ci czasu w lazarecie";
        for reading in [
            "no dalej wymieniaj mato ci czasu w lazarecie",
            "wymieniaj filtr mało ci czasu w lazarecie",
            "no dalej wymieniaj filtr mało ci czasu w",
            "no dalej wymieniaj filtr mało ci czasu w lazarecie mapa",
            "dalej wymieniaj filtr mało ci czasu w lazarecie",
        ] {
            assert!(differs(reading, line), "{reading}");
        }
    }

    #[test]
    fn short_lines_short_words_and_swapped_words_do_not_qualify() {
        for (reading, line) in [
            ("dobra robota", "naprawdę dobra robota"),
            (
                "mówię ci że to na pewno był twój brat z tamtej wioski",
                "mówię ci że to na pewno nie był twój brat z tamtej wioski",
            ),
            (
                "idealnie ostatni element dyskryminatora kwantowego",
                "idealnie kolejny element dyskryminatora kwantowego",
            ),
        ] {
            assert!(!differs(reading, line), "{reading}");
        }
    }
}
