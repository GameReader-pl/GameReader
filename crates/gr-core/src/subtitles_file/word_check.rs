//! Tells a misread line from a line that says something else.
//!
//! Similarity alone grows with length: in a long line one swapped word costs
//! little, so "trzy" would pass for "cztery". The recognizer does not work like
//! that. It spreads its mistakes thinly, one letter here and there, and never
//! replaces a word by another. Every word therefore has to survive on its own.

use super::noise_cost::is_slip;

/// Agreeing text long enough that no other line is likely to share it all.
/// Below it a line has to agree to its last word.
pub(super) const MIN_SHARED_CHARS: usize = 40;
/// Shortest line whose last number may be cut. Exports cut texts from about 30
/// characters on; "Mam 1" stays another line than "Mam 15".
const MIN_CUT_NUMBER_CHARS: usize = 25;

/// Alignments of a prefix of the reading with a prefix of the line, by what
/// happened so far to the current word of the line. One flag per variant.
#[derive(Clone, Copy, Default, PartialEq)]
struct States(u8);

/// The current word already has its one wrong letter.
const WRONG: u8 = 1;
/// At least one letter of the current word was read.
const READ: u8 = 2;

impl States {
    const START: Self = Self(1);

    /// Reads a letter of the line, right or slightly garbled.
    fn read(self) -> Self {
        self.map(|state| Some(state | READ))
    }

    /// Spends the current word's one wrong letter.
    fn wrong(self) -> Self {
        self.map(|state| (state & WRONG == 0).then_some(state | WRONG))
    }

    /// Moves to the next word, which only a word that was read allows.
    fn next_word(self) -> Self {
        self.map(|state| (state & READ != 0).then_some(0))
    }

    /// Runs into the next word across a lost space. The two words now share
    /// one wrong letter: two mistakes around a space are a different word.
    fn joined_word(self) -> Self {
        self.map(|state| (state & READ != 0).then_some(state & WRONG))
    }

    /// Whether the current word can have been read with no wrong letter.
    fn has_intact_word(self) -> bool {
        self.0 & (1 << READ) != 0
    }

    fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    fn map(self, step: impl Fn(u8) -> Option<u8>) -> Self {
        let reached = (0..4)
            .filter(|state| self.0 & (1 << state) != 0)
            .filter_map(step)
            .fold(0, |states, state| states | (1 << state));
        Self(reached)
    }
}

/// Whether every word of `line` is in `reading` with at most one wrong, lost or
/// added letter. Two swapped neighbours are one mistake, usually a typo in the
/// pack. Confusable shapes and spaces are not counted. Digits are strict,
/// because one digit makes another number. Both sides are normalized.
pub(super) fn says_the_same(reading: &[char], line: &[char]) -> bool {
    align(reading, line, |read, states| {
        read == reading.len() && states[line.len()].next_word() != States::default()
    })
}

/// Like [`says_the_same`], but one side may go on after the other ends. A
/// reading may stop in the middle of a word, because the line may still be
/// appearing. The line has to end where a word of the reading ends, unless it
/// has [`MIN_SHARED_CHARS`]: packs exported with a length limit cut long texts
/// inside a word ("pożyczki al" for "pożyczki albo..."). A number is never cut.
pub(super) fn opens_the_same(reading: &[char], line: &[char]) -> bool {
    align(reading, line, |read, states| {
        let line_may_end_here = match reading.get(read) {
            None | Some(' ') => true,
            Some(next) => line.len() >= MIN_SHARED_CHARS && !next.is_numeric(),
        };
        let line_is_over = line_may_end_here && states[line.len()].next_word() != States::default();
        let reading_is_over =
            read == reading.len() && states.iter().any(|&reached| reached != States::default());
        line_is_over || reading_is_over
    })
}

/// Like [`says_the_same`], but the line may stop inside the last word of the
/// reading, as packs with cut texts do ("ważna praw" for "ważna prawda"). A cut
/// word needs a line of [`MIN_SHARED_CHARS`]; a cut number ("dzwoń na 91" for
/// "dzwoń na 911") only [`MIN_CUT_NUMBER_CHARS`]. What is left of the word may be
/// a single character, so it gets no wrong letter: "w" would otherwise stand for
/// any word.
pub(super) fn is_cut_in_the_last_word(reading: &[char], line: &[char]) -> bool {
    if line.len() < MIN_CUT_NUMBER_CHARS || line.len() >= reading.len() {
        return false;
    }
    align(reading, line, |read, states| {
        let (said, rest) = reading.split_at(read);
        let continues = |last: &char| match last {
            ' ' => false,
            digit if digit.is_numeric() => rest.iter().all(|ch| ch.is_alphanumeric()),
            _ => line.len() >= MIN_SHARED_CHARS && rest.iter().all(|ch| ch.is_alphabetic()),
        };
        !rest.is_empty()
            && said.last().is_some_and(continues)
            && states[line.len()].has_intact_word()
    })
}

