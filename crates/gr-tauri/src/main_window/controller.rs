//! Park/restore transition ownership for the `"main"` window.
//!
//! The Tauri window registry says whether a window exists, but it cannot say
//! whether an accepted navigation has finished loading. Session start dismisses
//! the window from an async command while tray, shortcut and teardown paths can
//! show or navigate it from other threads. Reading and writing the saved URL
//! around individual Tauri calls therefore loses intent:
//!
//! - a `dismiss` could save `U`, then a `show` could take `U` and navigate to
//!   it, then the original `dismiss` could blank/hide afterwards; the next
//!   `show` saw no target and stayed blank;
//! - a failed restore could put its stale URL back after a newer `show_at`;
//! - clearing the saved URL when a navigation was merely accepted let a rapid
//!   dismiss observe a still-blank page and drop the target.
//!
//! [`MainWindowController`] gives every operation one transition owner. The
//! lock is held across the complete decision and its non-blocking Tauri setters,
//! never across a window-building call or a blocking URL/visibility getter, so
//! a main-thread callback cannot deadlock waiting for a worker that is itself
//! waiting for the main thread. The restore route is authoritative and is not
//! cleared when a navigation is accepted; only an explicit newer route, a
//! completed-route report, a successful observation of a newer live URL, or a
//! destroy replaces it.
//!
//! Tauri exposes navigation request acceptance, not SPA route completion: a
//! `history.pushState` navigation produces no page-load callback. The root
//! layout therefore reports every `afterNavigate` completion through the
//! `main_window_route_reached` command. That report — not a timeout or a URL
//! getter guess — clears the accepted target or records a newer user route.
//!
//! Window creation is the one operation outside the transition because
//! `WebviewWindowBuilder::build` waits for the event loop. It runs under a
//! separate builder lock and reconciles with the newest desired state when it
//! completes, so a dismiss/show/show_at/destroy that lands while the window is
//! being built cannot be lost.

use std::sync::Arc;

use parking_lot::Mutex;
use serde::Serialize;
use specta::Type;
use tauri::Runtime;
use tauri_specta::Event;

use super::host::{MainWindowHost, TauriMainWindowHost};
#[cfg(target_os = "linux")]
use super::state::{about_blank, restore_url, same_origin};
use super::state::{
    app_origin, app_route, fallback_origin, is_parked, resolve_route, Desired, Pending, Phase,
    WindowState,
};

/// Asks the frontend to navigate. Emitted only when the main window already
/// exists — when it has to be recreated the route goes straight into the
/// window's URL instead, so there is no listener to race.
///
/// `route` is root-relative (`/settings/system?tab=audio`), never a path
/// relative to the current page. `request_id` is returned by the root layout in
/// the completion report so the controller can tell this navigation's
/// completion from an older page observation.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct NavigateRequested {
    pub route: String,
    pub request_id: u32,
}

/// Centralized main-window lifecycle. On session start the main window is
/// removed from the desktop so only the overlay (if any) remains visible. On
/// session stop and from the tray menu's "Pokaż okno" entry the window is
/// shown and focused, or recreated if it was destroyed by another platform
/// path.
pub struct MainWindowController {
    pub(super) host: Arc<dyn MainWindowHost>,
    pub(super) build_lock: Mutex<()>,
    pub(super) state: Mutex<WindowState>,
}

impl std::fmt::Debug for MainWindowController {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.state.lock();
        formatter
            .debug_struct("MainWindowController")
            .field("phase", &state.phase)
            .field("desired", &state.desired)
            .field("route", &state.route)
            .field("generation", &state.generation)
            .finish_non_exhaustive()
    }
}

impl MainWindowController {
    /// Creates the controller over the live Tauri window. Registered as
    /// Tauri-managed state in `lib.rs` so tray callbacks and commands can reach
    /// it.
    pub fn new<R: Runtime>(app: tauri::AppHandle<R>) -> Self {
        Self::with_host(Arc::new(TauriMainWindowHost::new(app)))
    }

