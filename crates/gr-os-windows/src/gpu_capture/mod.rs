#![allow(dead_code)]

mod adapters;
mod d3d;
mod dxgi;
mod frame_stall;
pub(crate) mod gdi;
pub(crate) mod geometry;
mod hdr;
mod monitor_route;
mod readback;
mod resolved_target;
mod roi_batch;
mod sdr_color_map;
mod selector;
mod session_cache;
mod target_window;
mod tonemap;
mod wgc;

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, OnceLock, Weak};
use std::time::Instant;

use gr_core::PixelRect;
use gr_ocr::SdrColors;
use image::RgbaImage;
use parking_lot::Mutex;
use tracing::{info, warn};

use d3d::D3dDevice;
use dxgi::DxgiSession;
use gdi::GdiGrabber;
use monitor_route::MonitorRoute;
pub(crate) use resolved_target::ResolvedTarget;
pub(crate) use roi_batch::RoiBatch;
use selector::{Caps, FailureKind, TierLadder};
use session_cache::SessionCache;
pub(crate) use session_cache::SessionLease;
use wgc::WgcSession;

pub(crate) use geometry::{resolve_monitor, window_dims, MonitorGeometry};

pub(crate) use adapters::log_session_gpu_diagnostics;
pub use selector::Tier;
pub(crate) use target_window::log_target_window;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionKey {
    Monitor { id: Option<u32> },
    Window { hwnd: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    SessionFailed { tier: Tier, message: String },
    CaptureFailed { tier: Tier, message: String },
    TargetGone { message: String },
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SessionFailed { tier, message } => {
                write!(f, "{tier} capture session failed: {message}")
            }
            Self::CaptureFailed { tier, message } => {
                write!(f, "{tier} capture failed: {message}")
            }
            Self::TargetGone { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for EngineError {}

#[derive(Debug)]
pub struct GpuCaptureEngine {
    caps: Caps,
    sessions: Arc<SessionCache>,
    default_d3d: Mutex<Option<Arc<D3dDevice>>>,
    dxgi_sessions: Mutex<HashMap<usize, Weak<Mutex<DxgiSession>>>>,
    gdi: Mutex<Option<GdiGrabber>>,
}

impl GpuCaptureEngine {
    fn new() -> Self {
        let caps = Caps::probe();
        info!(
            wgc = caps.wgc,
            borderless = caps.borderless,
            cursor_toggle = caps.cursor_toggle,
            min_update_interval = caps.min_update_interval,
            dxgi = caps.dxgi,
            forced_tier = ?caps.forced,
            "GPU capture capabilities probed"
        );
        Self {
            caps,
            sessions: Arc::default(),
            default_d3d: Mutex::new(None),
            dxgi_sessions: Mutex::new(HashMap::new()),
            gdi: Mutex::new(None),
        }
    }

    pub fn global() -> &'static Arc<GpuCaptureEngine> {
        global()
    }

    /// Captures every ROI from one current backend frame. Static WGC and DXGI targets reuse
    /// their latest delivered frame because those APIs only publish frames when content changes.
    pub fn capture_rois(
        &self,
        key: &SessionKey,
        rois: &[PixelRect],
    ) -> Result<Vec<RgbaImage>, EngineError> {
        if rois.is_empty() {
            return Ok(Vec::new());
        }
        self.capture_resolved_rois(ResolvedTarget::resolve(*key)?, rois)
    }

    pub(crate) fn capture_resolved_rois(
        &self,
        target: ResolvedTarget,
        rois: &[PixelRect],
    ) -> Result<Vec<RgbaImage>, EngineError> {
        self.capture(target, CaptureRequest::Rois(rois))
    }

    pub fn capture_full(&self, key: &SessionKey) -> Result<RgbaImage, EngineError> {
        self.capture(ResolvedTarget::resolve(*key)?, CaptureRequest::Full)?
            .pop()
            .ok_or_else(|| EngineError::CaptureFailed {
                tier: self.tier_for(key),
                message: "capture backend returned no image".to_owned(),
            })
    }

    pub fn window_dims(&self, hwnd: u64) -> Option<(u32, u32)> {
        let key = SessionKey::Window { hwnd };
        let entry = self.sessions.peek(&key);
        if let Some(entry) = entry {
            if let Some(BackendSession::Wgc(session)) = &entry.lock().backend {
                return Some(session.dims());
            }
        }
        window_dims(hwnd)
    }

    pub fn target_dims(&self, key: &SessionKey) -> Option<(u32, u32)> {
        match key {
            SessionKey::Monitor { id } => resolve_monitor(*id)
                .ok()
                .map(|monitor| (monitor.width, monitor.height)),
            SessionKey::Window { hwnd } => self.window_dims(*hwnd),
        }
    }

    pub fn tier_for(&self, key: &SessionKey) -> Tier {
        self.sessions.peek(key).map_or_else(
            || TierLadder::new(self.caps).active(),
            |entry| entry.lock().ladder.active(),
        )
    }

    /// How to read SDR colours from `key`'s frames while its live session
    /// tone-maps an HDR display; `None` for SDR sessions and the GDI tier.
    pub(crate) fn sdr_colors(&self, key: &SessionKey) -> Option<SdrColors> {
        let entry = self.sessions.peek(key)?;
        let entry = entry.lock();
        match entry.backend.as_ref()? {
            BackendSession::Wgc(session) => session.sdr_colors(),
            BackendSession::Dxgi { session, .. } => session.lock().sdr_colors(),
        }
    }

    pub(crate) fn lease(&self, key: SessionKey) -> SessionLease {
        self.sessions.lease(key)
    }

    /// Evicts an unleased preview session. Active OCR and picker reads keep
    /// their shared backend until the last lease ends.
    pub fn evict(&self, key: &SessionKey) {
        self.sessions.evict(key);
    }

    pub fn on_display_change(&self) {
        self.sessions.clear();
        self.dxgi_sessions.lock().clear();
        if let Some(gdi) = self.gdi.lock().as_mut() {
            gdi.clear();
        }
        if self
            .default_d3d
            .lock()
            .as_ref()
            .is_some_and(|device| device.is_lost())
        {
            self.default_d3d.lock().take();
        }
        info!("GPU capture sessions reset after display change");
    }

    fn capture(
        &self,
        mut target: ResolvedTarget,
        request: CaptureRequest<'_>,
    ) -> Result<Vec<RgbaImage>, EngineError> {
        let key = target.key();
        let entry = self.sessions.acquire(key, self.caps);
        let mut entry = entry.lock();
        let mut rebuilt_device = false;

        for _ in 0..4 {
            let tier = entry.ladder.active();
            match self.capture_at_tier(target, &mut entry, tier, request) {
                Ok(images) => {
                    entry.ladder.record_success();
                    return Ok(images);
                }
                Err(failure) => {
                    target = ResolvedTarget::resolve(key).inspect_err(|_| entry.backend = None)?;
                    if failure.device_lost && !rebuilt_device {
                        rebuilt_device = true;
                        entry.backend = None;
                        if tier == Tier::Wgc {
                            self.default_d3d.lock().take();
                        }
                        continue;
                    }
                    let demoted = entry.ladder.record_failure(failure.kind);
                    if demoted {
                        let next = entry.ladder.active();
                        warn!(
                            target = ?key,
                            from_tier = %tier,
                            to_tier = %next,
                            error = %failure.message,
                            "GPU capture tier demoted"
                        );
                        entry.backend = None;
                        continue;
                    }
                    return Err(failure.into_engine_error(tier));
                }
            }
        }
        Err(EngineError::CaptureFailed {
            tier: entry.ladder.active(),
            message: "capture recovery attempts were exhausted".to_owned(),
        })
    }

    fn capture_at_tier(
        &self,
        target: ResolvedTarget,
        entry: &mut SessionEntry,
        tier: Tier,
        request: CaptureRequest<'_>,
    ) -> Result<Vec<RgbaImage>, BackendFailure> {
        match tier {
            Tier::Wgc => self.capture_wgc(target, entry, request),
            Tier::Dxgi => self.capture_dxgi(target, entry, request),
            Tier::Gdi => self.capture_gdi(target, entry, request),
        }
    }

    fn capture_wgc(
        &self,
        target: ResolvedTarget,
        entry: &mut SessionEntry,
        request: CaptureRequest<'_>,
    ) -> Result<Vec<RgbaImage>, BackendFailure> {
        let rebuild = match entry.backend.as_ref() {
            Some(BackendSession::Wgc(session)) => session.is_lost(),
            _ => true,
        };
        if rebuild {
            entry.backend = None;
            let device = self.default_device()?;
            let session = WgcSession::new(target, device, self.caps)
                .map_err(|message| BackendFailure::session(FailureKind::Fatal, message))?;
            entry.backend = Some(BackendSession::Wgc(session));
        }
        let session = match entry.backend.as_mut() {
            Some(BackendSession::Wgc(session)) => session,
            _ => unreachable!("WGC backend initialized"),
        };
        let result = match request {
            CaptureRequest::Rois(rois) => session.capture_rois(rois),
            CaptureRequest::Full => session.capture_full().map(|image| vec![image]),
        };
        result.map_err(|message| {
            BackendFailure::capture(
                if session.is_lost() {
                    FailureKind::Fatal
                } else {
                    FailureKind::Transient
                },
                message,
                session.is_lost(),
            )
        })
    }

    fn capture_dxgi(
        &self,
        target: ResolvedTarget,
        entry: &mut SessionEntry,
        request: CaptureRequest<'_>,
    ) -> Result<Vec<RgbaImage>, BackendFailure> {
        let route = MonitorRoute::new(target, request)
            .map_err(|message| BackendFailure::session(FailureKind::Fatal, message))?;
        let replace = match &entry.backend {
            Some(BackendSession::Dxgi { monitor, session }) => {
                *monitor != route.monitor.identity() || session.lock().is_lost()
            }
            _ => true,
        };
        if replace {
            entry.backend = None;
            let session = self.dxgi_session(route.monitor)?;
            entry.backend = Some(BackendSession::Dxgi {
                monitor: route.monitor.identity(),
                session,
            });
        }
        let session = match entry.backend.as_mut() {
            Some(BackendSession::Dxgi { session, .. }) => session,
            _ => unreachable!("DXGI backend initialized"),
        };
        let mut session = session.lock();
        let result = if route.full_monitor {
            session.capture_full().map(|image| vec![image])
        } else {
            session.capture_rois(route.rois.as_slice())
        };
        result.map_err(|message| {
            let lost = session.is_lost();
            BackendFailure::capture(
                if lost {
                    FailureKind::Fatal
                } else {
                    FailureKind::Transient
                },
                message,
                lost,
            )
        })
    }

    fn capture_gdi(
        &self,
        target: ResolvedTarget,
        entry: &mut SessionEntry,
        request: CaptureRequest<'_>,
    ) -> Result<Vec<RgbaImage>, BackendFailure> {
        entry.backend = None;
        let route = MonitorRoute::new(target, request)
            .map_err(|message| BackendFailure::session(FailureKind::Fatal, message))?;
        let mut gdi = self.gdi.lock();
        if gdi.is_none() {
            let started = Instant::now();
            *gdi = Some(GdiGrabber::new());
            info!(
                tier = "gdi",
                first_frame_ms = started.elapsed().as_secs_f64() * 1_000.0,
                "GPU capture fallback initialized"
            );
        }
        gdi.as_mut()
            .expect("GDI grabber initialized")
            .capture_rois(route.monitor, route.rois.as_slice())
            .map_err(|message| BackendFailure::capture(FailureKind::Transient, message, false))
    }
    fn default_device(&self) -> Result<Arc<D3dDevice>, BackendFailure> {
        let mut device = self.default_d3d.lock();
        if device.as_ref().is_some_and(|device| device.is_lost()) {
            device.take();
        }
        if device.is_none() {
            *device = Some(Arc::new(D3dDevice::new_default().map_err(|error| {
                BackendFailure::session(FailureKind::Fatal, error.to_string())
            })?));
        }
        Ok(Arc::clone(device.as_ref().expect("D3D device initialized")))
    }

    fn dxgi_session(
        &self,
        monitor: MonitorGeometry,
    ) -> Result<Arc<Mutex<DxgiSession>>, BackendFailure> {
        let key = monitor.identity();
        let mut sessions = self.dxgi_sessions.lock();
        if let Some(session) = sessions.get(&key).and_then(Weak::upgrade) {
            if !session.lock().is_lost() {
                return Ok(session);
            }
            sessions.remove(&key);
        }
        let started = Instant::now();
        let session = Arc::new(Mutex::new(
            DxgiSession::new(monitor)
                .map_err(|message| BackendFailure::session(FailureKind::Fatal, message))?,
        ));
        let hdr = session.lock().hdr();
        info!(
            tier = "dxgi",
            monitor = key,
            hdr = hdr.is_some(),
            sdr_white_nits = hdr.map(|info| info.sdr_white_nits),
            peak_nits = hdr.map(|info| info.peak_nits),
            first_frame_ms = started.elapsed().as_secs_f64() * 1_000.0,
            "GPU capture session created"
        );
        sessions.retain(|_, session| session.strong_count() > 0);
        sessions.insert(key, Arc::downgrade(&session));
        Ok(session)
    }
}

pub fn global() -> &'static Arc<GpuCaptureEngine> {
    static ENGINE: OnceLock<Arc<GpuCaptureEngine>> = OnceLock::new();
    ENGINE.get_or_init(|| Arc::new(GpuCaptureEngine::new()))
}

#[derive(Debug)]
struct SessionEntry {
    ladder: TierLadder,
    backend: Option<BackendSession>,
}

impl SessionEntry {
    fn new(caps: Caps) -> Self {
        Self {
            ladder: TierLadder::new(caps),
            backend: None,
        }
    }
}

#[derive(Debug)]
enum BackendSession {
    Wgc(WgcSession),
    Dxgi {
        monitor: usize,
        session: Arc<Mutex<DxgiSession>>,
    },
}

#[derive(Debug, Clone, Copy)]
enum CaptureRequest<'a> {
    Rois(&'a [PixelRect]),
    Full,
}

#[derive(Debug, Clone, Copy)]
enum FailurePhase {
    Session,
    Capture,
}

#[derive(Debug)]
struct BackendFailure {
    phase: FailurePhase,
    kind: FailureKind,
    message: String,
    device_lost: bool,
}

impl BackendFailure {
    fn session(kind: FailureKind, message: String) -> Self {
        Self {
            phase: FailurePhase::Session,
            kind,
            message,
            device_lost: false,
        }
    }

    fn capture(kind: FailureKind, message: String, device_lost: bool) -> Self {
        Self {
            phase: FailurePhase::Capture,
            kind,
            message,
            device_lost,
        }
    }

    fn into_engine_error(self, tier: Tier) -> EngineError {
        match self.phase {
            FailurePhase::Session => EngineError::SessionFailed {
                tier,
                message: self.message,
            },
            FailurePhase::Capture => EngineError::CaptureFailed {
                tier,
                message: self.message,
            },
        }
    }
}