/// Follows every allowed alignment and stops as soon as `done` accepts the
/// number of characters read and the states reached in the line.
fn align(reading: &[char], line: &[char], done: impl Fn(usize, &[States]) -> bool) -> bool {
    let mut row = vec![States::START];
    for &expected in line {
        let above = row[row.len() - 1];
        row.push(skip_expected(above, expected));
    }
    if done(0, &row) {
        return true;
    }
    let mut before = Vec::new();
    for (count, &read) in reading.iter().enumerate() {
        let two_back = std::mem::replace(&mut before, row.clone());
        let mut diagonal = row[0];
        row[0] = skip_read(diagonal, read);
        for (i, &expected) in line.iter().enumerate() {
            let above = row[i + 1];
            row[i + 1] = pair(diagonal, read, expected)
                .or(skip_read(above, read))
                .or(skip_expected(row[i], expected));
            if count > 0 && i > 0 && swapped([reading[count - 1], read], [line[i - 1], expected]) {
                row[i + 1] = row[i + 1].or(two_back[i - 1].read().wrong());
            }
            diagonal = above;
        }
        if row.iter().all(|&states| states == States::default()) {
            return false;
        }
        if done(count + 1, &row) {
            return true;
        }
    }
    false
}

/// Whether two neighbouring letters only traded places.
fn swapped(read: [char; 2], expected: [char; 2]) -> bool {
    read[0] == expected[1] && read[1] == expected[0] && read.iter().all(|ch| ch.is_alphabetic())
}

fn pair(states: States, read: char, expected: char) -> States {
    match (read == ' ', expected == ' ') {
        (true, true) => states.next_word(),
        (false, false) if is_slip(read, expected) => states.read(),
        (false, false) if !(read.is_numeric() && expected.is_numeric()) => states.read().wrong(),
        _ => States::default(),
    }
}

/// The reading has a character the line does not.
fn skip_read(states: States, read: char) -> States {
    match read {
        ' ' => states,
        digit if digit.is_numeric() => States::default(),
        _ => states.wrong(),
    }
}

/// The line has a character the reading lost.
fn skip_expected(states: States, expected: char) -> States {
    match expected {
        ' ' => states.joined_word(),
        digit if digit.is_numeric() => States::default(),
        _ => states.wrong(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(reading: &str, line: &str) -> bool {
        let reading: Vec<char> = reading.chars().collect();
        let line: Vec<char> = line.chars().collect();
        says_the_same(&reading, &line)
    }

    #[test]
    fn one_wrong_letter_per_word_is_a_misreading() {
        for (reading, line) in [
            ("tve panovanie", "twe panowanie"),
            ("bdzie dobrze", "będzie dobrze"),
            ("tajemnicaa", "tajemnica"),
            ("zotty zotnierz", "żółty żołnierz"),
            ("cotojest", "co to jest"),
            ("w iem", "wiem"),
            ("mam 1o zt", "mam 10 zł"),
            ("czekaj l", "czekaj"),
            ("musieliśmy skakać", "museiliśmy skakać"),
        ] {
            assert!(same(reading, line), "{reading} | {line}");
        }
    }

    #[test]
    fn an_opening_agrees_word_by_word() {
        let opens = |reading: &str, line: &str| {
            let reading: Vec<char> = reading.chars().collect();
            let line: Vec<char> = line.chars().collect();
            opens_the_same(&reading, &line)
        };
        assert!(opens("gdzie go znajdz", "gdzie go znajdziesz stary"));
        assert!(opens("byt tu wczoraj anna", "był tu wczoraj"));
        assert!(!opens("to pewnie maszt radiowy", "to pewn"));
        assert!(!opens("nie wiem gdzie jest", "nie powiem"));
        assert!(!opens("mam trzy", "mam cztery dni"));

        let line = "spotkamy się dziś wieczorem w hotelu na rogu w pokoju 1";
        assert!(opens(&format!("{line} albo w barze"), line));
        assert!(!opens(&format!("{line}2 albo w barze"), line));
    }

    #[test]
    fn a_long_line_may_stop_inside_the_last_word() {
        let cut = |reading: &str, line: &str| {
            let reading: Vec<char> = reading.chars().collect();
            let line: Vec<char> = line.chars().collect();
            is_cut_in_the_last_word(&reading, &line)
        };
        let line = "spotkamy się dziś wieczorem w hotelu na rogu praw";
        assert!(cut(&format!("{line}da"), line));
        assert!(cut(&format!("{line}da").replace('ę', "e"), line));
        assert!(!cut(&format!("{line}da stary"), line));
        assert!(!cut(&format!("{line}12"), line));
        assert!(!cut(&format!("{line}da").replace("rogu", "dole"), line));
        assert!(!cut(line, &format!("{line}da")));
        assert!(!cut("to pewnie", "to pewn"));

        let call = "przebrała się miarka dzwonię na 9";
        assert!(cut(&format!("{call}11"), call));
        assert!(cut(&format!("{call}th"), call));
        assert!(!cut(&format!("{call}11 stary"), call));
        assert!(!cut(&call.replace('9', "811"), call));
        assert!(!cut("mam 15", "mam 1"));
    }

    #[test]
    fn another_missing_or_added_word_is_not() {
        for (reading, line) in [
            ("za trzy dni", "za cztery dni"),
            ("to dla mnie", "to nie dla mnie"),
            ("to nie dla mnie", "to dla mnie"),
            ("cholera co teraz", "o cholera co teraz"),
            ("mam 20 lat", "mam 30 lat"),
            ("mam 100 lat", "mam 10 lat"),
            ("", "a"),
        ] {
            assert!(!same(reading, line), "{reading} | {line}");
        }
    }
}
