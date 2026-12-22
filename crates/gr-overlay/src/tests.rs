use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gr_core::{
    ActiveRoi, CaptureTarget, CenterLineBand, OverlayError, OverlayOperationalStatus,
    OverlayPresenter, OverlayRecoveryAction, OverlayRoiSource, OverlayRuntimeState, OverlayScene,
    OverlaySettings, OverlayStatusSink, PixelRect, RoiGeometry, RoiRect, RoiSpec, SubtitleSource,
    TargetGeometry,
};

use crate::{Overlay, OverlayDeps};

#[derive(Debug, Clone, PartialEq)]
enum PresenterCall {
    Show(PixelRect, OverlayScene),
    Update(PixelRect, OverlayScene),
    Hide,
    SetRoiEditMode(bool),
}

#[derive(Debug, Default)]
struct FakePresenter {
    calls: Mutex<Vec<PresenterCall>>,
    // Tracked separately from `calls` (rather than as `PresenterCall`
    // variants) so the many existing `calls()`-based assertions below don't
    // shift position whenever `prepare`/`close` fire.
    prepare_calls: AtomicUsize,
    close_calls: AtomicUsize,
    fail_prepare: AtomicBool,
    fail_show: AtomicBool,
    fail_update: AtomicBool,
    fail_hide: AtomicBool,
    lifecycle_generations: Mutex<Vec<u64>>,
}

impl FakePresenter {
    fn calls(&self) -> Vec<PresenterCall> {
        self.calls.lock().expect("presenter calls").clone()
    }

    fn prepare_calls(&self) -> usize {
        self.prepare_calls.load(Ordering::SeqCst)
    }

    fn close_calls(&self) -> usize {
        self.close_calls.load(Ordering::SeqCst)
    }

    fn set_fail_prepare(&self, fail: bool) {
        self.fail_prepare.store(fail, Ordering::SeqCst);
    }

    fn set_fail_show(&self, fail: bool) {
        self.fail_show.store(fail, Ordering::SeqCst);
    }

    fn set_fail_update(&self, fail: bool) {
        self.fail_update.store(fail, Ordering::SeqCst);
    }

    fn set_fail_hide(&self, fail: bool) {
        self.fail_hide.store(fail, Ordering::SeqCst);
    }

    fn lifecycle_generation(&self) -> u64 {
        self.lifecycle_generations
            .lock()
            .expect("lifecycle generations")
            .last()
            .copied()
            .unwrap_or(0)
    }
}

impl OverlayPresenter for FakePresenter {
    fn prepare(&self) -> Result<(), OverlayError> {
        self.prepare_calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_prepare.load(Ordering::SeqCst) {
            return Err(OverlayError::Presenter("prepare failed".into()));
        }
        Ok(())
    }

    fn show(&self, placement: PixelRect, scene: &OverlayScene) -> Result<(), OverlayError> {
        if self.fail_show.load(Ordering::SeqCst) {
            return Err(OverlayError::Presenter("show failed".into()));
        }
        self.calls
            .lock()
            .expect("presenter calls")
            .push(PresenterCall::Show(placement, scene.clone()));
        Ok(())
    }

    fn update(&self, placement: PixelRect, scene: &OverlayScene) -> Result<(), OverlayError> {
        if self.fail_update.load(Ordering::SeqCst) {
            return Err(OverlayError::Presenter("update failed".into()));
        }
        self.calls
            .lock()
            .expect("presenter calls")
            .push(PresenterCall::Update(placement, scene.clone()));
        Ok(())
    }

    fn hide(&self) -> Result<(), OverlayError> {
        if self.fail_hide.load(Ordering::SeqCst) {
            return Err(OverlayError::Presenter("hide failed".into()));
        }
        self.calls
            .lock()
            .expect("presenter calls")
            .push(PresenterCall::Hide);
        Ok(())
    }

