//! Main-window transition tests. Parking, the host seam and every
//! dismiss/show interleaving exercise the Linux policy; the non-Linux path is
//! destroy/recreate and is covered by the platform build check and the shared
//! build/reconcile tests in the crate's normal test suite.
#![cfg(target_os = "linux")]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

use parking_lot::Mutex;
use tauri::Url;

use super::host::MainWindowHost;
use super::MainWindowController;

const BASE: &str = "tauri://localhost/";
const START: &str = "tauri://localhost/session";

#[cfg(target_os = "linux")]
mod tauri_window {
    use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
    use tauri::utils::config::WindowConfig;
    use tauri::Manager;

    use super::super::{MainWindowController, MAIN_LABEL};

    fn app_with_main_window_config() -> tauri::App<MockRuntime> {
        let mut context = mock_context(noop_assets());
        let config: WindowConfig = serde_json::from_value(serde_json::json!({
            "label": MAIN_LABEL,
            "url": "index.html",
            "visible": false
        }))
        .expect("main window config");
        context.config_mut().app.windows.push(config);
        mock_builder().build(context).expect("mock app")
    }

    fn build_main_window(app: &tauri::App<MockRuntime>) -> tauri::WebviewWindow<MockRuntime> {
        tauri::WebviewWindowBuilder::new(
            app,
            MAIN_LABEL,
            tauri::WebviewUrl::App("index.html".into()),
        )
        .visible(true)
        .build()
        .expect("main window")
    }

    #[test]
    fn dismiss_and_recreate_leave_one_reusable_window() {
        let app = app_with_main_window_config();
        let _window = build_main_window(&app);
        let controller = MainWindowController::new(app.handle().clone());

        controller.dismiss();

        // Parking keeps the webview/process alive so a later show reuses it.
        assert!(app.get_webview_window(MAIN_LABEL).is_some());

        controller.recreate().expect("recreate");
        assert!(app.get_webview_window(MAIN_LABEL).is_some());
        assert_eq!(app.webview_windows().len(), 1);
    }

    #[test]
    fn dismiss_parks_the_page_and_show_restores_the_same_window() {
        let app = app_with_main_window_config();
        let window = build_main_window(&app);
        let controller = MainWindowController::new(app.handle().clone());
        let initial_url = window.url().expect("initial URL");

        controller.dismiss();
        assert_eq!(
            app.get_webview_window(MAIN_LABEL)
                .expect("window stays")
                .url()
                .expect("parked URL")
                .as_str(),
            "about:blank"
        );

        controller.recreate().expect("restore");
        assert_eq!(
            app.get_webview_window(MAIN_LABEL)
                .expect("same window")
                .url()
                .expect("restored URL"),
            initial_url
        );
        assert_eq!(app.webview_windows().len(), 1);
    }

    #[test]
    fn show_at_while_parked_navigates_instead_of_emitting() {
        let app = app_with_main_window_config();
        let _window = build_main_window(&app);
        let controller = MainWindowController::new(app.handle().clone());

        controller.dismiss();
        controller.show_at("/settings");

        let url = app
            .get_webview_window(MAIN_LABEL)
            .expect("same window")
            .url()
            .expect("navigated URL");
        assert!(url.path().ends_with("/settings"), "unexpected URL: {url}");
        assert_eq!(app.webview_windows().len(), 1);
    }

    #[test]
    fn repeated_park_and_restore_reuse_the_window_and_route() {
        let app = app_with_main_window_config();
        let window = build_main_window(&app);
        let controller = MainWindowController::new(app.handle().clone());
        let initial_url = window.url().expect("initial URL");

        for _ in 0..3 {
            controller.dismiss();
            assert_eq!(
                app.get_webview_window(MAIN_LABEL)
                    .expect("window stays")
                    .url()
                    .expect("parked URL")
                    .as_str(),
                "about:blank"
            );
            controller.show();
            assert_eq!(
                app.get_webview_window(MAIN_LABEL)
                    .expect("same window")
                    .url()
                    .expect("restored URL"),
                initial_url
            );
            assert_eq!(app.webview_windows().len(), 1);
        }
    }

