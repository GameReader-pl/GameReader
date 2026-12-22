//! Native ownership and serialization of portal capture sources.
//!
//! The portal registry in `gr-os-linux` is process-global and deliberately
//! outlives a single session: preview, ROI editing and an idle setup selection
//! all read the same authorized PipeWire stream. That is why closing by ID
//! alone is not enough for session teardown — the frontend only owns an *idle*
//! selection, while a session start consumes the handle and must return it even
//! when the webview that started it has been destroyed.
//!
//! [`PortalSessionLifecycle`] adds three pieces of native state:
//!
//! - a **transition lock** held for a whole start, stop, picker or idle close,
//!   including provider preparation/shutdown and the platform operation. An old
//!   stop can therefore never overlap a newer start and close its stream, and a
//!   picker admitted while idle cannot continue after a session consumed the
//!   source it was about to replace.
//! - an **admission flag** that stays set from start admission until provider
//!   shutdown and the exact-handle release have finished. `SharedSession` is
//!   empty for part of teardown, so idle source mutations re-check this flag
//!   under the transition instead of trusting a momentary session snapshot.
//! - an **ownership generation**. A claim mints a new lease; a release only
//!   touches the portal when its generation is still current. Stale cleanup
//!   (for example a rollback racing a newer accepted start) is a no-op.
//!
//! Direct Windows/monitor/window/capture-card targets have no portal lease and
//! never call into the platform closer, but they still take and release the
//! session admission so the picker cannot run during a direct-target session.
//!
//! The commands in `commands::capture_target` and the session start/stop
//! orchestration in `commands::session` all call this module; `tests.rs` drives
//! the same methods with a fake platform and barrier-controlled provider stop
//! instead of a live compositor.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use gr_core::CaptureTarget;
use tokio::sync::{Mutex, MutexGuard};

type SelectFuture<'a> = Pin<Box<dyn Future<Output = Result<CaptureTarget, String>> + Send + 'a>>;
type CloseFuture<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
type ReleaseFuture<'a> = Pin<Box<dyn Future<Output = Result<bool, String>> + Send + 'a>>;

/// Platform seam for the portal picker and source registry. Kept behind a
/// trait so the lifecycle and its race tests do not need a live compositor.
pub(crate) trait PortalPlatform: Send + Sync {
    /// Opens the system picker and keeps the authorized stream.
    fn select(&self) -> SelectFuture<'_>;
    /// Releases an idle handle. A different live handle is rejected by the
    /// platform adapter.
    fn close_idle<'a>(&'a self, id: &'a str) -> CloseFuture<'a>;
    /// Returns `true` when the exact live handle was taken and closed, `false`
    /// when it was already gone or a newer selection replaced it.
    fn release<'a>(&'a self, id: &'a str) -> ReleaseFuture<'a>;
}

struct SystemPortalPlatform;

impl PortalPlatform for SystemPortalPlatform {
    fn select(&self) -> SelectFuture<'_> {
        Box::pin(gr_os::select_portal_capture_target())
    }

    fn close_idle<'a>(&'a self, id: &'a str) -> CloseFuture<'a> {
        Box::pin(gr_os::close_portal_capture_target(id))
    }

    fn release<'a>(&'a self, id: &'a str) -> ReleaseFuture<'a> {
        Box::pin(gr_os::release_portal_capture_target(id))
    }
}

/// Observes a completed exact-handle release so the owning composition root
/// can emit the terminal frontend event. Injected so lifecycle tests can assert
/// the event contract without a Tauri app.
pub(crate) trait PortalReleaseSink: Send + Sync {
    fn released(&self, release: &PortalRelease, reason: &'static str);
}

/// The exact portal handle consumed by one accepted start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PortalLease {
    id: String,
    generation: u64,
}

impl PortalLease {
    #[cfg(test)]
    pub(crate) fn id(&self) -> &str {
        &self.id
    }
}

/// Native ownership of one admitted session start.
///
/// Every accepted start gets an admission, including direct Windows targets
/// that consume no portal lease. Teardown passes the admission back, which lets
/// [`PortalTransition::abort_start`] and
/// [`PortalTransition::stop_provider_and_release`] prove they still own the
/// current admission before releasing anything or clearing the idle gate. A
/// stale stop therefore cannot clear a newer session's admission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PortalAdmission {
    generation: u64,
    portal: Option<PortalLease>,
}