    fn close(&self) -> Result<(), OverlayError> {
        self.close_calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn set_roi_edit_mode(&self, enabled: bool) -> Result<(), OverlayError> {
        self.calls
            .lock()
            .expect("presenter calls")
            .push(PresenterCall::SetRoiEditMode(enabled));
        Ok(())
    }

    fn set_lifecycle_generation(&self, generation: u64) -> Result<(), OverlayError> {
        self.lifecycle_generations
            .lock()
            .expect("lifecycle generations")
            .push(generation);
        Ok(())
    }
}

#[derive(Debug)]
struct FakeGeometry {
    current: Mutex<Result<PixelRect, OverlayError>>,
    calls: AtomicUsize,
}

impl FakeGeometry {
    fn new(rect: PixelRect) -> Self {
        Self {
            current: Mutex::new(Ok(rect)),
            calls: AtomicUsize::new(0),
        }
    }

    fn set(&self, result: Result<PixelRect, OverlayError>) {
        *self.current.lock().expect("geometry") = result;
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl TargetGeometry for FakeGeometry {
    fn screen_rect(&self, _target: &CaptureTarget) -> Result<PixelRect, OverlayError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.current.lock().expect("geometry").clone()
    }
}

#[derive(Debug, Default)]
struct FakeRois(Mutex<Vec<ActiveRoi>>);

impl FakeRois {
    fn set(&self, rois: Vec<ActiveRoi>) {
        *self.0.lock().expect("rois") = rois;
    }
}

impl OverlayRoiSource for FakeRois {
    fn active_rois(&self) -> Vec<ActiveRoi> {
        self.0.lock().expect("rois").clone()
    }
}

#[derive(Debug, Default)]
struct FakeStatus(Mutex<Vec<OverlayOperationalStatus>>);

impl FakeStatus {
    fn last(&self) -> Option<OverlayOperationalStatus> {
        self.0.lock().expect("overlay status").last().cloned()
    }
}

impl OverlayStatusSink for FakeStatus {
    fn publish(&self, status: OverlayOperationalStatus) {
        self.0.lock().expect("overlay status").push(status);
    }
}

struct Fixture {
    overlay: Overlay,
    presenter: Arc<FakePresenter>,
    geometry: Arc<FakeGeometry>,
    rois: Arc<FakeRois>,
    status: Arc<FakeStatus>,
}

impl Fixture {
    fn new(settings: OverlaySettings) -> Self {
        let presenter = Arc::new(FakePresenter::default());
        let geometry = Arc::new(FakeGeometry::new(rect(10, 20, 800, 600)));
        let rois = Arc::new(FakeRois::default());
        let status = Arc::new(FakeStatus::default());
        let overlay = Overlay::new(
            OverlayDeps {
                presenter: presenter.clone(),
                geometry: geometry.clone(),
                rois: rois.clone(),
                status: status.clone(),
            },
            settings,
        );
        Self {
            overlay,
            presenter,
            geometry,
            rois,
            status,
        }
    }

    async fn start(&self, source: SubtitleSource) {
        self.overlay
            .session_started(CaptureTarget::Primary, source)
            .await;
    }