    #[test]
    fn dismiss_without_a_window_is_a_noop() {
        let app = app_with_main_window_config();
        let controller = MainWindowController::new(app.handle().clone());
        controller.dismiss();
        assert!(app.get_webview_window(MAIN_LABEL).is_none());
    }
}

/// One-shot pause point used by the fake host. The production controller runs
/// unchanged; only the window call is delayed, which is the scheduling gap the
/// real race exercised.
struct Pause {
    entered: mpsc::Sender<()>,
    release: mpsc::Receiver<()>,
}

struct Gate {
    entered: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
}

impl Gate {
    fn wait_entered(&self) {
        self.entered.recv().expect("operation reached the gate");
    }

    fn release(self) {
        let _ = self.release.send(());
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Navigate(String),
    Show,
    Hide,
    Unminimize,
    Focus,
    Destroy,
    Emit(String, u32),
    Build(String),
}

#[derive(Debug)]
struct Window {
    exists: bool,
    visible: bool,
    url: Url,
}

/// Controllable production-host substitute. It models Tauri's request
/// acceptance: `navigate` updates the URL immediately unless the test injects a
/// failure, and building creates the one window with the requested route.
struct FakeHost {
    window: Mutex<Window>,
    calls: Mutex<Vec<Call>>,
    builds: AtomicUsize,
    destroys: AtomicUsize,
    fail_next_navigate: AtomicBool,
    fail_next_build: AtomicBool,
    /// Models a request Tauri accepted but whose page load has not run: the
    /// call succeeds and the recorded live URL stays where it was.
    keep_url_on_navigate: AtomicBool,
    pause_url: Mutex<Option<Pause>>,
    pause_navigate: Mutex<Option<Pause>>,
    pause_build_before: Mutex<Option<Pause>>,
    pause_build_after: Mutex<Option<Pause>>,
    default_path: String,
}

impl FakeHost {
    fn running() -> Arc<Self> {
        Self::new(true)
    }

    fn at(url: &str) -> Arc<Self> {
        let host = Self::new(true);
        host.set_url(url);
        host
    }

    fn without_window() -> Arc<Self> {
        Self::new(false)
    }

    fn new(exists: bool) -> Arc<Self> {
        Arc::new(Self {
            window: Mutex::new(Window {
                exists,
                visible: exists,
                url: Url::parse(START).expect("test URL"),
            }),
            calls: Mutex::new(Vec::new()),
            builds: AtomicUsize::new(0),
            destroys: AtomicUsize::new(0),
            fail_next_navigate: AtomicBool::new(false),
            fail_next_build: AtomicBool::new(false),
            keep_url_on_navigate: AtomicBool::new(false),
            pause_url: Mutex::new(None),
            pause_navigate: Mutex::new(None),
            pause_build_before: Mutex::new(None),
            pause_build_after: Mutex::new(None),
            default_path: "session".to_owned(),
        })
    }

    fn pause_current_url(&self) -> Gate {
        Self::install(&self.pause_url)
    }

    fn pause_navigate(&self) -> Gate {
        Self::install(&self.pause_navigate)
    }

    fn pause_build_before_create(&self) -> Gate {
        Self::install(&self.pause_build_before)
    }

    fn pause_build_after_create(&self) -> Gate {
        Self::install(&self.pause_build_after)
    }

    fn install(slot: &Mutex<Option<Pause>>) -> Gate {
        let (entered, entered_rx) = mpsc::channel();
        let (release_tx, release) = mpsc::channel();
        *slot.lock() = Some(Pause { entered, release });
        Gate {
            entered: entered_rx,
            release: release_tx,
        }
    }

    fn wait(slot: &Mutex<Option<Pause>>) {
        let pause = slot.lock().take();
        if let Some(pause) = pause {
            let _ = pause.entered.send(());
            let _ = pause.release.recv();
        }
    }

    fn fail_next_navigate(&self) {
        self.fail_next_navigate.store(true, Ordering::SeqCst);
    }

    fn fail_next_build(&self) {
        self.fail_next_build.store(true, Ordering::SeqCst);
    }

    fn keep_url_on_navigate(&self, keep: bool) {
        self.keep_url_on_navigate.store(keep, Ordering::SeqCst);
    }

    fn url(&self) -> String {
        self.window.lock().url.to_string()
    }

