#![allow(unsafe_code)]
//! GPU adapter diagnostics for the session log.
//!
//! Capture copies every frame on the GPU of the D3D device it runs on. When
//! that is not the GPU driving the game's monitor (a hybrid laptop, or a
//! per-app "graphics preference" that changes between launches), every frame
//! crosses adapters, which is slow and can stall. These lines let a session
//! log show which GPUs exist and which one capture uses. They are `DEBUG`
//! (developer mode only) and are skipped entirely when that level is off.

use tracing::debug;
use windows::core::Interface;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1,
    DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND,
};

use super::geometry::{resolve_monitor, window_on_monitor};
use super::GpuCaptureEngine;
use super::SessionKey;

const MIB: usize = 1024 * 1024;

/// What one DXGI adapter reports about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AdapterInfo {
    name: String,
    vendor_id: u32,
    device_id: u32,
    /// Locally unique id; equal ids mean the same adapter.
    luid: i64,
    dedicated_vram_mib: usize,
    shared_memory_mib: usize,
    software: bool,
}

impl AdapterInfo {
    fn read(adapter: &IDXGIAdapter1) -> Result<Self, String> {
        // SAFETY: GetDesc1 returns a value owned by the live adapter interface.
        let desc = unsafe { adapter.GetDesc1() }.map_err(|error| error.to_string())?;
        let name_len = desc
            .Description
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(desc.Description.len());
        Ok(Self {
            name: String::from_utf16_lossy(&desc.Description[..name_len]),
            vendor_id: desc.VendorId,
            device_id: desc.DeviceId,
            luid: (i64::from(desc.AdapterLuid.HighPart) << 32)
                | i64::from(desc.AdapterLuid.LowPart),
            dedicated_vram_mib: desc.DedicatedVideoMemory / MIB,
            shared_memory_mib: desc.SharedSystemMemory / MIB,
            software: desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0,
        })
    }
}

/// Maps a PCI vendor id to the brand a support reader recognizes.
fn vendor_name(vendor_id: u32) -> &'static str {
    match vendor_id {
        0x10de => "NVIDIA",
        0x1002 | 0x1022 => "AMD",
        0x8086 => "Intel",
        0x1414 => "Microsoft",
        0x5143 => "Qualcomm",
        _ => "unknown",
    }
}

/// One enumerated adapter plus whether it drives the target's monitor.
struct EnumeratedAdapter {
    info: AdapterInfo,
    output_count: u32,
    drives_target_monitor: bool,
}

fn enumerate(target_monitor: Option<usize>) -> Result<Vec<EnumeratedAdapter>, String> {
    // SAFETY: CreateDXGIFactory1 initializes and returns an owned COM interface.
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|error| error.to_string())?;
    let mut adapters = Vec::new();
    for adapter_index in 0.. {
        // SAFETY: indices are advanced until DXGI_ERROR_NOT_FOUND.
        let adapter = match unsafe { factory.EnumAdapters1(adapter_index) } {
            Ok(adapter) => adapter,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => return Err(error.to_string()),
        };
        let info = AdapterInfo::read(&adapter)?;
        let mut output_count = 0;
        let mut drives_target_monitor = false;
        for output_index in 0.. {
            // SAFETY: indices are advanced until DXGI_ERROR_NOT_FOUND.
            let output = match unsafe { adapter.EnumOutputs(output_index) } {
                Ok(output) => output,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(error) => return Err(error.to_string()),
            };
            output_count += 1;
            // SAFETY: GetDesc returns a value owned by the live output interface.
            let desc = unsafe { output.GetDesc() }.map_err(|error| error.to_string())?;
            if target_monitor == Some(desc.Monitor.0 as usize) {
                drives_target_monitor = true;
            }
        }
        adapters.push(EnumeratedAdapter {
            info,
            output_count,
            drives_target_monitor,
        });
    }
    Ok(adapters)
}