    async fn tick(&self) {
        let expected = self.geometry.call_count() + 1;
        tokio::time::advance(Duration::from_millis(250)).await;
        wait_for_geometry_calls(&self.geometry, expected).await;
        let _ = self.overlay.current_scene().await;
    }
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

fn roi(name: &str, x: f64, y: f64, width: f64, height: f64) -> ActiveRoi {
    ActiveRoi {
        name: name.into(),
        spec: RoiSpec {
            rect: RoiRect {
                x,
                y,
                width,
                height,
            },
            geometry: RoiGeometry::Stretch,
        },
        bands: Vec::new(),
    }
}

fn roi_with_bands(
    name: &str,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    bands: Vec<CenterLineBand>,
) -> ActiveRoi {
    ActiveRoi {
        bands,
        ..roi(name, x, y, width, height)
    }
}

async fn wait_for_geometry_calls(geometry: &FakeGeometry, expected: usize) {
    for _ in 0..10_000 {
        if geometry.call_count() >= expected {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("geometry call {expected} did not complete");
}

async fn wait_for_presenter_calls(presenter: &FakePresenter, expected: usize) {
    for _ in 0..10_000 {
        if presenter.calls().len() >= expected {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("presenter call {expected} did not complete");
}

#[tokio::test]
async fn session_started_prepares_and_session_stopped_closes_the_window() {
    let fixture = Fixture::new(OverlaySettings::default());

    fixture.start(SubtitleSource::Ocr).await;
    assert_eq!(fixture.presenter.prepare_calls(), 1);
    assert_eq!(fixture.presenter.close_calls(), 0);

    fixture.overlay.session_stopped().await;
    assert_eq!(fixture.presenter.prepare_calls(), 1);
    assert_eq!(fixture.presenter.close_calls(), 1);
}

#[tokio::test]
async fn toggle_is_gated_by_settings_and_active_session() {
    let disabled = Fixture::new(OverlaySettings {
        enabled: false,
        ..OverlaySettings::default()
    });
    disabled.start(SubtitleSource::Ocr).await;
    assert!(!disabled.overlay.toggle().await.expect("disabled toggle"));
    assert!(disabled.presenter.calls().is_empty());

    let no_session = Fixture::new(OverlaySettings::default());
    assert!(!no_session.overlay.toggle().await.expect("session gate"));
    assert!(no_session.presenter.calls().is_empty());
}

#[tokio::test]
async fn roi_edit_mode_is_gated_by_settings_and_ocr_session() {
    let disabled = Fixture::new(OverlaySettings {
        enabled: false,
        ..OverlaySettings::default()
    });
    disabled.start(SubtitleSource::Ocr).await;
    assert!(!disabled
        .overlay
        .toggle_roi_edit_mode()
        .await
        .expect("disabled toggle"));
    assert!(disabled.presenter.calls().is_empty());

    let no_session = Fixture::new(OverlaySettings::default());
    assert!(!no_session
        .overlay
        .toggle_roi_edit_mode()
        .await
        .expect("session gate"));
    assert!(no_session.presenter.calls().is_empty());

    // HOOK has no ROI/preset concept — editing is OCR-only.
    let hook = Fixture::new(OverlaySettings::default());
    hook.start(SubtitleSource::Hook).await;
    assert!(!hook
        .overlay
        .toggle_roi_edit_mode()
        .await
        .expect("hook gate"));
    assert!(hook.presenter.calls().is_empty());
}

#[tokio::test]
async fn roi_edit_mode_shows_rois_even_when_show_rois_is_off() {
    let fixture = Fixture::new(OverlaySettings {
        show_rois: false,
        ..OverlaySettings::default()
    });
    fixture
        .rois
        .set(vec![roi("Dialogue", 0.25, 0.5, 0.5, 0.25)]);
    fixture.start(SubtitleSource::Ocr).await;

    assert!(fixture
        .overlay
        .toggle_roi_edit_mode()
        .await
        .expect("enter edit mode"));

    let calls = fixture.presenter.calls();
    assert!(calls.contains(&PresenterCall::SetRoiEditMode(true)));
    let Some(PresenterCall::Show(_, scene)) =
        calls.iter().find(|c| matches!(c, PresenterCall::Show(..)))
    else {
        panic!("expected a show call carrying the scene");
    };
    assert_eq!(
        scene.rois.len(),
        1,
        "edit mode must draw ROIs regardless of show_rois"
    );
}

#[tokio::test]
async fn roi_edit_mode_toggles_off_and_notifies_the_presenter() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;

    assert!(fixture
        .overlay
        .toggle_roi_edit_mode()
        .await
        .expect("enter edit mode"));
    assert!(!fixture
        .overlay
        .toggle_roi_edit_mode()
        .await
        .expect("leave edit mode"));

    let calls = fixture.presenter.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|c| **c == PresenterCall::SetRoiEditMode(false))
            .count(),
        1
    );
}

#[tokio::test]
async fn session_stopped_while_editing_leaves_edit_mode() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    assert!(fixture
        .overlay
        .toggle_roi_edit_mode()
        .await
        .expect("enter edit mode"));

    fixture.overlay.session_stopped().await;

    let calls = fixture.presenter.calls();
    assert!(
        calls.contains(&PresenterCall::SetRoiEditMode(false)),
        "session_stopped must turn interactive mode back off: {calls:?}"
    );
}

#[tokio::test]
async fn show_builds_branding_and_ocr_rois_in_target_pixels() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture
        .rois
        .set(vec![roi("Dialogue", 0.25, 0.5, 0.5, 0.25)]);
    fixture.start(SubtitleSource::Ocr).await;