    fn set_url(&self, url: &str) {
        self.window.lock().url = Url::parse(url).expect("test URL");
    }

    fn emitted(&self) -> Vec<(String, u32)> {
        self.calls
            .lock()
            .iter()
            .filter_map(|call| match call {
                Call::Emit(route, request_id) => Some((route.clone(), *request_id)),
                _ => None,
            })
            .collect()
    }

    fn visible(&self) -> bool {
        self.window.lock().visible
    }

    fn exists(&self) -> bool {
        self.window.lock().exists
    }

    fn builds(&self) -> usize {
        self.builds.load(Ordering::SeqCst)
    }

    fn destroys(&self) -> usize {
        self.destroys.load(Ordering::SeqCst)
    }

    fn navigations(&self) -> Vec<String> {
        self.calls
            .lock()
            .iter()
            .filter_map(|call| match call {
                Call::Navigate(url) => Some(url.clone()),
                _ => None,
            })
            .collect()
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().clone()
    }
}

impl MainWindowHost for FakeHost {
    fn exists(&self) -> bool {
        self.window.lock().exists
    }

    fn current_url(&self) -> Result<Url, String> {
        let url = self.window.lock().url.clone();
        Self::wait(&self.pause_url);
        Ok(url)
    }

    fn is_visible(&self) -> Result<bool, String> {
        let window = self.window.lock();
        if window.exists {
            Ok(window.visible)
        } else {
            Err("main window is not available".to_owned())
        }
    }

    fn navigate(&self, url: Url) -> Result<(), String> {
        self.calls.lock().push(Call::Navigate(url.to_string()));
        Self::wait(&self.pause_navigate);
        if self.fail_next_navigate.swap(false, Ordering::SeqCst) {
            return Err("injected navigation failure".to_owned());
        }
        let mut window = self.window.lock();
        if !window.exists {
            return Err("main window is not available".to_owned());
        }
        if !self.keep_url_on_navigate.load(Ordering::SeqCst) {
            window.url = url;
        }
        Ok(())
    }

    fn show(&self) -> Result<(), String> {
        self.calls.lock().push(Call::Show);
        let mut window = self.window.lock();
        if !window.exists {
            return Err("main window is not available".to_owned());
        }
        window.visible = true;
        Ok(())
    }

    fn hide(&self) -> Result<(), String> {
        self.calls.lock().push(Call::Hide);
        let mut window = self.window.lock();
        if !window.exists {
            return Err("main window is not available".to_owned());
        }
        window.visible = false;
        Ok(())
    }

    fn unminimize(&self) -> Result<(), String> {
        self.calls.lock().push(Call::Unminimize);
        Ok(())
    }

    fn focus(&self) -> Result<(), String> {
        self.calls.lock().push(Call::Focus);
        Ok(())
    }

