#![allow(unsafe_code)]

mod drain;

use std::sync::Arc;
use std::time::Instant;

use gr_core::PixelRect;
use gr_ocr::SdrColors;
use image::RgbaImage;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Resource, ID3D11Texture2D, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT,
    DXGI_MODE_ROTATION_IDENTITY,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1, IDXGIOutput, IDXGIOutput1, IDXGIOutput5,
    IDXGIOutputDuplication, IDXGIResource, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_NOT_FOUND,
    DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
};

use super::d3d::D3dDevice;
use super::frame_stall::FrameStallMonitor;
use super::geometry::MonitorGeometry;
use super::hdr;
use super::readback::StagingCache;
use super::tonemap::{HdrInfo, HdrToSdrLut};
use drain::AcquireOutcome;

const FIRST_FRAME_TIMEOUT_MS: u32 = 1_000;

#[derive(Debug)]
pub(crate) struct DxgiSession {
    monitor: usize,
    geometry: MonitorGeometry,
    output: IDXGIOutput1,
    duplication: IDXGIOutputDuplication,
    d3d: Arc<D3dDevice>,
    latest: Option<ID3D11Texture2D>,
    /// When `latest` last received new desktop content (pointer-only
    /// deliveries excluded), for stall reporting.
    latest_updated_at: Option<Instant>,
    stall: FrameStallMonitor,
    staging: StagingCache,
    width: u32,
    height: u32,
}

impl DxgiSession {
    pub(crate) fn new(monitor: MonitorGeometry) -> Result<Self, String> {
        let (adapter, output) = find_output(monitor)?;
        let d3d =
            Arc::new(D3dDevice::new_for_adapter(&adapter).map_err(|error| error.to_string())?);
        let hdr = hdr::probe(monitor);
        let duplication = duplicate(&output, &d3d, hdr)?;
        let (width, height) = validate_duplication(&duplication)?;
        let mut staging = StagingCache::new();
        staging.set_tonemap(hdr.map(HdrToSdrLut::new));
        let mut session = Self {
            monitor: monitor.identity(),
            geometry: monitor,
            output,
            duplication,
            d3d,
            latest: None,
            latest_updated_at: None,
            stall: FrameStallMonitor::default(),
            staging,
            width,
            height,
        };
        session.refresh()?;
        Ok(session)
    }

    pub(crate) fn monitor(&self) -> usize {
        self.monitor
    }