    assert!(fixture.overlay.toggle().await.expect("show"));

    let calls = fixture.presenter.calls();
    let PresenterCall::Show(placement, scene) = &calls[0] else {
        panic!("expected show");
    };
    assert_eq!(*placement, rect(10, 20, 800, 600));
    assert_eq!(scene.branding.as_deref(), Some("GameReader 2.0"));
    assert_eq!(scene.target_width, 800);
    assert_eq!(scene.target_height, 600);
    assert_eq!(scene.rois.len(), 1);
    assert_eq!(scene.rois[0].name, "Dialogue");
    assert_eq!(scene.rois[0].rect, rect(200, 300, 400, 150));
    assert_eq!(fixture.overlay.current_scene().await, Some(scene.clone()));
}

#[tokio::test]
async fn center_line_bands_reach_the_scene_alongside_their_roi() {
    let fixture = Fixture::new(OverlaySettings::default());
    let bands = vec![
        CenterLineBand::centered(0.5),
        CenterLineBand {
            start_ratio: 0.8,
            width_ratio: 0.2,
            enabled: true,
        },
    ];
    fixture.rois.set(vec![
        roi_with_bands("Dialogue", 0.0, 0.0, 1.0, 1.0, bands.clone()),
        roi("Subtitle", 0.0, 0.0, 0.5, 0.5),
    ]);
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.toggle().await.expect("show");

    let PresenterCall::Show(_, scene) = &fixture.presenter.calls()[0] else {
        panic!("expected show");
    };
    assert_eq!(scene.rois[0].bands, bands);
    // An ROI without a center-line filter carries no guides.
    assert!(scene.rois[1].bands.is_empty());
}

#[tokio::test]
async fn show_center_lines_toggle_repaints_immediately_and_keeps_the_roi_boxes() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.rois.set(vec![roi_with_bands(
        "Dialogue",
        0.0,
        0.0,
        1.0,
        1.0,
        vec![CenterLineBand::centered(0.5)],
    )]);
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.toggle().await.expect("show");

    fixture
        .overlay
        .settings_changed(OverlaySettings {
            show_center_lines: false,
            ..OverlaySettings::default()
        })
        .await;

    // The update must land on this call, not one tracker tick later — the
    // toggle has to be in `settings_changed`'s `scene_changed` comparison.
    let calls = fixture.presenter.calls();
    let PresenterCall::Update(_, scene) = calls.last().expect("settings update") else {
        panic!("expected update");
    };
    assert_eq!(
        scene.rois.len(),
        1,
        "ROI boxes survive the bands going away"
    );
    assert!(scene.rois[0].bands.is_empty());
}

#[tokio::test]
async fn hiding_rois_hides_their_bands_too() {
    let fixture = Fixture::new(OverlaySettings {
        show_rois: false,
        show_center_lines: true,
        ..OverlaySettings::default()
    });
    fixture.rois.set(vec![roi_with_bands(
        "Dialogue",
        0.0,
        0.0,
        1.0,
        1.0,
        vec![CenterLineBand::centered(0.5)],
    )]);
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.toggle().await.expect("show");

    let PresenterCall::Show(_, scene) = &fixture.presenter.calls()[0] else {
        panic!("expected show");
    };
    // Bands are drawn relative to the ROI box, so they cannot outlive it.
    assert!(scene.rois.is_empty());
}

#[tokio::test]
async fn hook_scene_obeys_content_flags_and_omits_rois() {
    let fixture = Fixture::new(OverlaySettings {
        show_branding: false,
        show_rois: true,
        ..OverlaySettings::default()
    });
    fixture.rois.set(vec![roi("Ignored", 0.0, 0.0, 1.0, 1.0)]);
    fixture.start(SubtitleSource::Hook).await;

    assert!(fixture.overlay.toggle().await.expect("show"));

    let PresenterCall::Show(_, scene) = &fixture.presenter.calls()[0] else {
        panic!("expected show");
    };
    assert_eq!(scene.branding, None);
    assert!(scene.rois.is_empty());
}

#[tokio::test(start_paused = true)]
async fn tracker_skips_unchanged_frames_and_updates_geometry_or_scene_changes() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture
        .rois
        .set(vec![roi("Dialogue", 0.25, 0.5, 0.5, 0.25)]);
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.toggle().await.expect("show");