    fn destroy(&self) -> Result<(), String> {
        self.calls.lock().push(Call::Destroy);
        let mut window = self.window.lock();
        if window.exists {
            window.exists = false;
            window.visible = false;
            self.destroys.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    }

    fn emit_navigate(&self, route: &str, request_id: u32) -> Result<(), String> {
        self.calls
            .lock()
            .push(Call::Emit(route.to_owned(), request_id));
        if self.window.lock().exists {
            Ok(())
        } else {
            Err("main window is not available".to_owned())
        }
    }

    fn build(&self, route: &str) -> Result<(), String> {
        Self::wait(&self.pause_build_before);
        if self.fail_next_build.swap(false, Ordering::SeqCst) {
            return Err("injected build failure".to_owned());
        }
        self.calls.lock().push(Call::Build(route.to_owned()));
        {
            let mut window = self.window.lock();
            if !window.exists {
                window.exists = true;
                window.visible = false;
                window.url = Url::parse(BASE)
                    .expect("test base URL")
                    .join(route)
                    .expect("test route");
                self.builds.fetch_add(1, Ordering::SeqCst);
            }
        }
        Self::wait(&self.pause_build_after);
        Ok(())
    }

    fn default_route_path(&self) -> String {
        self.default_path.clone()
    }
}

#[test]
fn dismiss_observed_route_cannot_be_lost_to_a_racing_show() {
    let host = FakeHost::running();
    let controller = Arc::new(MainWindowController::with_host(host.clone()));
    let gate = host.pause_current_url();

    let dismiss_controller = controller.clone();
    let dismiss = thread::spawn(move || dismiss_controller.dismiss());
    gate.wait_entered();

    // The old code allowed this show to take the route the dismiss had just
    // observed; the dismiss then blanked the page and the next show had no
    // target. The transition owner must end parked with the route retained.
    controller.show();
    gate.release();
    dismiss.join().expect("dismiss thread");

    assert!(!host.visible());
    assert_eq!(host.url(), "about:blank");
    assert_eq!(host.builds(), 0);

    controller.show();
    assert!(host.visible());
    assert_eq!(host.url(), START);
    assert_eq!(host.builds(), 0);
}

#[test]
fn show_waits_for_the_park_transition_and_then_restores() {
    let host = FakeHost::running();
    let controller = Arc::new(MainWindowController::with_host(host.clone()));
    let gate = host.pause_navigate();

    // The dismiss owns the transition and is paused inside its navigation
    // call. A show started now must queue behind the whole transition instead
    // of interleaving a restore before the park finishes.
    let dismiss_controller = controller.clone();
    let dismiss = thread::spawn(move || dismiss_controller.dismiss());
    gate.wait_entered();
    let show_controller = controller.clone();
    let show = thread::spawn(move || show_controller.show());
    gate.release();
    dismiss.join().expect("dismiss thread");
    show.join().expect("show thread");

    assert!(host.visible());
    assert_eq!(host.url(), START);
    assert_eq!(host.builds(), 0);
    assert_eq!(
        host.navigations(),
        vec!["about:blank".to_owned(), START.to_owned()]
    );
}

#[test]
fn failed_restore_keeps_the_route_and_a_newer_explicit_route_wins() {
    let host = FakeHost::running();
    let controller = MainWindowController::with_host(host.clone());

    controller.dismiss();
    host.fail_next_navigate();
    controller.show();
    assert!(host.visible());
    assert_eq!(host.url(), "about:blank", "restore failed as injected");

    // The failed restore left `session` saved. A newer explicit route replaces
    // it, and no later dismiss/show may resurrect the stale URL.
    controller.show_at("/settings/system");
    assert_eq!(host.url(), "tauri://localhost/settings/system");

    controller.dismiss();
    controller.show();
    assert_eq!(host.url(), "tauri://localhost/settings/system");
    assert_eq!(host.builds(), 0);
    assert_eq!(host.destroys(), 0);
}

#[test]
fn repeated_dismiss_while_restore_is_pending_keeps_the_target() {
    let host = FakeHost::running();
    let controller = MainWindowController::with_host(host.clone());

    controller.dismiss();
    // Acceptance moves the phase to Restoring; the page load is not
    // observable, so this is the "navigation pending" window.
    controller.show();
    controller.dismiss();
    controller.dismiss();
    controller.show();

    assert!(host.visible());
    assert_eq!(host.url(), START);
    let session_navigations = host
        .navigations()
        .iter()
        .filter(|url| url.as_str() == START)
        .count();
    assert_eq!(session_navigations, 2);
    assert_eq!(host.builds(), 0);
}

#[test]
fn accepted_direct_navigation_survives_a_dismiss_before_the_page_moves() {
    let host = FakeHost::without_window();
    let controller = MainWindowController::with_host(host.clone());
    controller.recreate().expect("initial build");

    host.keep_url_on_navigate(true);
    controller.show_at("/settings/system");
    assert_eq!(host.url(), START, "page load is still pending");

    // The dismiss sees the old URL, but the accepted request is newer than
    // that observation and must remain the restore target.
    controller.dismiss();
    host.keep_url_on_navigate(false);
    controller.show();
    assert_eq!(host.url(), "tauri://localhost/settings/system");
    assert_eq!(host.builds(), 1);
}

#[test]
fn accepted_live_navigation_request_survives_a_dismiss_before_the_page_moves() {
    let host = FakeHost::running();
    let controller = MainWindowController::with_host(host.clone());

    // A live page only receives a SPA navigation request. Acceptance does not
    // mean the frontend has moved, so a dismiss in that window still observes
    // the old URL. The explicit request must remain the restore target.
    controller.show_at("/settings/system");
    assert_eq!(host.url(), START, "frontend has not navigated yet");

    controller.dismiss();
    assert_eq!(host.url(), "about:blank");

    controller.show();
    assert_eq!(host.url(), "tauri://localhost/settings/system");
    assert_eq!(host.builds(), 0);
    assert_eq!(host.destroys(), 0);
}

#[test]
fn newer_explicit_route_lands_when_a_build_completes() {
    let host = FakeHost::without_window();
    let controller = Arc::new(MainWindowController::with_host(host.clone()));
    let gate = host.pause_build_after_create();

    let show_controller = controller.clone();
    let show = thread::spawn(move || show_controller.show());
    gate.wait_entered();

    controller.show_at("/settings/system");
    gate.release();
    show.join().expect("show thread");

    assert!(host.exists());
    assert_eq!(host.url(), "tauri://localhost/settings/system");
    assert_eq!(host.builds(), 1);
}

#[test]
fn destroy_during_build_removes_the_new_window_and_recreate_retries() {
    let host = FakeHost::without_window();
    let controller = Arc::new(MainWindowController::with_host(host.clone()));
    let gate = host.pause_build_before_create();

    let build_controller = controller.clone();
    let build = thread::spawn(move || build_controller.recreate());
    gate.wait_entered();

    controller.destroy();
    gate.release();
    build
        .join()
        .expect("build thread")
        .expect("build completion");

    assert!(!host.exists());
    assert_eq!(host.builds(), 1);
    assert_eq!(host.destroys(), 1);

    controller.recreate().expect("retry build");
    assert!(host.exists());
    assert_eq!(host.builds(), 2);
}

#[test]
fn failed_build_keeps_the_window_absent_and_retries() {
    let host = FakeHost::without_window();
    let controller = MainWindowController::with_host(host.clone());

    host.fail_next_build();
    assert!(controller.recreate().is_err());
    assert!(!host.exists());

    controller.recreate().expect("retry build");
    assert!(host.exists());
    assert_eq!(host.builds(), 1);
}

#[test]
fn failed_restore_retries_on_the_next_show() {
    let host = FakeHost::running();
    let controller = MainWindowController::with_host(host.clone());

    controller.dismiss();
    host.fail_next_navigate();
    controller.show();
    assert_eq!(host.url(), "about:blank");

    controller.show();
    assert!(host.visible());
    assert_eq!(host.url(), START);
    assert_eq!(host.builds(), 0);
}

#[test]
fn toggle_uses_visibility_and_reuses_the_window() {
    let host = FakeHost::running();
    let controller = MainWindowController::with_host(host.clone());

    controller.toggle();
    assert!(!host.visible());
    assert_eq!(host.url(), "about:blank");

    controller.toggle();
    assert!(host.visible());
    assert_eq!(host.url(), START);
    assert_eq!(host.builds(), 0);
    assert_eq!(
        host.calls()
            .into_iter()
            .filter(|call| matches!(call, Call::Navigate(url) if url == "about:blank"))
            .count(),
        1
    );
}

#[test]
fn show_at_from_a_nested_parked_page_keeps_the_root_relative_route() {
    let host = FakeHost::at("tauri://localhost/settings/system");
    let controller = MainWindowController::with_host(host.clone());

    controller.dismiss();
    controller.show_at("/session?tab=wizard");

    assert_eq!(
        host.navigations(),
        vec![
            "about:blank".to_owned(),
            "tauri://localhost/session?tab=wizard".to_owned()
        ]
    );
    assert_eq!(host.url(), "tauri://localhost/session?tab=wizard");
    assert_eq!(host.builds(), 0);
}

#[test]
fn live_show_at_from_a_nested_page_emits_a_root_relative_route_with_query() {
    let host = FakeHost::at("tauri://localhost/settings/system");
    let controller = MainWindowController::with_host(host.clone());

    controller.show_at("/session?tab=wizard");

    assert_eq!(
        host.emitted(),
        vec![("/session?tab=wizard".to_owned(), 1)],
        "the SPA event must resolve from the origin root, not the nested page"
    );
    assert_eq!(host.url(), "tauri://localhost/settings/system");

    host.set_url("tauri://localhost/session?tab=wizard");
    controller.observe_route("/session?tab=wizard", Some(1));
    controller.dismiss();
    controller.show();

    assert_eq!(host.url(), "tauri://localhost/session?tab=wizard");
    assert_eq!(host.builds(), 0);
}

#[test]
fn completed_request_then_user_navigation_keeps_the_newer_route() {
    let host = FakeHost::running();
    let controller = MainWindowController::with_host(host.clone());

    controller.show_at("/settings/system");
    let (_, request_id) = host.emitted().pop().expect("navigation request");

    // The requested route completed before the user navigated again.
    host.set_url("tauri://localhost/settings/system");
    controller.observe_route("/settings/system", Some(request_id));

    host.set_url("tauri://localhost/library/installed?sort=name");
    controller.observe_route("/library/installed?sort=name", None);

    controller.dismiss();
    assert_eq!(host.url(), "about:blank");
    controller.show();

    assert_eq!(host.url(), "tauri://localhost/library/installed?sort=name");
    assert_eq!(host.builds(), 0);
}

#[test]
fn stale_completed_route_report_cannot_replace_an_unfinished_request() {
    let host = FakeHost::running();
    let controller = MainWindowController::with_host(host.clone());

    controller.show_at("/settings/system");
    // The initial page load (or an older navigation) completes after the
    // request was accepted but before the page moves to the target.
    controller.observe_route("/session", None);

    controller.dismiss();
    assert_eq!(host.url(), "about:blank");
    controller.show();

    assert_eq!(host.url(), "tauri://localhost/settings/system");
    assert_eq!(host.builds(), 0);
}

#[test]
fn request_id_completion_accepts_the_actual_redirected_route() {
    let host = FakeHost::running();
    let controller = MainWindowController::with_host(host.clone());

    controller.show_at("/");
    let (route, request_id) = host.emitted().pop().expect("navigation request");
    assert_eq!(route, "/");

    host.set_url("tauri://localhost/session");
    controller.observe_route("/session", Some(request_id));

    controller.dismiss();
    controller.show();
    assert_eq!(host.url(), "tauri://localhost/session");
}

#[test]
fn completed_route_report_during_park_observation_wins_over_the_older_url() {
    let host = FakeHost::running();
    let controller = Arc::new(MainWindowController::with_host(host.clone()));
    let gate = host.pause_current_url();

    let dismiss_controller = controller.clone();
    let dismiss = thread::spawn(move || dismiss_controller.dismiss());
    gate.wait_entered();

    // A user navigation completed while the dismiss was blocked reading the
    // old page URL. The report must win over that older observation.
    host.set_url("tauri://localhost/library/installed");
    controller.observe_route("/library/installed", None);
    gate.release();
    dismiss.join().expect("dismiss thread");

    controller.show();
    assert_eq!(host.url(), "tauri://localhost/library/installed");
    assert_eq!(host.builds(), 0);
}

#[test]
fn deep_nested_route_with_query_survives_repeated_hide_show() {
    let host = FakeHost::at("tauri://localhost/library/installed?filter=recent&page=2");
    let controller = MainWindowController::with_host(host.clone());

    for _ in 0..3 {
        controller.dismiss();
        assert_eq!(host.url(), "about:blank");
        controller.show();
        assert_eq!(
            host.url(),
            "tauri://localhost/library/installed?filter=recent&page=2"
        );
    }
    assert_eq!(host.builds(), 0);
}

#[test]
fn rebuilt_window_uses_app_paths_with_query() {
    let host = FakeHost::without_window();
    let controller = MainWindowController::with_host(host.clone());

    controller.show_at("/settings/system?tab=audio");
    assert_eq!(host.url(), "tauri://localhost/settings/system?tab=audio");

    controller.destroy();
    controller.show_at("/session?step=2");
    assert_eq!(host.url(), "tauri://localhost/session?step=2");

    let builds: Vec<String> = host
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Build(route) => Some(route),
            _ => None,
        })
        .collect();
    assert_eq!(
        builds,
        vec![
            "settings/system?tab=audio".to_owned(),
            "session?step=2".to_owned()
        ]
    );
}