impl PortalAdmission {
    #[cfg(test)]
    pub(crate) fn portal_id(&self) -> Option<&str> {
        self.portal.as_ref().map(PortalLease::id)
    }
}

/// Result of a release that still owned the current lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PortalRelease {
    pub id: String,
    /// True when the live handle was found and closed. False means it was
    /// already gone or superseded; the newer selection was left untouched.
    pub closed: bool,
    /// A bounded compositor-close failure. The registry entry is gone either
    /// way, so consumers must still invalidate the handle.
    pub error: Option<String>,
}

#[derive(Default)]
struct TransitionState {
    next_generation: u64,
    owner: Option<PortalLease>,
    /// Generation of the admitted session start, if any. This stays set from
    /// start admission until provider shutdown and the exact-handle release
    /// have finished. It is the authoritative idle gate: the shared session
    /// slot is already empty while a stop is winding the provider down, and its
    /// generation lets a stale stop avoid clearing a newer admission.
    admitted: Option<u64>,
}

/// Serializes native portal ownership against the session lifecycle.
pub(crate) struct PortalSessionLifecycle {
    transition: Mutex<TransitionState>,
    platform: Arc<dyn PortalPlatform>,
    release_sink: Arc<dyn PortalReleaseSink>,
}

impl PortalSessionLifecycle {
    pub(crate) fn new(release_sink: Arc<dyn PortalReleaseSink>) -> Self {
        Self::with_parts(Arc::new(SystemPortalPlatform), release_sink)
    }

    pub(crate) fn with_parts(
        platform: Arc<dyn PortalPlatform>,
        release_sink: Arc<dyn PortalReleaseSink>,
    ) -> Self {
        Self {
            transition: Mutex::new(TransitionState::default()),
            platform,
            release_sink,
        }
    }

    /// Serializes a complete session start, stop, picker or idle close.
    ///
    /// Holding this across provider preparation/shutdown is what prevents an
    /// old teardown from closing a portal handle a newer session just consumed.
    /// Holding it across the user-facing picker is what prevents an
    /// idle-admitted selection from replacing a source an accepted start has
    /// claimed in the meantime.
    pub(crate) async fn begin_transition(&self) -> PortalTransition<'_> {
        PortalTransition {
            state: self.transition.lock().await,
            lifecycle: self,
        }
    }

    /// Opens the picker only while no session owns the portal registry.
    ///
    /// The whole platform operation runs under the transition. `live_session`
    /// is evaluated after the transition is held, so a stop that is winding the
    /// provider down cannot be mistaken for an idle app.
    pub(crate) async fn select_idle_source<F, Fut>(
        &self,
        live_session: F,
    ) -> Result<CaptureTarget, String>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = bool>,
    {
        let transition = self.begin_transition().await;
        transition.ensure_idle(live_session).await?;
        transition.lifecycle.platform.select().await
    }

    /// Releases an idle source only while no session owns the portal registry.
    ///
    /// The exact-ID close stays inside the transition, so it can never tear
    /// down a stream that a concurrent start just consumed.
    pub(crate) async fn close_idle_source<F, Fut>(
        &self,
        id: &str,
        live_session: F,
    ) -> Result<(), String>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = bool>,
    {
        let transition = self.begin_transition().await;
        transition.ensure_idle(live_session).await?;
        transition.lifecycle.platform.close_idle(id).await
    }
}

/// An owned transition. Every start/stop/source mutation uses one of these so
/// the idle decision and the platform await cannot be separated.
pub(crate) struct PortalTransition<'a> {
    lifecycle: &'a PortalSessionLifecycle,
    state: MutexGuard<'a, TransitionState>,
}

