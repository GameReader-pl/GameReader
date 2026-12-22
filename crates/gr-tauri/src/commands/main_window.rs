//! Completed-navigation reports from the SPA.
//!
//! Tauri's window API exposes navigation request acceptance, not SPA route
//! completion: a `history.pushState` navigation produces no page-load callback.
//! The root layout reports every `afterNavigate` completion here so the
//! controller can reconcile an emitted request without treating an old URL
//! getter observation as the newest route.

use tauri::State;

use crate::MainWindowController;

/// Reports the route a client-side navigation completed on.
///
/// `route` is the root-relative app route (`/?query`). `request_id` is present
/// when this completion belongs to an emitted `NavigateRequested`; an ordinary
/// user navigation reports `None` so it can replace the route once nothing is
/// pending.
#[tauri::command]
#[specta::specta]
#[tracing::instrument(skip(controller))]
pub fn main_window_route_reached(
    controller: State<'_, MainWindowController>,
    route: String,
    request_id: Option<u32>,
) {
    controller.observe_route(&route, request_id);
}
