// The display colour state is only reachable through DXGI and the Win32
// DisplayConfig FFI, which the `windows` crate exposes as `unsafe` functions
// with no safe wrapper. Every call here is a synchronous query into
// caller-owned, correctly sized storage.
#![allow(unsafe_code)]

//! Per-display HDR detection for the capture engine.
//!
//! A display is captured as FP16 and tone-mapped (see [`super::tonemap`]) only
//! while Windows HDR ("advanced color") is on for it; every other display keeps
//! the plain BGRA8 path.

use std::mem::size_of;
use std::sync::OnceLock;

use tracing::debug;
use windows::core::Interface;
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SOURCE_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
use windows::Win32::Graphics::Dxgi::IDXGIOutput6;

use super::dxgi;
use super::geometry::MonitorGeometry;
use super::tonemap::HdrInfo;

/// Set to `off` (or `0` / `false`) to force the SDR capture path on HDR
/// displays — the A/B switch for diagnosing capture-colour reports.
const HDR_OVERRIDE_ENV: &str = "GR_CAPTURE_HDR";
/// Windows reports SDR white in thousandths of the 80-nit scRGB unit.
const SDR_WHITE_LEVEL_UNIT: f32 = 1_000.0;
const SCRGB_UNIT_NITS: f32 = 80.0;

/// HDR state of `monitor`, or `None` when it is SDR, cannot be queried, or
/// HDR capture is disabled via [`HDR_OVERRIDE_ENV`].
#[must_use]
pub(crate) fn probe(monitor: MonitorGeometry) -> Option<HdrInfo> {
    if hdr_capture_disabled() {
        return None;
    }
    let (_, output) = dxgi::find_output(monitor)
        .inspect_err(|error| debug!(%error, "HDR probe: DXGI output not found"))
        .ok()?;
    // `IDXGIOutput6` is Windows 10 1803+; older builds have no HDR desktop.
    let output: IDXGIOutput6 = output.cast().ok()?;
    // SAFETY: `GetDesc1` returns a value-typed description of the live output.
    let desc = unsafe { output.GetDesc1() }.ok()?;
    if desc.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
        return None;
    }
    let sdr_white_nits = sdr_white_nits(&desc.DeviceName).unwrap_or_else(|| {
        debug!("HDR probe: SDR white level unavailable, assuming 80 nits");
        SCRGB_UNIT_NITS
    });
    Some(HdrInfo {
        sdr_white_nits,
        peak_nits: desc.MaxLuminance,
    })
}

fn hdr_capture_disabled() -> bool {
    static DISABLED: OnceLock<bool> = OnceLock::new();
    *DISABLED.get_or_init(|| {
        std::env::var(HDR_OVERRIDE_ENV).is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "off" | "0" | "false"
            )
        })
    })
}

/// The "SDR content brightness" for the display whose GDI name is
/// `gdi_device_name` (`\\.\DISPLAYn`, as in `DXGI_OUTPUT_DESC1::DeviceName`).
fn sdr_white_nits(gdi_device_name: &[u16; 32]) -> Option<f32> {
    let wanted = trim_nul(gdi_device_name);
    let paths = active_paths()?;
    let path = paths
        .iter()
        .find(|path| source_name(path).is_some_and(|name| trim_nul(&name) == wanted))?;
    let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
            size: size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        SDRWhiteLevel: 0,
    };
    // SAFETY: the packet is a correctly sized, initialized request header.
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut white.header) };
    (status == 0 && white.SDRWhiteLevel > 0)
        .then(|| white.SDRWhiteLevel as f32 / SDR_WHITE_LEVEL_UNIT * SCRGB_UNIT_NITS)
}

/// GDI device name (`\\.\DISPLAYn`) of the source a display path scans out.
fn source_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<[u16; 32]> {
    let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: the packet is a correctly sized, initialized request header.
    let status = unsafe { DisplayConfigGetDeviceInfo(&mut source.header) };
    (status == 0).then_some(source.viewGdiDeviceName)
}

fn active_paths() -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    let (mut path_count, mut mode_count) = (0u32, 0u32);
    // SAFETY: both out-pointers reference valid local storage.
    let status = unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    // SAFETY: the arrays hold exactly the element counts passed alongside them.
    let status = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    paths.truncate(path_count as usize);
    Some(paths)
}

fn trim_nul(name: &[u16]) -> &[u16] {
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    &name[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_at_first_nul() {
        let mut name = [0u16; 32];
        name[..3].copy_from_slice(&[b'a'.into(), b'b'.into(), b'c'.into()]);
        assert_eq!(trim_nul(&name), &[97, 98, 99]);
        assert_eq!(
            trim_nul(&[1, 2]),
            &[1, 2],
            "an unterminated name is kept whole"
        );
    }
}
