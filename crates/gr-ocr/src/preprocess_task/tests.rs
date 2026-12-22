use super::*;
use crate::mocks::{text_strip, MockDetector};
use gr_core::{SubtitleDetectionConfig, SubtitleSignal};

#[test]
fn dropped_crops_force_detection_and_recognition_even_on_identical_pixels() {
    let states = PlMutex::new(HashMap::new());
    let stats = GateStats::default();
    let (tx, mut rx) = mpsc::channel(1);
    let frame = text_strip();
    let cfg = SubtitleDetectionConfig {
        signals: vec![SubtitleSignal::new([235; 3], 0)],
        ..SubtitleDetectionConfig::default()
    };
    let sample = || SignalProfile::new(&frame, &cfg).unwrap();
    let crops = || MockDetector::with_crop_count(1).crops;
    let send = |name: &str| {
        send_cooked(
            &tx,
            &states,
            name.to_owned(),
            Instant::now(),
            0.0,
            CookedPayload::Crops(crops()),
            Prepared::SKIPPED,
        )
    };
    for name in ["other", "dialog"] {
        {
            let mut gates = states.lock();
            let state = state_for(&mut gates, name);
            assert!(!post_detect_gate(
                state,
                sample().into_anchor(),
                &crops(),
                &stats
            ));
            assert!(hold_gate(state, Some(&sample()), 3, &stats));
        }
        send(name);
    }
    assert_eq!(rx.try_recv().unwrap().name, "other");
    assert!(rx.try_recv().is_err());
    {
        let mut gates = states.lock();
        assert!(hold_gate(
            state_for(&mut gates, "other"),
            Some(&sample()),
            3,
            &stats
        ));
        let retry = state_for(&mut gates, "dialog");
        assert!(!hold_gate(retry, Some(&sample()), 3, &stats));
        assert!(!post_detect_gate(
            retry,
            sample().into_anchor(),
            &crops(),
            &stats
        ));
    }
    send("dialog");
    assert!(matches!(
        rx.try_recv().unwrap().payload,
        CookedPayload::Crops(_)
    ));
}