    fixture.tick().await;
    assert_eq!(fixture.presenter.calls().len(), 1);

    fixture.geometry.set(Ok(rect(30, 40, 800, 600)));
    fixture.tick().await;
    assert!(matches!(
        fixture.presenter.calls().last(),
        Some(PresenterCall::Update(placement, _)) if *placement == rect(30, 40, 800, 600)
    ));

    fixture.rois.set(vec![roi("Updated", 0.0, 0.0, 0.5, 0.5)]);
    fixture.tick().await;
    let calls = fixture.presenter.calls();
    let PresenterCall::Update(_, scene) = calls.last().expect("scene update") else {
        panic!("expected update");
    };
    assert_eq!(scene.rois[0].name, "Updated");
    assert_eq!(scene.rois[0].rect, rect(0, 0, 400, 300));
}

#[tokio::test(start_paused = true)]
async fn minimized_target_hides_until_restored_without_clearing_user_visibility() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.toggle().await.expect("show");

    fixture.geometry.set(Ok(rect(-32_000, -32_000, 800, 600)));
    fixture.tick().await;
    assert_eq!(fixture.presenter.calls().last(), Some(&PresenterCall::Hide));
    assert_eq!(fixture.overlay.current_scene().await, None);

    fixture.geometry.set(Ok(rect(50, 60, 1024, 768)));
    fixture.tick().await;
    assert!(matches!(
        fixture.presenter.calls().last(),
        Some(PresenterCall::Show(placement, scene))
            if *placement == rect(50, 60, 1024, 768)
                && scene.target_width == 1024
                && scene.target_height == 768
    ));

    assert!(!fixture.overlay.toggle().await.expect("hide"));
    assert_eq!(fixture.presenter.calls().last(), Some(&PresenterCall::Hide));
}

#[tokio::test(start_paused = true)]
async fn tracker_geometry_failure_hides_and_clears_user_visibility() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.toggle().await.expect("show");
    fixture
        .geometry
        .set(Err(OverlayError::Geometry("window closed".into())));

    fixture.tick().await;

    assert_eq!(fixture.presenter.calls().last(), Some(&PresenterCall::Hide));
    assert_eq!(fixture.overlay.current_scene().await, None);
    assert!(matches!(
        fixture.overlay.toggle().await,
        Err(OverlayError::Geometry(message)) if message == "window closed"
    ));
}

#[tokio::test]
async fn failed_show_does_not_latch_visible_state() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    fixture.presenter.set_fail_show(true);

    assert!(matches!(
        fixture.overlay.toggle().await,
        Err(OverlayError::Presenter(message)) if message == "show failed"
    ));

    fixture.presenter.set_fail_show(false);
    assert!(fixture.overlay.toggle().await.expect("retry show"));
    assert!(matches!(
        fixture.presenter.calls().last(),
        Some(PresenterCall::Show(_, _))
    ));
}

#[tokio::test]
async fn failed_hide_still_clears_visibility_and_tracker_state() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.toggle().await.expect("show");
    fixture.presenter.set_fail_hide(true);

    assert!(matches!(
        fixture.overlay.toggle().await,
        Err(OverlayError::Presenter(message)) if message == "hide failed"
    ));
    assert_eq!(fixture.overlay.current_scene().await, None);

    fixture.presenter.set_fail_hide(false);
    assert!(fixture
        .overlay
        .toggle()
        .await
        .expect("show after failed hide"));
}

#[tokio::test(start_paused = true)]
async fn tracker_presenter_failure_fails_closed() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.toggle().await.expect("show");
    fixture.presenter.set_fail_update(true);
    fixture.geometry.set(Ok(rect(30, 40, 800, 600)));

    fixture.tick().await;

    assert_eq!(fixture.presenter.calls().last(), Some(&PresenterCall::Hide));
    assert_eq!(fixture.overlay.current_scene().await, None);
    fixture.presenter.set_fail_update(false);
    assert!(fixture.overlay.toggle().await.expect("show after failure"));
}

