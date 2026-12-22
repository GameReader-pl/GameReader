use super::*;

fn boxed(text: &str, bbox: [f64; 4]) -> OcrTextLine {
    OcrTextLine {
        bbox: Some(bbox),
        ..OcrTextLine::new(text, 0.99)
    }
}

#[test]
fn repeated_glyphs_survive_logged_detector_box_jitter() {
    let short = boxed("Tak..", [1114.28, 76.0, 1276.68, 152.46]);
    let long = boxed("Takkk...", [1114.14, 73.87, 1281.72, 157.64]);
    assert!(repeated_glyphs(&short, &long, 0.85));
    assert!(repeated_glyphs(&long, &short, 0.85));
}

#[test]
fn a_real_repeat_glyph_reply_in_a_different_box_is_not_a_reading_variant() {
    let short = boxed("Tak.", [1120.0, 76.0, 1200.0, 152.0]);
    let long = boxed("Takkk...", [1114.0, 76.0, 1280.0, 152.0]);
    assert!(!repeated_glyphs(&short, &long, 0.85));
}

#[test]
fn punctuation_and_other_words_are_not_folded_into_glyph_variants() {
    let bbox = [100.0, 0.0, 260.0, 70.0];
    for (a, b) in [
        ("Hello?", "\"Hello?\"."),
        ("No, no!", "No!"),
        ("Tak.", "Nie."),
    ] {
        assert!(!repeated_glyphs(&boxed(a, bbox), &boxed(b, bbox), 0.85));
    }
}

#[test]
fn geometry_is_required_and_invalid_boxes_are_rejected() {
    assert!(!needs_confirmation(&OcrTextLine::new("Hello.", 0.99)));
    for bbox in [
        [0.0; 4],
        [f64::NAN, 0.0, 100.0, 70.0],
        [0.0, 0.0, -1.0, 70.0],
    ] {
        assert!(!needs_confirmation(&boxed("Hello.", bbox)));
    }
}