fn target_monitor(key: SessionKey) -> Result<usize, String> {
    match key {
        SessionKey::Monitor { id } => resolve_monitor(id).map(|monitor| monitor.identity()),
        SessionKey::Window { hwnd } => {
            window_on_monitor(hwnd).map(|window| window.monitor.identity())
        }
    }
}

fn capture_device_adapter(engine: &GpuCaptureEngine) -> Result<AdapterInfo, String> {
    let device = engine.default_device().map_err(|failure| failure.message)?;
    let dxgi_device: IDXGIDevice = device.device().cast().map_err(|error| error.to_string())?;
    // SAFETY: the device is live; GetAdapter returns an owned COM reference.
    let adapter: IDXGIAdapter =
        unsafe { dxgi_device.GetAdapter() }.map_err(|error| error.to_string())?;
    let adapter: IDXGIAdapter1 = adapter.cast().map_err(|error| error.to_string())?;
    AdapterInfo::read(&adapter)
}

/// Logs every GPU, the one driving the target's monitor, and the one the
/// WGC capture device runs on. DXGI duplication always runs on the adapter
/// that drives the monitor, so only the WGC device can differ from it.
pub(crate) fn log_session_gpu_diagnostics(engine: &GpuCaptureEngine, key: SessionKey) {
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    let monitor = match target_monitor(key) {
        Ok(monitor) => Some(monitor),
        Err(error) => {
            debug!(target = ?key, %error, "could not resolve the capture target's monitor");
            None
        }
    };
    let adapters = match enumerate(monitor) {
        Ok(adapters) => adapters,
        Err(error) => {
            debug!(%error, "GPU adapter enumeration failed");
            Vec::new()
        }
    };
    let hardware_count = adapters
        .iter()
        .filter(|adapter| !adapter.info.software)
        .count();
    debug!(
        adapter_count = adapters.len(),
        hardware_count, "GPU adapters detected"
    );
    for (index, adapter) in adapters.iter().enumerate() {
        let info = &adapter.info;
        debug!(
            index,
            name = %info.name,
            vendor = vendor_name(info.vendor_id),
            vendor_id = format_args!("{:#06x}", info.vendor_id),
            device_id = format_args!("{:#06x}", info.device_id),
            luid = format_args!("{:#x}", info.luid),
            dedicated_vram_mib = info.dedicated_vram_mib,
            shared_memory_mib = info.shared_memory_mib,
            software = info.software,
            output_count = adapter.output_count,
            drives_target_monitor = adapter.drives_target_monitor,
            "GPU adapter"
        );
    }
    let monitor_adapter = adapters
        .iter()
        .find(|adapter| adapter.drives_target_monitor)
        .map(|adapter| &adapter.info);
    match capture_device_adapter(engine) {
        Ok(device) => debug!(
            target = ?key,
            name = %device.name,
            vendor = vendor_name(device.vendor_id),
            luid = format_args!("{:#x}", device.luid),
            target_monitor_adapter = monitor_adapter.map(|info| info.name.as_str()),
            same_adapter_as_target_monitor =
                monitor_adapter.map(|info| info.luid == device.luid),
            "GPU capture device adapter"
        ),
        Err(error) => debug!(%error, "could not read the GPU capture device adapter"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_names_cover_common_gpus() {
        assert_eq!(vendor_name(0x10de), "NVIDIA");
        assert_eq!(vendor_name(0x1002), "AMD");
        assert_eq!(vendor_name(0x8086), "Intel");
        assert_eq!(vendor_name(0x1414), "Microsoft");
        assert_eq!(vendor_name(0xffff), "unknown");
    }

    #[test]
    fn enumeration_reports_at_least_the_software_adapter() {
        // Windows always exposes the Microsoft Basic Render Driver, so even a
        // headless CI runner enumerates one adapter.
        let adapters = enumerate(None).expect("DXGI enumeration succeeds");
        assert!(!adapters.is_empty(), "DXGI reported no adapters at all");
        assert!(adapters
            .iter()
            .all(|adapter| !adapter.drives_target_monitor));
    }
}