    pub(crate) fn dims(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(crate) fn hdr(&self) -> Option<HdrInfo> {
        self.staging.tonemap().map(HdrToSdrLut::info)
    }

    pub(crate) fn sdr_colors(&self) -> Option<SdrColors> {
        self.staging.tonemap().map(HdrToSdrLut::sdr_colors)
    }

    pub(crate) fn is_lost(&self) -> bool {
        self.d3d.is_lost()
    }

    pub(crate) fn capture_rois(&mut self, rois: &[PixelRect]) -> Result<Vec<RgbaImage>, String> {
        self.refresh()?;
        if let Some(updated_at) = self.latest_updated_at {
            self.stall
                .observe_and_log("dxgi", &self.geometry, updated_at);
        }
        let texture = self
            .latest
            .as_ref()
            .ok_or_else(|| "DXGI duplication has not produced a frame".to_owned())?;
        self.staging
            .read_rois(&self.d3d, texture, rois)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn capture_full(&mut self) -> Result<RgbaImage, String> {
        self.refresh()?;
        let texture = self
            .latest
            .as_ref()
            .ok_or_else(|| "DXGI duplication has not produced a frame".to_owned())?;
        self.staging
            .read_full(&self.d3d, texture)
            .map_err(|error| error.to_string())
    }

    fn refresh(&mut self) -> Result<(), String> {
        match self.drain_frames() {
            Err(DxgiRefreshError::AccessLost) => {
                self.recreate()?;
                self.drain_frames().map_err(DxgiRefreshError::into_message)
            }
            result => result.map_err(DxgiRefreshError::into_message),
        }
    }

    fn drain_frames(&mut self) -> Result<(), DxgiRefreshError> {
        drain::drain(|| {
            let timeout = if self.latest.is_some() {
                0
            } else {
                FIRST_FRAME_TIMEOUT_MS
            };
            self.acquire_one(timeout)
        })?;
        if self.latest.is_none() {
            Err(DxgiRefreshError::Message(
                "timed out waiting for the first DXGI frame".to_owned(),
            ))
        } else {
            Ok(())
        }
    }

    fn acquire_one(&mut self, timeout_ms: u32) -> Result<AcquireOutcome, DxgiRefreshError> {
        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        // SAFETY: output storage remains valid for the synchronous acquire call.
        let acquired = unsafe {
            self.duplication
                .AcquireNextFrame(timeout_ms, &mut frame_info, &mut resource)
        };
        if let Err(error) = acquired {
            return if error.code() == DXGI_ERROR_WAIT_TIMEOUT {
                Ok(AcquireOutcome::NoChange)
            } else if error.code() == DXGI_ERROR_ACCESS_LOST {
                Err(DxgiRefreshError::AccessLost)
            } else {
                Err(DxgiRefreshError::Message(error.to_string()))
            };
        }
        // `LastPresentTime == 0` means the desktop image itself did not change
        // since the last release — the frame was delivered only because the
        // mouse pointer moved. Copying it would re-copy the entire desktop for
        // nothing, and at a game's pointer-update rate that is the single
        // largest wasted GPU/CPU cost on this tier. `self.latest` already holds
        // the identical image, so the copy is skipped and the caller reads the
        // frame it already has.
        //
        // The first frame is exempt: `self.latest` has nothing to fall back on
        // and `drain_frames` treats a still-empty `latest` as a timeout.
        let pointer_only = frame_info.LastPresentTime == 0 && self.latest.is_some();

        let update_result = (|| {
            if pointer_only {
                return Ok(AcquireOutcome::PointerOnly);
            }
            let resource = resource.ok_or_else(|| {
                DxgiRefreshError::Message("DXGI returned no desktop resource".to_owned())
            })?;
            let source: ID3D11Texture2D = resource
                .cast()
                .map_err(|error| DxgiRefreshError::Message(error.to_string()))?;
            let desc = texture_desc(&source);
            if !is_capture_format(desc.Format) {
                return Err(DxgiRefreshError::Message(format!(
                    "DXGI frame format {} is neither BGRA8 nor FP16",
                    desc.Format.0
                )));
            }
            let recreate = self.latest.as_ref().is_none_or(|texture| {
                let current = texture_desc(texture);
                current.Width != desc.Width
                    || current.Height != desc.Height
                    || current.Format != desc.Format
            });
            if recreate {
                self.latest = Some(create_private_texture(&self.d3d, desc)?);
                self.width = desc.Width;
                self.height = desc.Height;
                self.staging.clear();
            }
            let destination: ID3D11Resource = self
                .latest
                .as_ref()
                .expect("latest texture created")
                .cast()
                .map_err(|error| DxgiRefreshError::Message(error.to_string()))?;
            let source: ID3D11Resource = source
                .cast()
                .map_err(|error| DxgiRefreshError::Message(error.to_string()))?;
            let context = self.d3d.context();
            // SAFETY: source and destination are same-format resources on the same device.
            unsafe { context.CopyResource(&destination, &source) };
            self.latest_updated_at = Some(Instant::now());
            Ok(AcquireOutcome::Updated)
        })();
        // SAFETY: every successful AcquireNextFrame is paired with exactly one ReleaseFrame.
        let released = unsafe { self.duplication.ReleaseFrame() };
        let outcome = update_result?;
        released.map_err(|error| DxgiRefreshError::Message(error.to_string()))?;
        Ok(outcome)
    }

    fn recreate(&mut self) -> Result<(), String> {
        // Access is lost on mode changes, which include toggling HDR, so the
        // colour state is probed again rather than carried over.
        let hdr = hdr::probe(self.geometry);
        let duplication = duplicate(&self.output, &self.d3d, hdr)?;
        let (width, height) = validate_duplication(&duplication)?;
        if hdr != self.hdr() {
            tracing::info!(
                tier = "dxgi",
                monitor = self.monitor,
                hdr = hdr.is_some(),
                sdr_white_nits = hdr.map(|info| info.sdr_white_nits),
                peak_nits = hdr.map(|info| info.peak_nits),
                "DXGI capture colour mode changed"
            );
        }
        self.staging.set_tonemap(hdr.map(HdrToSdrLut::new));
        self.duplication = duplication;
        self.latest = None;
        self.latest_updated_at = None;
        self.staging.clear();
        self.width = width;
        self.height = height;
        Ok(())
    }
}

#[derive(Debug)]
enum DxgiRefreshError {
    AccessLost,
    Message(String),
}

impl DxgiRefreshError {
    fn into_message(self) -> String {
        match self {
            Self::AccessLost => "DXGI output duplication access was lost".to_owned(),
            Self::Message(message) => message,
        }
    }
}

/// Duplicates `output`. On an HDR display, `DuplicateOutput1` with FP16 first
/// hands us the undegraded scRGB desktop; plain `DuplicateOutput` would have
/// the OS clamp it to BGRA8 at SDR white (see [`super::tonemap`]).
fn duplicate(
    output: &IDXGIOutput1,
    d3d: &D3dDevice,
    hdr: Option<HdrInfo>,
) -> Result<IDXGIOutputDuplication, String> {
    if hdr.is_some() {
        if let Ok(output5) = output.cast::<IDXGIOutput5>() {
            const FORMATS: [DXGI_FORMAT; 2] =
                [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_B8G8R8A8_UNORM];
            // SAFETY: `output` and the D3D device belong to the same DXGI adapter.
            match unsafe { output5.DuplicateOutput1(d3d.device(), 0, &FORMATS) } {
                Ok(duplication) => return Ok(duplication),
                Err(error) => tracing::warn!(
                    %error,
                    "DuplicateOutput1 failed on an HDR display; falling back to clamped BGRA8"
                ),
            }
        }
    }
    // SAFETY: `output` and the D3D device belong to the same DXGI adapter.
    unsafe { output.DuplicateOutput(d3d.device()) }.map_err(|error| error.to_string())
}

fn is_capture_format(format: DXGI_FORMAT) -> bool {
    format == DXGI_FORMAT_B8G8R8A8_UNORM || format == DXGI_FORMAT_R16G16B16A16_FLOAT
}

pub(super) fn find_output(
    monitor: MonitorGeometry,
) -> Result<(IDXGIAdapter, IDXGIOutput1), String> {
    // SAFETY: CreateDXGIFactory1 initializes and returns an owned COM interface.
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|error| error.to_string())?;
    let mut adapter_index = 0;
    loop {
        // SAFETY: indices are advanced until DXGI_ERROR_NOT_FOUND.
        let adapter = match unsafe { factory.EnumAdapters1(adapter_index) } {
            Ok(adapter) => adapter,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => return Err(error.to_string()),
        };
        let mut output_index = 0;
        loop {
            // SAFETY: indices are advanced until DXGI_ERROR_NOT_FOUND.
            let output: IDXGIOutput = match unsafe { adapter.EnumOutputs(output_index) } {
                Ok(output) => output,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(error) => return Err(error.to_string()),
            };
            // SAFETY: `desc` is returned by the live output interface.
            let desc = unsafe { output.GetDesc() }.map_err(|error| error.to_string())?;
            if desc.Monitor.0 as usize == monitor.identity() {
                let adapter: IDXGIAdapter = adapter.cast().map_err(|error| error.to_string())?;
                let output = output.cast().map_err(|error| error.to_string())?;
                return Ok((adapter, output));
            }
            output_index += 1;
        }
        adapter_index += 1;
    }
    Err("DXGI output for the requested monitor was not found".to_owned())
}

fn validate_duplication(duplication: &IDXGIOutputDuplication) -> Result<(u32, u32), String> {
    // SAFETY: GetDesc writes and returns a value owned by the live duplication interface.
    let desc = unsafe { duplication.GetDesc() };
    if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY {
        return Err(format!(
            "rotated DXGI outputs are unsupported (rotation {})",
            desc.Rotation.0
        ));
    }
    if !is_capture_format(desc.ModeDesc.Format) {
        return Err(format!(
            "DXGI output format {} is neither BGRA8 nor FP16",
            desc.ModeDesc.Format.0
        ));
    }
    if desc.ModeDesc.Width == 0 || desc.ModeDesc.Height == 0 {
        return Err("DXGI output has zero dimensions".to_owned());
    }
    Ok((desc.ModeDesc.Width, desc.ModeDesc.Height))
}

fn create_private_texture(
    d3d: &D3dDevice,
    mut desc: D3D11_TEXTURE2D_DESC,
) -> Result<ID3D11Texture2D, DxgiRefreshError> {
    desc.MipLevels = 1;
    desc.ArraySize = 1;
    desc.Usage = D3D11_USAGE_DEFAULT;
    desc.BindFlags = 0;
    desc.CPUAccessFlags = 0;
    desc.MiscFlags = 0;
    let mut texture = None;
    // SAFETY: `desc` is copied from a live frame and normalized for a private GPU texture.
    unsafe {
        d3d.device()
            .CreateTexture2D(&desc, None, Some(&mut texture))
            .map_err(|error| DxgiRefreshError::Message(error.to_string()))?;
    }
    texture.ok_or_else(|| {
        DxgiRefreshError::Message("CreateTexture2D returned no DXGI cache texture".to_owned())
    })
}

fn texture_desc(texture: &ID3D11Texture2D) -> D3D11_TEXTURE2D_DESC {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `desc` is valid writable storage for this live texture.
    unsafe { texture.GetDesc(&mut desc) };
    desc
}
