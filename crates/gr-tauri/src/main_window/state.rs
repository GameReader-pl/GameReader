//! Transition state and route helpers for the main-window controller.
//!
//! The types here are intentionally private to `main_window`: the controller
//! and its build/finalize path share them, while no other module can mutate the
//! authoritative route or desired visibility.
//!
//! Routes have three representations, kept separate on purpose:
//!
//! - [`Url`] is the canonical absolute app URL used for `Window::navigate` and
//!   comparisons.
//! - A root-relative app route (`/settings/system?tab=audio`) is the SPA/event
//!   contract. `Url::join` resolves it from the origin root, and the frontend
//!   `goto` treats it as absolute instead of relative to the current page.
//! - [`app_path`] is the relative filesystem-style path Tauri's
//!   `WebviewUrl::App` expects when a window is rebuilt
//!   (`settings/system?tab=audio`).

use tauri::Url;

/// The newest visibility intent. It survives a build that had to release the
/// transition lock, so the completed window can apply the intent that arrived
/// while it was being created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Desired {
    Visible,
    /// Linux: keep the webview and hide it on `about:blank`.
    #[cfg(target_os = "linux")]
    Parked,
    /// No window should exist on this platform (destroyed).
    Absent,
}

/// What the page is believed to be doing. "Restoring" means the controller has
/// accepted a navigation back to the app route but cannot observe the load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Absent,
    Loading,
    Live,
    Restoring,
    Parked,
}

/// An accepted navigation whose page completion cannot be observed through
/// Tauri's window API. A direct `Window::navigate` has no frontend request id and
/// clears only on an exact completed route. An emitted SPA navigation carries
/// the id the root layout returns with its completion report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Pending {
    pub(super) url: Url,
    pub(super) request_id: Option<u32>,
}

#[derive(Debug)]
pub(super) struct WindowState {
    pub(super) phase: Phase,
    pub(super) desired: Desired,
    /// Authoritative absolute route to restore. Kept while the page is parked or
    /// a restore is pending, and never cleared by request acceptance.
    pub(super) route: Option<Url>,
    /// An accepted navigation whose completion has not been acknowledged yet.
    /// While this is set and disagrees with the live URL a dismiss sees, that
    /// observation is stale: a request accepted just before the dismiss may not
    /// have run, or a completed route report may still be in flight.
    pub(super) pending: Option<Pending>,
    /// App origin (`scheme://host[:port]/`) used to resolve every root-relative
    /// route. It is deliberately not the last observed nested page: resolution
    /// must not depend on where the SPA currently is.
    pub(super) origin: Url,
    /// Configured start route, used when nothing has been observed yet.
    pub(super) default_path: String,
    /// Bumped by every public transition. A build completion compares it with
    /// the value it started under to detect a newer intent.
    pub(super) generation: u64,
    /// Bumped whenever a completed-navigation report changes the authoritative
    /// route. `park` snapshots it before reading the live URL, so a report that
    /// lands while the getter waits keeps its newer route instead of letting an
    /// older observation overwrite it.
    pub(super) route_revision: u64,
    /// Correlation id for the next emitted SPA navigation request.
    pub(super) next_request_id: u32,
}

#[cfg(target_os = "linux")]
pub(super) fn restore_url(state: &WindowState) -> Option<Url> {
    state
        .route
        .clone()
        .or_else(|| resolve_route(&state.origin, &state.default_path))
}

/// Coerces a caller-supplied app route to the root-relative contract. The
/// leading slash is what makes `Url::join` (and the frontend `goto`) resolve
/// from the origin rather than from the current nested page.
pub(super) fn root_relative(route: &str) -> String {
    let route = route.trim();
    if route.starts_with('/') {
        route.to_owned()
    } else {
        format!("/{route}")
    }
}

/// Resolves a root-relative app route, or a full URL on the app origin, into the
/// canonical absolute URL. Root-relative input is resolved against the stable
/// origin, never against the currently observed page path.
pub(super) fn resolve_route(origin: &Url, route: &str) -> Option<Url> {
    let route = route.trim();
    if route.is_empty() {
        return None;
    }
    let url = match Url::parse(route) {
        Ok(url) => url,
        Err(_) => origin.join(&root_relative(route)).ok()?,
    };
    same_origin(&url, origin).then_some(url)
}

pub(super) fn is_parked(url: &Url) -> bool {
    url.scheme() == "about"
}

pub(super) fn same_origin(left: &Url, right: &Url) -> bool {
    left.scheme() == right.scheme()
        && left.host_str() == right.host_str()
        && left.port_or_known_default() == right.port_or_known_default()
}

/// Root-relative app route (leading `/`, query preserved) for the SPA
/// navigation event and completed-route reports.
pub(super) fn app_route(url: &Url, origin: &Url) -> Option<String> {
    if !same_origin(url, origin) {
        return None;
    }
    let mut route = url.path().to_owned();
    if !route.starts_with('/') {
        route.insert(0, '/');
    }
    if let Some(query) = url.query() {
        route.push('?');
        route.push_str(query);
    }
    Some(route)
}

/// Relative path for Tauri's `WebviewUrl::App` builder form. Tauri joins this
/// value onto the app base with `Url::join`, so the `?` starts a real query
/// rather than becoming part of a filename.
pub(super) fn app_path(url: &Url) -> String {
    let path = url.path().trim_start_matches('/');
    let mut path = if path.is_empty() {
        "index.html".to_owned()
    } else {
        path.to_owned()
    };
    if let Some(query) = url.query() {
        path.push('?');
        path.push_str(query);
    }
    path
}

/// The stable app origin for an absolute app URL, with its path reset to `/` and
/// query/fragment removed.
pub(super) fn app_origin(url: &Url) -> Url {
    let mut origin = url.clone();
    origin.set_path("/");
    origin.set_query(None);
    origin.set_fragment(None);
    origin
}

/// The production app origin used before a live window URL has been observed.
/// Tauri serves the embedded frontend from `http://tauri.localhost` on Windows
/// and Android, and from `tauri://localhost` elsewhere.
pub(super) fn fallback_origin() -> Url {
    #[cfg(any(windows, target_os = "android"))]
    {
        Url::parse("http://tauri.localhost/").expect("http://tauri.localhost is a valid base URL")
    }
    #[cfg(not(any(windows, target_os = "android")))]
    {
        Url::parse("tauri://localhost/").expect("tauri://localhost is a valid base URL")
    }
}

/// The blank page used to park a hidden Linux webview. It has no app state,
/// DOM or listeners, so the frontend's memory is released while the WebKit
/// process itself is kept for the next show.
#[cfg(target_os = "linux")]
pub(super) fn about_blank() -> Url {
    Url::parse("about:blank").expect("about:blank is a valid URL")
}