#[tokio::test(start_paused = true)]
async fn concurrent_toggles_serialize_without_leaving_a_stale_tracker() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;

    let (first, second) = tokio::join!(fixture.overlay.toggle(), fixture.overlay.toggle());
    let mut states = [first.expect("first toggle"), second.expect("second toggle")];
    states.sort();
    assert_eq!(states, [false, true]);
    let calls = fixture.presenter.calls();
    assert_eq!(calls.len(), 2);
    assert!(matches!(calls[0], PresenterCall::Show(_, _)));
    assert_eq!(calls[1], PresenterCall::Hide);
    assert_eq!(fixture.overlay.current_scene().await, None);

    tokio::time::advance(Duration::from_millis(250)).await;
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(fixture.geometry.call_count(), 1);
}

#[tokio::test]
async fn settings_refresh_visible_content_and_disable_immediately() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.rois.set(vec![roi("Dialogue", 0.0, 0.0, 1.0, 1.0)]);
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.toggle().await.expect("show");

    fixture
        .overlay
        .settings_changed(OverlaySettings {
            show_branding: false,
            show_rois: false,
            ..OverlaySettings::default()
        })
        .await;

    let calls = fixture.presenter.calls();
    let PresenterCall::Update(_, scene) = calls.last().expect("settings update") else {
        panic!("expected update");
    };
    assert_eq!(scene.branding, None);
    assert!(scene.rois.is_empty());

    fixture
        .overlay
        .settings_changed(OverlaySettings {
            enabled: false,
            ..OverlaySettings::default()
        })
        .await;
    assert_eq!(fixture.presenter.calls().last(), Some(&PresenterCall::Hide));
    assert!(!fixture.overlay.toggle().await.expect("disabled toggle"));
}

#[tokio::test(start_paused = true)]
async fn volume_osd_auto_hides_and_repeated_flash_resets_timer() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;

    fixture.overlay.flash_volume(100).await;
    tokio::time::advance(Duration::from_secs(1)).await;
    fixture.overlay.flash_volume(100).await;
    tokio::time::advance(Duration::from_millis(1_999)).await;
    assert!(fixture.overlay.current_scene().await.is_some());
    assert!(!fixture
        .presenter
        .calls()
        .iter()
        .any(|call| matches!(call, PresenterCall::Hide)));

    tokio::time::advance(Duration::from_millis(1)).await;
    wait_for_presenter_calls(&fixture.presenter, 3).await;
    let calls = fixture.presenter.calls();
    assert_eq!(calls.len(), 3);
    assert!(matches!(calls[0], PresenterCall::Show(_, _)));
    assert!(matches!(calls[1], PresenterCall::Show(_, _)));
    assert_eq!(calls[2], PresenterCall::Hide);
    assert_eq!(fixture.overlay.current_scene().await, None);
}

#[tokio::test(start_paused = true)]
async fn volume_osd_reaches_a_persistently_visible_overlay_and_retires_without_hiding() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    assert!(fixture.overlay.toggle().await.expect("persistent show"));
    let before = fixture.presenter.calls().len();

    // The overlay is already on screen: the flash must still put the volume on
    // the scene, by repainting in place rather than doing nothing.
    fixture.overlay.flash_volume(150).await;
    assert_eq!(
        fixture
            .overlay
            .current_scene()
            .await
            .expect("scene while visible")
            .volume,
        Some(150),
    );
    assert!(fixture.presenter.calls().len() > before);

    // When the timer expires the value is retired, but the surface the user
    // asked for stays up.
    tokio::time::advance(Duration::from_secs(2)).await;
    wait_for_presenter_calls(&fixture.presenter, before + 2).await;
    assert_eq!(
        fixture
            .overlay
            .current_scene()
            .await
            .expect("scene still visible")
            .volume,
        None,
    );
    assert!(!fixture
        .presenter
        .calls()
        .iter()
        .any(|call| matches!(call, PresenterCall::Hide)));
}

#[tokio::test(start_paused = true)]
async fn toggling_visible_during_osd_prevents_timer_hide() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.flash_volume(100).await;

    assert!(fixture.overlay.toggle().await.expect("persistent show"));
    tokio::time::advance(Duration::from_secs(2)).await;
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }

    assert!(fixture.overlay.current_scene().await.is_some());
    assert!(!fixture
        .presenter
        .calls()
        .iter()
        .any(|call| matches!(call, PresenterCall::Hide)));
    assert!(!fixture.overlay.toggle().await.expect("persistent hide"));
    assert_eq!(fixture.presenter.calls().last(), Some(&PresenterCall::Hide));
}

