#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::slice;

use gr_core::PixelRect;
use image::RgbaImage;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HDC, HGDIOBJ,
    ROP_CODE, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};

use super::geometry::{hwnd_from_u64, window_dims, MonitorGeometry};
use super::readback::bgra_to_rgba_opaque_image;

const DIB_CACHE_CAPACITY: usize = 8;
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

#[derive(Debug)]
struct DibSurface {
    dc: usize,
    bitmap: usize,
    previous: usize,
    bits: usize,
    width: u32,
    height: u32,
    last_used: u64,
}

impl DibSurface {
    fn new(screen_dc: HDC, width: u32, height: u32, last_used: u64) -> Result<Self, String> {
        // SAFETY: `screen_dc` is a live display DC owned by GdiGrabber.
        let dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
        if dc.is_invalid() {
            return Err("CreateCompatibleDC failed".to_owned());
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: width.saturating_mul(height).saturating_mul(4),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: `info` is a valid top-down 32-bit DIB description and `bits` is writable.
        let bitmap =
            unsafe { CreateDIBSection(Some(screen_dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
                .map_err(|error| {
                    // SAFETY: the unselected memory DC is still owned by this constructor.
                    unsafe {
                        let _ = DeleteDC(dc);
                    }
                    error.to_string()
                })?;
        if bits.is_null() {
            // SAFETY: `bitmap` and `dc` were created above and have not been selected or freed elsewhere.
            unsafe {
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
            }
            return Err("CreateDIBSection returned a null pixel buffer".to_owned());
        }
        // SAFETY: `bitmap` is live and is selected into the compatible DC exactly once here.
        let previous = unsafe { SelectObject(dc, bitmap.into()) };
        if previous.is_invalid() {
            // SAFETY: selection failed, so both newly-created handles remain exclusively owned here.
            unsafe {
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
            }
            return Err("SelectObject failed".to_owned());
        }
        Ok(Self {
            dc: dc.0 as usize,
            bitmap: bitmap.0 as usize,
            previous: previous.0 as usize,
            bits: bits as usize,
            width,
            height,
            last_used,
        })
    }

    fn dc(&self) -> HDC {
        HDC(self.dc as *mut c_void)
    }

    fn capture_screen(&self, screen_dc: HDC, source_x: i32, source_y: i32) -> Result<(), String> {
        let raster_op = ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
        // SAFETY: both DCs are live, the destination DIB matches the requested extent, and coordinates are values.
        unsafe {
            BitBlt(
                self.dc(),
                0,
                0,
                self.width as i32,
                self.height as i32,
                Some(screen_dc),
                source_x,
                source_y,
                raster_op,
            )
        }
        .map_err(|error| error.to_string())
    }

    fn capture_window(&self, hwnd: u64) -> Result<(), String> {
        // SAFETY: `hwnd` is validated by window_dims and the destination DC owns a matching DIB.
        let rendered = unsafe { PrintWindow(hwnd_from_u64(hwnd), self.dc(), PW_RENDERFULLCONTENT) };
        if rendered.as_bool() {
            Ok(())
        } else {
            Err("PrintWindow failed".to_owned())
        }
    }

    fn image(&self) -> Result<RgbaImage, String> {
        let byte_len = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| "DIB pixel buffer size overflow".to_owned())?;
        // SAFETY: the DIB section owns `byte_len` bytes for its lifetime and no GDI call runs concurrently.
        let bytes = unsafe { slice::from_raw_parts(self.bits as *const u8, byte_len) };
        // GDI DIBs (BI_RGB 32-bit) are top-down BGRA with alpha = 0; the helper
        // rewrites each pixel's alpha to 0xFF while the BGRA bytes are still hot
        // in cache, avoiding the previously-required second full pass over the
        // buffer.
        bgra_to_rgba_opaque_image(bytes, self.width as usize * 4, self.width, self.height)
            .map_err(|error| error.to_string())
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        let dc = HDC(self.dc as *mut c_void);
        // SAFETY: these handles are exclusively owned by this surface and are released in GDI order.
        unsafe {
            if self.previous != 0 {
                SelectObject(dc, HGDIOBJ(self.previous as *mut c_void));
            }
            if self.bitmap != 0 {
                let _ = DeleteObject(HGDIOBJ(self.bitmap as *mut c_void));
            }
            if self.dc != 0 {
                let _ = DeleteDC(dc);
            }
        }
    }
}

/// A screen DC borrowed for the duration of one capture, released on drop.
///
/// Deliberately **not** cached across calls. `GetDC(None)` hands back a DC from USER's
/// per-thread cache, and capture runs on pooled `spawn_blocking` threads that tokio reaps
/// after an idle period. A handle held past its originating thread's lifetime goes stale,
/// and every later `CreateCompatibleDC` against it fails — the first capture after startup
/// would succeed and everything afterwards would report "CreateCompatibleDC failed".
/// Acquiring per call costs one cheap USER round-trip and cannot go stale.
struct ScreenDc(HDC);

impl ScreenDc {
    fn acquire() -> Result<Self, String> {
        // SAFETY: GetDC(None) returns the screen DC or a null handle; released in Drop.
        let dc = unsafe { GetDC(None) };
        if dc.is_invalid() {
            return Err("GetDC failed".to_owned());
        }
        Ok(Self(dc))
    }

    fn handle(&self) -> HDC {
        self.0
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: releases exactly the DC acquired in `acquire`, on the acquiring thread.
        unsafe { ReleaseDC(None, self.0) };
    }
}

/// Cached DIB surfaces for GDI capture. The memory DCs here are process-owned GDI objects,
/// so they stay valid across threads — only the screen DC they were created *compatible
/// with* is transient, and that is acquired per call.
#[derive(Debug, Default)]
pub(crate) struct GdiGrabber {
    surfaces: HashMap<(u32, u32), DibSurface>,
    clock: u64,
}

impl GdiGrabber {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear(&mut self) {
        self.surfaces.clear();
    }

    pub(crate) fn capture_rois(
        &mut self,
        monitor: MonitorGeometry,
        rois: &[PixelRect],
    ) -> Result<Vec<RgbaImage>, String> {
        let screen = ScreenDc::acquire()?;
        let mut images = Vec::with_capacity(rois.len());
        for roi in rois {
            validate_roi(*roi, monitor.width, monitor.height)?;
            let source_x = i64::from(monitor.left) + i64::from(roi.x);
            let source_y = i64::from(monitor.top) + i64::from(roi.y);
            let source_x = i32::try_from(source_x)
                .map_err(|_| "GDI source x coordinate overflow".to_owned())?;
            let source_y = i32::try_from(source_y)
                .map_err(|_| "GDI source y coordinate overflow".to_owned())?;
            images.push(
                self.capture_into(screen.handle(), roi.width, roi.height, |surface| {
                    surface.capture_screen(screen.handle(), source_x, source_y)
                })?,
            );
        }
        Ok(images)
    }

    pub(crate) fn capture_window(&mut self, hwnd: u64) -> Result<RgbaImage, String> {
        let (width, height) =
            window_dims(hwnd).ok_or_else(|| "capture window is no longer available".to_owned())?;
        let screen = ScreenDc::acquire()?;
        self.capture_into(screen.handle(), width, height, |surface| {
            surface.capture_window(hwnd)
        })
    }

    fn capture_into(
        &mut self,
        screen_dc: HDC,
        width: u32,
        height: u32,
        capture: impl FnOnce(&DibSurface) -> Result<(), String>,
    ) -> Result<RgbaImage, String> {
        self.clock = self.clock.wrapping_add(1);
        let key = (width.max(1), height.max(1));
        let surface = if let Some(surface) = self.surfaces.get_mut(&key) {
            surface.last_used = self.clock;
            surface
        } else {
            if self.surfaces.len() >= DIB_CACHE_CAPACITY {
                if let Some(oldest) = self
                    .surfaces
                    .iter()
                    .min_by_key(|(_, surface)| surface.last_used)
                    .map(|(key, _)| *key)
                {
                    self.surfaces.remove(&oldest);
                }
            }
            let surface = DibSurface::new(screen_dc, key.0, key.1, self.clock)?;
            self.surfaces.entry(key).or_insert(surface)
        };
        capture(surface)?;
        surface.image()
    }
}

fn validate_roi(roi: PixelRect, width: u32, height: u32) -> Result<(), String> {
    if roi.x < 0 || roi.y < 0 || roi.width == 0 || roi.height == 0 {
        return Err("invalid GDI capture ROI".to_owned());
    }
    let right = (roi.x as u32).checked_add(roi.width);
    let bottom = (roi.y as u32).checked_add(roi.height);
    if right.is_none_or(|right| right > width) || bottom.is_none_or(|bottom| bottom > height) {
        return Err(format!(
            "GDI capture ROI ({}, {}, {}, {}) exceeds monitor {}x{}",
            roi.x, roi.y, roi.width, roi.height, width, height
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
