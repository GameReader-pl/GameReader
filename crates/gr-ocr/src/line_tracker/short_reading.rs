use gr_core::FREE_ALIGN_MIN_CHARS;

use crate::types::OcrTextLine;

pub(super) fn needs_confirmation(line: &OcrTextLine) -> bool {
    let letters = line
        .text
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(FREE_ALIGN_MIN_CHARS)
        .count();
    letters > 0
        && letters < FREE_ALIGN_MIN_CHARS
        && line.bbox.is_some_and(|bbox| {
            bbox.into_iter().all(f64::is_finite) && bbox[2] > bbox[0] && bbox[3] > bbox[1]
        })
}

// Repeated glyph counts can fluctuate without the rendered caption changing.
// Restrict this to one short word in a stable box; punctuation remains evidence
// for distinct entries such as a question and its quote-back.
pub(super) fn repeated_glyphs(a: &OcrTextLine, b: &OcrTextLine, threshold: f64) -> bool {
    if !needs_confirmation(a)
        || !needs_confirmation(b)
        || a.text.split_whitespace().count() != 1
        || b.text.split_whitespace().count() != 1
    {
        return false;
    }
    let (Some(a_box), Some(b_box)) = (a.bbox, b.bbox) else {
        return false;
    };
    let width = (a_box[2] - a_box[0]).min(b_box[2] - b_box[0]);
    let height = (a_box[3] - a_box[1]).min(b_box[3] - b_box[1]);
    if a_box.iter().zip(b_box).enumerate().any(|(i, (a, b))| {
        (a - b).abs() > (1.0 - threshold) * if i % 2 == 0 { width } else { height }
    }) {
        return false;
    }
    let punctuation = |text: &str| -> String {
        text.chars()
            .filter(|c| !c.is_alphanumeric() && !c.is_whitespace() && *c != '.' && *c != '…')
            .collect()
    };
    if punctuation(&a.text) != punctuation(&b.text) {
        return false;
    }
    let letters = |text: &str| -> Vec<char> {
        text.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let a = letters(&a.text);
    let b = letters(&b.text);
    if a == b {
        return false;
    }
    let collapse = |mut chars: Vec<char>| {
        chars.dedup();
        chars
    };
    collapse(a) == collapse(b)
}

pub(super) fn same_candidate(a: &OcrTextLine, b: &OcrTextLine, threshold: f64) -> bool {
    a.text.trim_end_matches('.').to_lowercase() == b.text.trim_end_matches('.').to_lowercase()
        || repeated_glyphs(a, b, threshold)
}

#[cfg(test)]
mod tests;