#[tokio::test]
async fn successful_toggle_publishes_visible_then_idle() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    assert_eq!(
        fixture.status.last().map(|status| status.state),
        Some(OverlayRuntimeState::Idle)
    );

    assert!(fixture.overlay.toggle().await.expect("show"));
    assert_eq!(
        fixture.status.last().map(|status| status.state),
        Some(OverlayRuntimeState::Visible)
    );

    assert!(!fixture.overlay.toggle().await.expect("hide"));
    assert_eq!(
        fixture.status.last().map(|status| status.state),
        Some(OverlayRuntimeState::Idle)
    );
}

#[tokio::test]
async fn presenter_startup_failure_is_retained_with_a_retry_action() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.presenter.set_fail_prepare(true);
    fixture.start(SubtitleSource::Ocr).await;

    let status = fixture.status.last().expect("failure status");
    assert_eq!(status.state, OverlayRuntimeState::Failed);
    assert_eq!(status.recovery, Some(OverlayRecoveryAction::Retry));
    assert!(status
        .reason
        .as_deref()
        .is_some_and(|reason| reason.contains("prepare failed")));
}

#[tokio::test]
async fn a_failed_show_is_not_reported_as_visible() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    fixture.presenter.set_fail_show(true);

    assert!(fixture.overlay.toggle().await.is_err());
    let status = fixture.status.last().expect("failure status");
    assert_eq!(status.state, OverlayRuntimeState::Failed);
    assert_eq!(status.recovery, Some(OverlayRecoveryAction::Retry));
    assert_eq!(fixture.overlay.current_scene().await, None);
}

#[tokio::test]
async fn portal_geometry_rejection_is_retained_with_a_monitor_recovery() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    fixture.geometry.set(Err(OverlayError::Geometry(
        "a window portal source has no global position".into(),
    )));

    assert!(fixture.overlay.toggle().await.is_err());
    let status = fixture.status.last().expect("failure status");
    assert_eq!(status.state, OverlayRuntimeState::Failed);
    assert_eq!(
        status.recovery,
        Some(OverlayRecoveryAction::SelectMonitorSource)
    );
    assert!(status
        .reason
        .as_deref()
        .is_some_and(|reason| reason.contains("window portal source")));
}

#[tokio::test(start_paused = true)]
async fn a_tracker_presenter_failure_is_retained_for_the_frontend() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.toggle().await.expect("show");
    fixture.presenter.set_fail_update(true);
    fixture.geometry.set(Ok(rect(30, 40, 800, 600)));

    fixture.tick().await;

    let status = fixture.status.last().expect("tracker failure status");
    assert_eq!(status.state, OverlayRuntimeState::Failed);
    assert_eq!(status.recovery, Some(OverlayRecoveryAction::Retry));
}

#[tokio::test(start_paused = true)]
async fn disabling_volume_osd_or_stopping_session_cancels_pending_hide() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    fixture.overlay.flash_volume(100).await;

    fixture
        .overlay
        .settings_changed(OverlaySettings {
            show_volume: false,
            ..OverlaySettings::default()
        })
        .await;
    assert_eq!(fixture.presenter.calls().last(), Some(&PresenterCall::Hide));

    fixture
        .overlay
        .settings_changed(OverlaySettings::default())
        .await;
    fixture.overlay.flash_volume(100).await;
    fixture.overlay.session_stopped().await;
    let call_count = fixture.presenter.calls().len();
    tokio::time::advance(Duration::from_secs(2)).await;
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(fixture.presenter.calls().len(), call_count);
    assert_eq!(fixture.overlay.current_scene().await, None);
}

