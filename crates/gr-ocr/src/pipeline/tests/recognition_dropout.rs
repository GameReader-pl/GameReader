use super::*;

#[test]
fn identical_crops_retry_after_recognizer_error() {
    let roi = simple_roi("dialog");
    let image = white_image();
    let (mut pipeline, _) = pipeline_counting("First reading", 0);
    assert_eq!(pipeline.recognize_one(&roi, &image).unwrap().len(), 1);
    pipeline.gate_state.clear();
    pipeline.recognizer = Box::new(MockRecognizer::unloaded());
    assert!(pipeline.recognize_one(&roi, &image).is_err());
    pipeline.recognizer = Box::new(MockRecognizer::new(vec![RecognizedText {
        text: "Recovered subtitle".into(),
        confidence: 0.99,
    }]));
    let lines = pipeline.recognize_one(&roi, &image).unwrap();
    assert_eq!(texts(&lines), ["Recovered subtitle"]);
}

#[test]
fn unreadable_detected_text_does_not_forget_the_active_subtitle() {
    let roi = simple_roi("dialog");
    let image = white_image();
    let (mut pipeline, _) = pipeline_counting("Wszystko w porządku?", 0);
    assert_eq!(pipeline.recognize_one(&roi, &image).unwrap().len(), 1);
    for _ in 0..10 {
        pipeline.gate_state.clear(); // Force recognition of each synthetic crop.
        pipeline.recognizer = Box::new(MockRecognizer::new(vec![RecognizedText {
            text: "nieczytelne".into(),
            confidence: 0.1,
        }]));
        assert!(pipeline.recognize_one(&roi, &image).unwrap().is_empty());
    }
    pipeline.gate_state.clear();
    pipeline.recognizer = Box::new(MockRecognizer::new(vec![RecognizedText {
        text: "Wszystko w porzadku?".into(),
        confidence: 0.9,
    }]));
    pipeline.recognize_one(&roi, &image).unwrap();
    pipeline.recognize_one(&roi, &image).unwrap();
    assert!(!pipeline.debouncer.fsm_first_reading("dialog"));
}