    /// Test seam: the controller runs unchanged over a controllable host.
    pub(super) fn with_host(host: Arc<dyn MainWindowHost>) -> Self {
        let default_path = host.default_route_path();
        let current = host.current_url().ok();
        let exists = host.exists();
        let origin = current
            .as_ref()
            .map(app_origin)
            .unwrap_or_else(fallback_origin);
        let (phase, route) = match current.as_ref() {
            Some(url) if exists && !is_parked(url) => (Phase::Live, Some(url.clone())),
            Some(_) if exists => (Phase::Parked, None),
            _ if exists => (Phase::Live, None),
            _ => (Phase::Absent, None),
        };
        Self {
            host,
            build_lock: Mutex::new(()),
            state: Mutex::new(WindowState {
                phase,
                desired: if exists {
                    Desired::Visible
                } else {
                    Desired::Absent
                },
                route,
                origin,
                default_path,
                pending: None,
                generation: 0,
                route_revision: 0,
                next_request_id: 0,
            }),
        }
    }

    /// Shows the main window — recreates it if another platform path destroyed
    /// it (e.g. mid-session). When the window already exists, restores a
    /// parked Linux page, then unminimizes + shows + focuses it, leaving its
    /// size and position alone.
    pub fn show(&self) {
        let mut state = self.state.lock();
        state.generation += 1;
        state.desired = Desired::Visible;
        if !self.host.exists() {
            state.phase = Phase::Absent;
            drop(state);
            if let Err(error) = self.build() {
                tracing::warn!(%error, "failed to recreate main window");
            }
            return;
        }
        if state.phase == Phase::Absent {
            state.phase = Phase::Live;
        }
        #[cfg(target_os = "linux")]
        if state.phase == Phase::Parked {
            self.restore_parked(&mut state);
        }
        #[cfg(not(target_os = "linux"))]
        if state.phase == Phase::Parked {
            // Only Linux parks a page. Recover to a normal live state if a
            // platform-specific observation ever reports otherwise.
            state.phase = Phase::Live;
        }
        self.present(&mut state);
    }

    /// Reloads the authoritative route into the still-live Linux webview. The
    /// process is reused, so showing the window never needs a second
    /// `WebKitWebProcess`. A failed request keeps the route for the next show
    /// and leaves the page marked parked rather than pretending it restored.
    #[cfg(target_os = "linux")]
    fn restore_parked(&self, state: &mut WindowState) {
        let Some(url) = restore_url(state) else {
            tracing::warn!("main window has no saved route to restore");
            return;
        };
        state.pending = Some(Pending {
            url: url.clone(),
            request_id: None,
        });
        match self.host.navigate(url) {
            Ok(()) => state.phase = Phase::Restoring,
            Err(error) => {
                tracing::warn!(%error, "failed to restore parked main window URL");
                state.phase = Phase::Parked;
            }
        }
    }

    /// Removes the main window from the desktop without exiting the app.
    ///
    /// Linux keeps the shared WebKit web context (and its web process) alive
    /// for the app lifetime in Tauri's runtime, so destroying the window does
    /// not release that process. Recreating the window then adds a second
    /// process while the first remains resident. Instead, park the page on
    /// `about:blank` (releasing the frontend's DOM/JS memory) and hide the
    /// window; `show` reloads the saved route in the same process. Other
    /// platforms keep the destroy/recreate lifecycle, where the webview
    /// runtime releases its process with the window.
    pub fn dismiss(&self) {
        #[cfg(target_os = "linux")]
        self.park();
        #[cfg(not(target_os = "linux"))]
        self.destroy();
    }

