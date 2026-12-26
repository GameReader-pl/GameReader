#![allow(unsafe_code)]

mod frame_slot;

use std::sync::Arc;
use std::time::Instant;

use frame_slot::FrameSlot;
use gr_core::PixelRect;
use gr_ocr::SdrColors;
use image::RgbaImage;
use tracing::info;
use windows::core::{factory, IInspectable, Interface, Ref};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DSurface;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

use super::d3d::D3dDevice;
use super::frame_stall::FrameStallMonitor;
use super::geometry::{hwnd_from_u64, window_geometry};
use super::hdr;
use super::readback::StagingCache;
use super::selector::Caps;
use super::tonemap::HdrToSdrLut;
use super::{ResolvedTarget, SessionKey};

const FRAME_BUFFER_COUNT: i32 = 2;
/// Floor on WGC frame delivery, in 100ns units (100ms ⇒ 10fps).
///
/// The OCR capture cadence is 250ms by default and backs off to 500ms, so this
/// is already faster than anything downstream consumes; it is kept at the OCR
/// settings' *minimum* allowed interval (100ms) so a user who dials the cadence
/// all the way down is never starved by this cap.
const MIN_UPDATE_INTERVAL_100NS: i64 = 1_000_000;

#[derive(Debug)]
struct PoolFrame(Direct3D11CaptureFrame);

impl Drop for PoolFrame {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}

enum FrameRead<T> {
    Ready(T),
    Resize(SizeInt32),
}

#[derive(Debug)]
pub(crate) struct WgcSession {
    d3d: Arc<D3dDevice>,
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    frame_token: i64,
    closed_token: i64,
    slot: Arc<FrameSlot<PoolFrame>>,
    staging: StagingCache,
    expected_size: SizeInt32,
    pixel_format: DirectXPixelFormat,
    key: SessionKey,
    stall: FrameStallMonitor,
}