#[tokio::test]
async fn async_render_failure_clears_visible_state_and_first_retry_reshows() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    assert!(fixture.overlay.toggle().await.expect("initial show"));
    let failed_generation = fixture.presenter.lifecycle_generation();
    let calls_before_failure = fixture.presenter.calls().len();

    fixture
        .overlay
        .handle_renderer_failure(
            failed_generation,
            OverlayError::Presenter("swap_buffers failed".into()),
        )
        .await;

    let status = fixture.status.last().expect("retained failure");
    assert_eq!(status.state, OverlayRuntimeState::Failed);
    assert_eq!(status.recovery, Some(OverlayRecoveryAction::Retry));
    assert!(status
        .reason
        .as_deref()
        .is_some_and(|reason| reason.contains("swap_buffers")));
    assert_eq!(
        fixture.overlay.current_scene().await,
        None,
        "a failed renderer must not retain presented state"
    );

    // The frontend's Retry is the ordinary toggle. Because the failure reset
    // visibility, the first call must show again rather than take the hide
    // branch and silently clear the notice.
    assert!(
        fixture.overlay.toggle().await.expect("first retry shows"),
        "retry must report a visible overlay"
    );
    let calls = fixture.presenter.calls();
    assert!(calls.len() > calls_before_failure);
    assert!(matches!(calls.last(), Some(PresenterCall::Show(_, _))));
    assert_eq!(
        fixture.status.last().map(|status| status.state),
        Some(OverlayRuntimeState::Visible)
    );
    assert!(
        fixture.presenter.lifecycle_generation() > failed_generation,
        "retry must run in a new renderer generation"
    );
}

#[tokio::test]
async fn a_late_render_failure_from_a_previous_session_is_ignored() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    assert!(fixture.overlay.toggle().await.expect("first session show"));
    let old_generation = fixture.presenter.lifecycle_generation();

    fixture.overlay.session_stopped().await;
    fixture.start(SubtitleSource::Ocr).await;
    assert!(fixture.overlay.toggle().await.expect("new session show"));
    let calls_before = fixture.presenter.calls().len();

    fixture
        .overlay
        .handle_renderer_failure(
            old_generation,
            OverlayError::Presenter("old swap failure".into()),
        )
        .await;

    assert_eq!(
        fixture.status.last().map(|status| status.state),
        Some(OverlayRuntimeState::Visible),
        "an old session's failure must not replace the new session's state"
    );
    assert!(fixture.overlay.current_scene().await.is_some());
    assert_eq!(fixture.presenter.calls().len(), calls_before);
}

#[tokio::test]
async fn a_duplicate_render_failure_cannot_clear_a_recovered_overlay() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;
    assert!(fixture.overlay.toggle().await.expect("initial show"));
    let failed_generation = fixture.presenter.lifecycle_generation();
    fixture
        .overlay
        .handle_renderer_failure(
            failed_generation,
            OverlayError::Presenter("first failure".into()),
        )
        .await;
    assert!(fixture.overlay.toggle().await.expect("retry show"));

    // The rendered failure callback can be delivered more than once (for
    // example a render thread racing a retry). The generation it carries is
    // now retired, so it must be dropped.
    fixture
        .overlay
        .handle_renderer_failure(
            failed_generation,
            OverlayError::Presenter("duplicate failure".into()),
        )
        .await;

    assert_eq!(
        fixture.status.last().map(|status| status.state),
        Some(OverlayRuntimeState::Visible)
    );
    assert!(fixture.overlay.current_scene().await.is_some());
}

#[tokio::test]
async fn a_render_failure_after_ack_is_not_overwritten_by_the_show_acknowledgement() {
    let fixture = Fixture::new(OverlaySettings::default());
    fixture.start(SubtitleSource::Ocr).await;

    // The asynchronous failure is applied after the toggle returned success.
    // The final retained state must be `failed`, and the next toggle must try
    // to show rather than hiding the already-retired window.
    assert!(fixture.overlay.toggle().await.expect("show acknowledged"));
    let generation = fixture.presenter.lifecycle_generation();
    fixture
        .overlay
        .handle_renderer_failure(
            generation,
            OverlayError::Presenter("failure immediately after ack".into()),
        )
        .await;

    assert_eq!(
        fixture.status.last().map(|status| status.state),
        Some(OverlayRuntimeState::Failed)
    );
    assert!(fixture.overlay.toggle().await.expect("retry shows"));
    assert_eq!(
        fixture.status.last().map(|status| status.state),
        Some(OverlayRuntimeState::Visible)
    );
}