impl PortalTransition<'_> {
    /// Whether a start has been admitted and teardown has not finished yet.
    pub(crate) fn session_is_active(&self) -> bool {
        self.state.admitted.is_some()
    }

    /// Rejects a source mutation while a session is admitted or live.
    ///
    /// `live_session` is a second, independent check of the Tauri session slot
    /// for callers that have one. The admission flag covers the gap where that
    /// slot is empty during provider shutdown.
    async fn ensure_idle<F, Fut>(&self, live_session: F) -> Result<(), String>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = bool>,
    {
        if self.session_is_active() || live_session().await {
            return Err("stop the active session before changing the portal source".to_owned());
        }
        Ok(())
    }

    /// Admits one accepted start and mints its exact portal lease.
    ///
    /// The admission is set before any fallible provider work. A later
    /// [`Self::abort_start`] or [`Self::stop_provider_and_release`] clears it
    /// after the provider has stopped and the lease has been released.
    pub(crate) fn admit_start(&mut self, target: Option<&CaptureTarget>) -> PortalAdmission {
        self.state.next_generation = self.state.next_generation.wrapping_add(1);
        let generation = self.state.next_generation;
        self.state.admitted = Some(generation);

        let portal = target.and_then(|target| {
            let CaptureTarget::Portal { id, .. } = target else {
                return None;
            };
            let lease = PortalLease {
                id: id.clone(),
                generation,
            };
            self.state.owner = Some(lease.clone());
            Some(lease)
        });
        PortalAdmission { generation, portal }
    }

    /// Admits a start, runs its fallible preparation, and rolls the admission
    /// back if preparation fails.
    ///
    /// This is the single production start path: the admission is taken before
    /// any pack, provider or device work, and the returned admission must be
    /// stored alongside the live session so teardown can release it. A failed
    /// preparation releases the exact handle and emits the terminal event
    /// before returning the original error.
    pub(crate) async fn run_admitted_start<T, E, F, Fut>(
        &mut self,
        target: Option<&CaptureTarget>,
        prepare: F,
        reason: &'static str,
    ) -> Result<(T, PortalAdmission), E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        let admission = self.admit_start(target);
        match prepare().await {
            Ok(value) => Ok((value, admission)),
            Err(error) => {
                self.abort_start(admission, reason).await;
                Err(error)
            }
        }
    }

    /// Rolls back a failed accepted start and clears its admission.
    ///
    /// The release is skipped when this admission is already superseded or its
    /// lease is stale; the exact handle is reported through the release sink
    /// only for the current owner.
    pub(crate) async fn abort_start(
        &mut self,
        admission: PortalAdmission,
        reason: &'static str,
    ) -> Option<PortalRelease> {
        if self.state.admitted != Some(admission.generation) {
            return None;
        }
        let released = self.release_owned(admission.portal).await;
        self.state.admitted = None;
        self.emit_release(released.as_ref(), reason);
        released
    }

    /// Stops the provider first, then releases the exact consumed handle.
    ///
    /// This ordering is the teardown contract the frontend relies on: the OCR
    /// provider may keep reading frames until `stop_provider` resolves, so the
    /// stream must stay alive until then. The admission is cleared only after
    /// both steps, which is what keeps picker/idle-close requests queued for the
    /// whole shutdown window rather than slipping into the empty session slot.
    /// A stop whose admission was superseded still stops its own provider but
    /// leaves the newer admission and its stream untouched.
    pub(crate) async fn stop_provider_and_release<F>(
        &mut self,
        admission: PortalAdmission,
        stop_provider: F,
        reason: &'static str,
    ) -> Option<PortalRelease>
    where
        F: Future<Output = ()>,
    {
        stop_provider.await;
        if self.state.admitted != Some(admission.generation) {
            return None;
        }
        let released = self.release_owned(admission.portal).await;
        self.state.admitted = None;
        self.emit_release(released.as_ref(), reason);
        released
    }

    /// Releases `lease` only while it is still the current owner.
    ///
    /// A stale lease returns `None` and never calls the platform closer. The
    /// transition guard stays held across the bounded close so a concurrent
    /// claim cannot reuse the handle while it is being torn down.
    async fn release_owned(&mut self, lease: Option<PortalLease>) -> Option<PortalRelease> {
        let lease = lease?;
        if self.state.owner.as_ref().map(|owner| owner.generation) != Some(lease.generation) {
            return None;
        }

        let (closed, error) = match self.lifecycle.platform.release(&lease.id).await {
            Ok(closed) => (closed, None),
            Err(error) => (false, Some(error)),
        };
        self.state.owner = None;
        Some(PortalRelease {
            id: lease.id,
            closed,
            error,
        })
    }

    fn emit_release(&self, release: Option<&PortalRelease>, reason: &'static str) {
        if let Some(release) = release {
            self.lifecycle.release_sink.released(release, reason);
        }
    }
}

#[cfg(test)]
mod tests;