impl WgcSession {
    pub(super) fn new(
        target: ResolvedTarget,
        d3d: Arc<D3dDevice>,
        caps: Caps,
    ) -> Result<Self, String> {
        let key = target.key();
        let started = Instant::now();
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|error| error.to_string())?;
        let (item, monitor): (GraphicsCaptureItem, _) = match target {
            ResolvedTarget::Monitor { monitor, .. } => {
                // SAFETY: `monitor` is a live borrowed HMONITOR and the returned item owns its COM reference.
                let item = unsafe { interop.CreateForMonitor(monitor.hmonitor()) }
                    .map_err(|error| error.to_string())?;
                (item, monitor)
            }
            ResolvedTarget::Window { hwnd, rect } => {
                let monitor = window_geometry(hwnd, rect)?.monitor;
                // SAFETY: HWND liveness was checked and the returned item owns its COM reference.
                let item = unsafe { interop.CreateForWindow(hwnd_from_u64(hwnd)) }
                    .map_err(|error| error.to_string())?;
                (item, monitor)
            }
        };
        // An HDR display is captured as FP16 scRGB and tone-mapped on readback;
        // a BGRA8 pool there has the OS clamp highlights at SDR white.
        let hdr = hdr::probe(monitor);
        let pixel_format = if hdr.is_some() {
            DirectXPixelFormat::R16G16B16A16Float
        } else {
            DirectXPixelFormat::B8G8R8A8UIntNormalized
        };
        let expected_size = item.Size().map_err(|error| error.to_string())?;
        validate_size(expected_size)?;
        let winrt = d3d.winrt().map_err(|error| error.to_string())?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt,
            pixel_format,
            FRAME_BUFFER_COUNT,
            expected_size,
        )
        .map_err(|error| error.to_string())?;
        let slot = Arc::new(FrameSlot::new());
        let frame_slot = Arc::clone(&slot);
        let frame_token = pool
            .FrameArrived(
                &TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(
                    move |sender: Ref<'_, Direct3D11CaptureFramePool>, _: Ref<'_, IInspectable>| {
                        let Some(pool) = sender.as_ref() else {
                            return Ok(());
                        };
                        frame_slot.receive(|| pool.TryGetNextFrame().ok().map(PoolFrame));
                        Ok(())
                    },
                ),
            )
            .map_err(|error| error.to_string())?;
        let closed_slot = Arc::clone(&slot);
        let closed_token = item
            .Closed(
                &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(
                    move |_: Ref<'_, GraphicsCaptureItem>, _: Ref<'_, IInspectable>| {
                        closed_slot.close();
                        Ok(())
                    },
                ),
            )
            .map_err(|error| error.to_string())?;
        let session = pool
            .CreateCaptureSession(&item)
            .map_err(|error| error.to_string())?;
        if !caps.borderless {
            return Err("borderless Windows Graphics Capture is unavailable".to_owned());
        }
        session
            .SetIsBorderRequired(false)
            .map_err(|error| format!("failed to disable the WGC border: {error}"))?;
        if caps.cursor_toggle {
            let _ = session.SetIsCursorCaptureEnabled(false);
        }
        // Without this cap the free-threaded `FrameArrived` handler below runs
        // at the target's present rate — up to 240Hz — doing a
        // `TryGetNextFrame` + `Close` per delivery, entirely independently of
        // the OCR capture cadence. That is pure background CPU, so when the cap
        // cannot be installed it is worth saying so loudly rather than
        // silently: it changes what "idle" costs by an order of magnitude.
        if caps.min_update_interval {
            if let Err(error) = session.SetMinUpdateInterval(TimeSpan {
                Duration: MIN_UPDATE_INTERVAL_100NS,
            }) {
                tracing::warn!(
                    %error,
                    "WGC MinUpdateInterval is advertised but could not be set — \
                     frames will arrive at the target's full present rate"
                );
            }
        } else {
            tracing::warn!(
                "WGC MinUpdateInterval is unavailable on this OS build — \
                 frames will arrive at the target's full present rate"
            );
        }
        session.StartCapture().map_err(|error| error.to_string())?;
        let mut staging = StagingCache::new();
        staging.set_tonemap(hdr.map(HdrToSdrLut::new));
        let capture = Self {
            d3d,
            item,
            pool,
            session,
            frame_token,
            closed_token,
            slot,
            staging,
            expected_size,
            pixel_format,
            key,
            stall: FrameStallMonitor::default(),
        };
        capture.slot.read(|_, _| ())?;
        info!(
            tier = "wgc",
            target = ?key,
            hdr = hdr.is_some(),
            sdr_white_nits = hdr.map(|info| info.sdr_white_nits),
            peak_nits = hdr.map(|info| info.peak_nits),
            first_frame_ms = started.elapsed().as_secs_f64() * 1_000.0,
            "GPU capture session created"
        );
        Ok(capture)
    }

    pub(crate) fn dims(&self) -> (u32, u32) {
        (
            self.expected_size.Width.max(1) as u32,
            self.expected_size.Height.max(1) as u32,
        )
    }

    pub(crate) fn sdr_colors(&self) -> Option<SdrColors> {
        self.staging.tonemap().map(HdrToSdrLut::sdr_colors)
    }

    pub(crate) fn is_lost(&self) -> bool {
        self.d3d.is_lost()
    }

    pub(crate) fn capture_rois(&mut self, rois: &[PixelRect]) -> Result<Vec<RgbaImage>, String> {
        self.read_frame(|session, texture, arrived_at| {
            session
                .stall
                .observe_and_log("wgc", &session.key, arrived_at);
            session
                .staging
                .read_rois(&session.d3d, texture, rois)
                .map_err(|error| error.to_string())
        })
    }

    pub(crate) fn capture_full(&mut self) -> Result<RgbaImage, String> {
        self.read_frame(|session, texture, _| {
            session
                .staging
                .read_full(&session.d3d, texture)
                .map_err(|error| error.to_string())
        })
    }

    fn read_frame<R>(
        &mut self,
        read: impl Fn(&mut Self, &ID3D11Texture2D, Instant) -> Result<R, String>,
    ) -> Result<R, String> {
        let slot = Arc::clone(&self.slot);
        for _ in 0..2 {
            // Validate and copy the very same frame. The texture goes out of
            // scope before the slot can return that frame to the pool.
            let outcome = slot.read(|frame, at| -> Result<_, String> {
                let size = frame.0.ContentSize().map_err(|error| error.to_string())?;
                validate_size(size)?;
                if size != self.expected_size {
                    return Ok(FrameRead::Resize(size));
                }
                let texture = frame_texture(&frame.0)?;
                read(self, &texture, at).map(FrameRead::Ready)
            })??;
            let size = match outcome {
                FrameRead::Ready(image) => return Ok(image),
                FrameRead::Resize(size) => size,
            };
            let winrt = self.d3d.winrt().map_err(|error| error.to_string())?;
            slot.reset(|| {
                self.pool
                    .Recreate(&winrt, self.pixel_format, FRAME_BUFFER_COUNT, size)
            })
            .map_err(|error| error.to_string())?;
            self.expected_size = size;
            self.staging.clear();
            slot.receive(|| self.pool.TryGetNextFrame().ok().map(PoolFrame));
        }
        Err("WGC content size did not stabilize after frame-pool recreation".to_owned())
    }
}

impl Drop for WgcSession {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.frame_token);
        let _ = self.item.RemoveClosed(self.closed_token);
        self.slot.shutdown();
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

fn frame_texture(frame: &Direct3D11CaptureFrame) -> Result<ID3D11Texture2D, String> {
    let surface: IDirect3DSurface = frame.Surface().map_err(|error| error.to_string())?;
    let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(|error| error.to_string())?;
    // SAFETY: the WinRT surface is backed by a D3D11 texture for this frame's lifetime.
    unsafe { access.GetInterface() }.map_err(|error| error.to_string())
}

fn validate_size(size: SizeInt32) -> Result<(), String> {
    if size.Width <= 0 || size.Height <= 0 {
        Err(format!(
            "capture target has invalid dimensions {}x{}",
            size.Width, size.Height
        ))
    } else {
        Ok(())
    }
}
