use super::*;

#[test]
fn a_corrected_reading_keeps_its_identity_after_multiple_glyph_errors() {
    let mut tracker = tracker();
    let first = tracker.observe(&frame(&["Co? Wrócites skąd?"]));
    for reading in [
        "Co? Wróciteś skad?",
        "Co? Wrócites skąd?",
        "Co? Wróciteś skąd?",
        "Co? Wrócites skad?",
        "Co? Wróciłeś skąd?",
    ] {
        let emitted = tracker.observe(&frame(&[reading]));
        assert_eq!(runs(&emitted), [[reading]]);
        assert!(!emitted[0].first_reading, "{reading}");
        assert!(Arc::ptr_eq(
            &first[0].line_lifetimes[0],
            &emitted[0].line_lifetimes[0],
        ));
    }
}

#[test]
fn unchanged_damaged_frames_do_not_erase_the_preceding_distinct_reading() {
    let mut tracker = tracker();
    let first = tracker.observe(&frame(&["Co? Wróciteś skąd?"]));
    tracker.observe(&frame(&["Co? Wrócites skad?"]));
    for _ in 0..10 {
        assert!(tracker.observe(&frame(&["Co? Wrócites skad?"])).is_empty());
    }
    let corrected = tracker.observe(&frame(&["Co? Wróciłeś skąd?"]));
    assert!(!corrected[0].first_reading);
    assert!(Arc::ptr_eq(
        &first[0].line_lifetimes[0],
        &corrected[0].line_lifetimes[0],
    ));
}
