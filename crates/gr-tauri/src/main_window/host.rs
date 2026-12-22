//! The window operations the main-window transition owner performs.
//!
//! Split from the controller so the transition/race tests can inject delays
//! and failures around the exact calls the production controller makes. The
//! production implementation is [`TauriMainWindowHost`]; it owns no policy.
//!
//! Read-only getters (`current_url`, `is_visible`) are the only Tauri calls
//! that can wait for the event loop. The controller calls them while it holds
//! no other lock, and never from inside the transition critical section.

use std::path::PathBuf;

use tauri::utils::config::WebviewUrl;
use tauri::{AppHandle, Manager, Runtime, Url, WebviewWindowBuilder};
use tauri_specta::Event;

use super::controller::NavigateRequested;
use super::MAIN_LABEL;

/// Operations used by [`super::MainWindowController`].
///
/// Setters are request-acceptance calls: Tauri posts them to the event loop
/// and returns without waiting for the navigation to load. The controller
/// therefore keeps its authoritative route instead of reading the live URL
/// back after an accepted request.
pub(super) trait MainWindowHost: Send + Sync {
    /// Whether the window registry currently holds the main window.
    fn exists(&self) -> bool;
    /// The page's current URL. This getter can wait for the event loop.
    fn current_url(&self) -> Result<Url, String>;
    /// The window's current visibility. This getter can wait for the event loop.
    fn is_visible(&self) -> Result<bool, String>;
    /// Navigates the page. Acceptance does not mean the page has loaded.
    fn navigate(&self, url: Url) -> Result<(), String>;
    fn show(&self) -> Result<(), String>;
    /// Only the Linux parking policy hides an existing page; other platforms
    /// destroy the window instead.
    #[cfg(target_os = "linux")]
    fn hide(&self) -> Result<(), String>;
    fn unminimize(&self) -> Result<(), String>;
    fn focus(&self) -> Result<(), String>;
    fn destroy(&self) -> Result<(), String>;
    /// Asks a live frontend to navigate without replacing the page. `route` is
    /// root-relative and `request_id` is the completion correlation token.
    fn emit_navigate(&self, route: &str, request_id: u32) -> Result<(), String>;
    /// Builds the window from the shared Tauri config at an app-relative
    /// filesystem-style path (no leading slash, query allowed).
    fn build(&self, route: &str) -> Result<(), String>;
    /// The configured start route, used when no route has been observed yet.
    fn default_route_path(&self) -> String;
}

/// Production host backed by the Tauri-managed `"main"` window.
pub(super) struct TauriMainWindowHost<R: Runtime> {
    app: AppHandle<R>,
    config_route: String,
}

impl<R: Runtime> TauriMainWindowHost<R> {
    pub(super) fn new(app: AppHandle<R>) -> Self {
        let config_route = app
            .config()
            .app
            .windows
            .iter()
            .find(|window| window.label == MAIN_LABEL)
            .map(|window| route_from_webview_url(&window.url))
            .unwrap_or_else(|| "index.html".to_owned());
        Self { app, config_route }
    }

    fn window(&self) -> Result<tauri::WebviewWindow<R>, String> {
        self.app
            .get_webview_window(MAIN_LABEL)
            .ok_or_else(|| "main window is not available".to_owned())
    }
}

impl<R: Runtime> MainWindowHost for TauriMainWindowHost<R> {
    fn exists(&self) -> bool {
        self.app.get_webview_window(MAIN_LABEL).is_some()
    }

    fn current_url(&self) -> Result<Url, String> {
        self.window()?.url().map_err(|error| error.to_string())
    }

    fn is_visible(&self) -> Result<bool, String> {
        self.window()?
            .is_visible()
            .map_err(|error| error.to_string())
    }

    fn navigate(&self, url: Url) -> Result<(), String> {
        self.window()?
            .navigate(url)
            .map_err(|error| error.to_string())
    }

    fn show(&self) -> Result<(), String> {
        self.window()?.show().map_err(|error| error.to_string())
    }

    #[cfg(target_os = "linux")]
    fn hide(&self) -> Result<(), String> {
        self.window()?.hide().map_err(|error| error.to_string())
    }

    fn unminimize(&self) -> Result<(), String> {
        self.window()?
            .unminimize()
            .map_err(|error| error.to_string())
    }

    fn focus(&self) -> Result<(), String> {
        self.window()?
            .set_focus()
            .map_err(|error| error.to_string())
    }

    fn destroy(&self) -> Result<(), String> {
        self.window()?.destroy().map_err(|error| error.to_string())
    }

    fn emit_navigate(&self, route: &str, request_id: u32) -> Result<(), String> {
        NavigateRequested {
            route: route.to_owned(),
            request_id,
        }
        .emit_to(&self.app, MAIN_LABEL)
        .map_err(|error| error.to_string())
    }

    fn build(&self, route: &str) -> Result<(), String> {
        let mut config = self
            .app
            .config()
            .app
            .windows
            .iter()
            .find(|window| window.label == MAIN_LABEL)
            .cloned()
            .ok_or_else(|| "main window config is missing".to_owned())?;
        // `index.html` is Tauri's root-page alias; keep the configured entry so
        // a normal app start and a rebuild cannot diverge. `route` is the
        // filesystem-style app path, not the frontend's root-relative route.
        if route != "index.html" {
            config.url = WebviewUrl::App(PathBuf::from(route));
        }
        WebviewWindowBuilder::from_config(&self.app, &config)
            .and_then(|builder| builder.build().map(|_| ()))
            .map_err(|error| error.to_string())
    }

    fn default_route_path(&self) -> String {
        self.config_route.clone()
    }
}

fn route_from_webview_url(url: &WebviewUrl) -> String {
    match url {
        WebviewUrl::App(path) => {
            let path = path.to_string_lossy();
            if path.is_empty() {
                "index.html".to_owned()
            } else {
                path.into_owned()
            }
        }
        WebviewUrl::External(url) | WebviewUrl::CustomProtocol(url) => {
            let mut route = url.path().trim_start_matches('/').to_owned();
            if let Some(query) = url.query() {
                route.push('?');
                route.push_str(query);
            }
            if route.is_empty() {
                "index.html".to_owned()
            } else {
                route
            }
        }
        _ => "index.html".to_owned(),
    }
}
