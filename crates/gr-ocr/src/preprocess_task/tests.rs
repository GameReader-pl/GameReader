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

/// White text of an HDR game, as the capture's tone map stores it: code 227,
/// below a gate authored on SDR screenshots.
fn hdr_text_frame() -> image::DynamicImage {
    let mut frame = image::RgbaImage::from_pixel(64, 16, image::Rgba([12, 12, 12, 255]));
    for y in 4..12 {
        for x in 8..40 {
            frame.put_pixel(x, y, image::Rgba([227, 227, 227, 255]));
        }
    }
    image::DynamicImage::ImageRgba8(frame)
}

async fn payload_for(sdr_colors: Option<crate::SdrColors>) -> CookedPayload {
    let roi: RoiPreset = serde_json::from_value(serde_json::json!({
        "name": "napisy",
        "rect": { "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 },
        "signal_detection": {
            "signals": [{ "color": [252, 254, 253], "tolerance": 15 }],
            "combinator": "any",
            "min_signal_pixels": 32,
        },
    }))
    .unwrap();
    let detector: Box<dyn crate::TextDetector> = Box::new(MockDetector::with_crop_count(1));
    let settings = OcrSettings::default();
    let (cooked_tx, mut cooked_rx) = mpsc::channel(1);
    let (raw_tx, mut raw_rx) = mpsc::channel(1);
    let (shutdown, _) = watch::channel(false);
    let deps = PreprocessTaskDeps {
        pipelines: Arc::new(PlMutex::new(HashMap::from([(
            roi.name.clone(),
            Arc::new(Pipeline::from_steps(&[])),
        )]))),
        gate_state: Arc::default(),
        detector: Arc::new(PlMutex::new(Some(detector))),
        rois: Arc::new(PlMutex::new(HashMap::from([(
            roi.name.clone(),
            Arc::new(roi),
        )]))),
        cadence: Arc::new(CaptureCadence::new(&PipelineSettings::from_ocr_settings(
            &settings,
        ))),
        settings: Arc::new(RwLock::new(settings)),
        cooked_tx,
        shutdown: shutdown.clone(),
        stats: Arc::default(),
        perf: Arc::default(),
    };
    raw_tx
        .send(RawRoiJob {
            name: "napisy".to_owned(),
            crop: hdr_text_frame(),
            sdr_colors,
            captured_at: Instant::now(),
            capture_ms: 0.0,
        })
        .await
        .unwrap();
    let task = tokio::spawn(async move { run_preprocess_task(deps, &mut raw_rx).await });
    let cooked = cooked_rx.recv().await.unwrap();
    shutdown.send(true).unwrap();
    task.await.unwrap();
    cooked.payload
}

#[tokio::test]
async fn hdr_white_text_reaches_detection_through_an_sdr_authored_gate() {
    let white_at_227 = std::array::from_fn(|code| if code >= 227 { 255 } else { code as u8 });
    let colors = crate::SdrColors::new(crate::SdrColorMap::new(240, white_at_227), Vec::new());
    assert!(matches!(
        payload_for(Some(colors)).await,
        CookedPayload::Crops(_)
    ));
    assert!(
        matches!(payload_for(None).await, CookedPayload::NoText),
        "the frame must depend on the SDR colours, or this test proves nothing"
    );
}