    /// Parks the Linux page without losing the route it should return to.
    ///
    /// The live URL is observed before the transition is taken because it is a
    /// blocking getter. The generation and route revision read at the same time
    /// prove the observation still describes the current intent: if a newer
    /// `show_at` or completed-route report landed while the getter waited, that
    /// newer route wins instead of being overwritten by this older observation.
    #[cfg(target_os = "linux")]
    fn park(&self) {
        let (generation, route_revision) = {
            let state = self.state.lock();
            (state.generation, state.route_revision)
        };
        let observed = if self.host.exists() {
            match self.host.current_url() {
                Ok(url) => Some(url),
                Err(error) => {
                    tracing::warn!(%error, "failed to read main window URL");
                    None
                }
            }
        } else {
            None
        };

        let mut state = self.state.lock();
        let observation_is_current =
            state.generation == generation && state.route_revision == route_revision;
        state.generation += 1;
        state.desired = Desired::Parked;

        if !self.host.exists() {
            state.phase = Phase::Absent;
            return;
        }

        if observation_is_current {
            if let Some(url) = observed.filter(|url| !is_parked(url)) {
                let acceptable = match state.pending.as_ref() {
                    None => true,
                    Some(pending) => pending.url == url,
                };
                if acceptable && same_origin(&url, &state.origin) {
                    state.route = Some(url);
                    state.pending = None;
                }
            }
        }

        // Always request the blank park page. It is idempotent when the page is
        // already blank, and retries a park navigation that failed earlier
        // instead of leaving a live hidden page resident.
        self.log("park page", self.host.navigate(about_blank()));
        self.log("hide", self.host.hide());
        state.phase = Phase::Parked;
    }

    /// Destroys the main window without exiting the app. The tray keeps the
    /// process alive; "Pokaż okno" recreates it. Used by platforms whose
    /// webview runtime releases its process with the window.
    pub fn destroy(&self) {
        let mut state = self.state.lock();
        state.generation += 1;
        state.desired = Desired::Absent;
        state.route = None;
        state.pending = None;
        state.phase = Phase::Absent;
        if self.host.exists() {
            self.log("destroy", self.host.destroy());
        }
    }

    /// Brings the main window up on `route`. If the window has to be built,
    /// the route becomes its start URL — the frontend lands there directly,
    /// with no listener to wait for. A parked Linux page is navigated to the
    /// route before showing; a live page is asked to navigate.
    ///
    /// `route` is root-relative (`/settings/system?tab=audio`) or a full URL on
    /// the app origin. It is resolved against the stable app origin, never
    /// against the current nested page.
    pub fn show_at(&self, route: &str) {
        let mut state = self.state.lock();
        state.generation += 1;
        state.desired = Desired::Visible;
        let Some(target) = resolve_route(&state.origin, route) else {
            tracing::warn!(route, "ignoring main window route outside the app origin");
            if !self.host.exists() {
                state.phase = Phase::Absent;
                drop(state);
                if let Err(error) = self.build() {
                    tracing::warn!(%error, "failed to open main window at route");
                }
                return;
            }
            self.present(&mut state);
            return;
        };
        state.route = Some(target.clone());

        if !self.host.exists() {
            state.phase = Phase::Absent;
            drop(state);
            if let Err(error) = self.build() {
                tracing::warn!(%error, "failed to open main window at route");
            }
            return;
        }

        if state.phase == Phase::Live {
            // A live SPA navigation is delivered to the frontend and its
            // completion is reported back with this request id. Keep the
            // accepted target pending until that report arrives: a dismiss that
            // runs before the frontend moves still observes the old URL, and
            // that observation must not replace the newer explicit route.
            let event_route = app_route(&target, &state.origin).unwrap_or_else(|| {
                // `resolve_route` already proved this is an app URL; keep a
                // root-relative fallback rather than emitting a naked path.
                let path = target.path().to_owned();
                match target.query() {
                    Some(query) => format!("{path}?{query}"),
                    None => path,
                }
            });
            state.next_request_id = state.next_request_id.wrapping_add(1);
            let request_id = state.next_request_id;
            state.pending = Some(Pending {
                url: target.clone(),
                request_id: Some(request_id),
            });
            if let Err(error) = self.host.emit_navigate(&event_route, request_id) {
                tracing::warn!(%error, "failed to emit navigation request");
                // The listener is the only way to navigate a live page
                // without replacing it, but losing the request must not lose
                // the route. Fall back to a direct navigation.
                state.pending = Some(Pending {
                    url: target.clone(),
                    request_id: None,
                });
                match self.host.navigate(target) {
                    Ok(()) => state.phase = Phase::Restoring,
                    Err(error) => {
                        tracing::warn!(%error, "failed to navigate main window");
                        state.phase = Phase::Parked;
                    }
                }
            }
        } else {
            state.pending = Some(Pending {
                url: target.clone(),
                request_id: None,
            });
            match self.host.navigate(target) {
                Ok(()) => state.phase = Phase::Restoring,
                Err(error) => {
                    tracing::warn!(%error, "failed to navigate main window");
                    state.phase = Phase::Parked;
                }
            }
        }
        self.present(&mut state);
    }

