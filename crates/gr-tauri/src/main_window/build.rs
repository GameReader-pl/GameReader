//! Window creation and completion reconciliation.
//!
//! `WebviewWindowBuilder::build` waits for the Tauri event loop, so it cannot
//! run under the transition lock that tray callbacks also use. It runs under a
//! separate builder lock instead. The state snapshot is taken immediately
//! before the build; completion rechecks the generation and applies the newest
//! desired state/route if another transition arrived while the window was being
//! created.

use super::controller::MainWindowController;
#[cfg(target_os = "linux")]
use super::state::about_blank;
use super::state::{app_path, resolve_route, Desired, Pending, Phase};

impl MainWindowController {
    /// Builds the window from the same `tauri.conf.json` entry the first one
    /// came from — so size, decorations, and any field added later stay in one
    /// place — at the newest remembered route.
    pub(super) fn build(&self) -> Result<(), String> {
        let _builder = self.build_lock.lock();
        if self.host.exists() {
            return Ok(());
        }

        let (generation, path, route) = {
            let state = self.state.lock();
            let path = match state.route.as_ref() {
                Some(route) => app_path(route),
                None => state.default_path.clone(),
            };
            let route = state
                .route
                .clone()
                .or_else(|| resolve_route(&state.origin, &path));
            (state.generation, path, route)
        };

        self.host.build(&path)?;

        let mut state = self.state.lock();
        if state.generation == generation {
            state.phase = Phase::Loading;
            state.route = state.route.clone().or(route);
            state.pending = None;
            return Ok(());
        }

        match state.desired {
            Desired::Absent => {
                self.log("destroy", self.host.destroy());
                state.phase = Phase::Absent;
                state.route = None;
                state.pending = None;
            }
            #[cfg(target_os = "linux")]
            Desired::Parked => {
                self.log("park page", self.host.navigate(about_blank()));
                self.log("hide", self.host.hide());
                state.phase = Phase::Parked;
                state.pending = None;
            }
            Desired::Visible => {
                state.phase = Phase::Loading;
                if let Some(target) = state.route.clone() {
                    if Some(&target) != route.as_ref() {
                        state.pending = Some(Pending {
                            url: target.clone(),
                            request_id: None,
                        });
                        match self.host.navigate(target) {
                            Ok(()) => state.phase = Phase::Restoring,
                            Err(error) => {
                                tracing::warn!(%error, "failed to apply newer main window route");
                            }
                        }
                    } else {
                        state.pending = None;
                    }
                } else {
                    state.route = route;
                    state.pending = None;
                }
            }
        }
        Ok(())
    }
}