    /// Records a route the SPA has actually completed.
    ///
    /// The root layout calls this from `afterNavigate`, so it is a completion
    /// signal rather than a guess based on URL getters. A report can:
    ///
    /// - complete the accepted target when it matches it exactly or carries the
    ///   emitted request id (the route may differ after a redirect), or
    /// - replace the route once nothing is pending, which preserves a user's
    ///   ordinary navigation after a tray request completed.
    ///
    /// While a target is pending, any other report is an older page observation
    /// (the initial page load, or a navigation that was still in flight when the
    /// request arrived) and must not steal the newer intent.
    pub(crate) fn observe_route(&self, route: &str, request_id: Option<u32>) {
        let mut state = self.state.lock();
        let Some(url) = resolve_route(&state.origin, route) else {
            tracing::warn!(route, "ignoring completed route outside the app origin");
            return;
        };
        match state.pending.as_ref() {
            Some(pending) => {
                let request_matches = request_id.is_some() && pending.request_id == request_id;
                if pending.url != url && !request_matches {
                    return;
                }
                state.route = Some(url);
                state.pending = None;
            }
            None => state.route = Some(url),
        }
        state.route_revision += 1;
    }

    /// Brings the main window back after a session: shows the parked window
    /// when it still exists, otherwise rebuilds it at its remembered route.
    pub fn recreate(&self) -> Result<(), String> {
        {
            let mut state = self.state.lock();
            state.generation += 1;
            state.desired = Desired::Visible;
        }
        if self.host.exists() {
            self.show();
            Ok(())
        } else {
            self.build()
        }
    }

    /// Toggles the window between visible and dismissed. Backs the tray icon's
    /// left-click, so the toggle rule stays with the rest of the main-window
    /// lifecycle policy instead of in the tray dispatcher. The window object
    /// can exist while hidden on Linux, so visibility — not existence — drives
    /// the decision; the destroy/recreate platforms still fall through to
    /// `show` when the window is gone.
    pub fn toggle(&self) {
        match self.host.is_visible() {
            Ok(true) => self.dismiss(),
            Ok(false) => self.show(),
            Err(error) => {
                tracing::warn!(%error, "failed to read main window visibility");
                self.show();
            }
        }
    }

    /// Applies show/focus after a transition decided the page state. A failed
    /// restore still presents the window so the user sees the retryable state
    /// instead of a silently missing UI; the route remains saved for the next
    /// show.
    fn present(&self, state: &mut WindowState) {
        if state.phase == Phase::Absent {
            state.phase = Phase::Live;
        }
        self.log("unminimize", self.host.unminimize());
        self.log("show", self.host.show());
        self.log("focus", self.host.focus());
    }

    pub(super) fn log(&self, action: &'static str, result: Result<(), String>) {
        if let Err(error) = result {
            tracing::warn!(%error, action, "main window operation failed");
        }
    }
}
