//! Media Foundation calls behind the video-device capture path: enumeration,
//! opening a device in the mode [`choose_mode`] picks, and copying one sample
//! into a packed [`RawFrame`] buffer. The only file of `video_device` that
//! touches COM.

#![allow(unsafe_code)]

use gr_core::CaptureDeviceInfo;
use windows::core::{Interface, GUID, HRESULT, HSTRING, PWSTR};
use windows::Win32::Foundation::{ERROR_BUSY, ERROR_SHARING_VIOLATION, E_ACCESSDENIED};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFActivate, IMFAttributes, IMFMediaSource, IMFMediaType, IMFSample,
    IMFSourceReader, MFCreateAttributes, MFCreateDeviceSource, MFCreateMediaType,
    MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFMediaType_Video, MFShutdown,
    MFStartup, MFVideoFormat_ARGB32, MFVideoFormat_NV12, MFVideoFormat_RGB32, MFVideoFormat_YUY2,
    MFVideoTransferMatrix_BT601, MFVideoTransferMatrix_BT709, MFSTARTUP_NOSOCKET,
    MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_E_HW_MFT_FAILED_START_STREAMING,
    MF_E_NO_MORE_TYPES, MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED,
    MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED, MF_LOW_LATENCY, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_MT_YUV_MATRIX,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};

use super::format_choice::{choose_mode, Mode};
use super::frame::{PixelFormat, YuvMatrix};

pub(crate) const VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// `MF_DEVSOURCE_ATTRIBUTE_FRAMESERVER_SHARE_MODE` (mfidl.h, Windows 11 build
/// 26100+), not in the `windows` crate yet. Older builds ignore the attribute
/// and open the device exclusively, exactly as without it.
const MF_DEVSOURCE_ATTRIBUTE_FRAMESERVER_SHARE_MODE: GUID =
    GUID::from_u128(0x44d1a9bc_2999_4238_ae43_0730ceb2ab1b);

/// How a device is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// Frame Server sharing: runs alongside the application that controls the
    /// device (typically OBS), but must use the format that application set.
    Shared,
    /// Exclusive control: picks the mode, but locks every other application out.
    Controlling,
}

/// COM (MTA) + Media Foundation for the current thread, released on drop.
/// Both are reference counted, so nesting guards on one thread is fine.
pub(crate) struct MfRuntime {
    uninit_com: bool,
}

impl MfRuntime {
    pub(crate) fn start() -> Result<Self, String> {
        // S_FALSE (already initialized) still needs a balancing uninit; a
        // thread already in an STA keeps it and MF works there too.
        let uninit_com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        if let Err(error) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) } {
            if uninit_com {
                unsafe { CoUninitialize() };
            }
            return Err(format!("Media Foundation is unavailable: {error}"));
        }
        Ok(Self { uninit_com })
    }
}

impl Drop for MfRuntime {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            if self.uninit_com {
                CoUninitialize();
            }
        }
    }
}

/// Every video capture device Windows exposes (capture cards, grabbers and
/// cameras alike — the driver does not say which is which).
pub(crate) fn list_devices() -> Result<Vec<CaptureDeviceInfo>, String> {
    let attributes = video_capture_attributes(1)?;
    let mut raw: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    unsafe { MFEnumDeviceSources(&attributes, &mut raw, &mut count) }
        .map_err(|error| describe("enumerating video devices", &error))?;
    if raw.is_null() {
        return Ok(Vec::new());
    }
    // Take ownership of every activate (so each is released) before freeing
    // the CoTaskMem array that held them.
    let activates: Vec<Option<IMFActivate>> = unsafe {
        std::slice::from_raw_parts_mut(raw, count as usize)
            .iter_mut()
            .map(Option::take)
            .collect()
    };
    unsafe { CoTaskMemFree(Some(raw.cast())) };

    Ok(activates
        .into_iter()
        .flatten()
        .filter_map(|activate| {
            let id = allocated_string(
                &activate,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            )?;
            let name = allocated_string(&activate, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                .unwrap_or_else(|| "Urządzenie wideo".to_owned());
            Some(CaptureDeviceInfo { id, name })
        })
        .collect())
}

/// The geometry and layout of the stream a device was opened with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StreamLayout {
    pub format: PixelFormat,
    pub matrix: YuvMatrix,
    pub width: u32,
    pub height: u32,
    /// Bytes between rows of a non-2D buffer; negative for bottom-up RGB.
    pub stride: i32,
}

pub(crate) struct OpenedDevice {
    pub source: IMFMediaSource,
    pub reader: IMFSourceReader,
    pub layout: StreamLayout,
    pub access: Access,
}

pub(crate) fn open_device(id: &str, access: Access) -> Result<OpenedDevice, String> {
    let attributes = video_capture_attributes(3)?;
    unsafe {
        attributes.SetString(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            &HSTRING::from(id),
        )
    }
    .map_err(|error| describe("selecting the device", &error))?;
    if access == Access::Shared {
        unsafe { attributes.SetUINT32(&MF_DEVSOURCE_ATTRIBUTE_FRAMESERVER_SHARE_MODE, 1) }
            .map_err(|error| describe("requesting shared access", &error))?;
    }
    let source = unsafe { MFCreateDeviceSource(&attributes) }
        .map_err(|error| describe("opening the device", &error))?;

    let reader_attributes = new_attributes(2)?;
    unsafe {
        // Lets the reader insert a decoder + colour converter when the chosen
        // mode is not a layout `RawFrame` reads directly (typically MJPG).
        reader_attributes
            .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
            .map_err(|error| describe("configuring the reader", &error))?;
        // Best effort: fewer buffered frames means fresher OCR input.
        let _ = reader_attributes.SetUINT32(&MF_LOW_LATENCY, 1);
    }
    let reader = unsafe { MFCreateSourceReaderFromMediaSource(&source, &reader_attributes) }
        .map_err(|error| describe("starting the device stream", &error))?;
    let opened = configure_reader(&reader, access).map(|layout| OpenedDevice {
        source: source.clone(),
        reader,
        layout,
        access,
    });
    if opened.is_err() {
        unsafe {
            let _ = source.Shutdown();
        }
    }
    opened
}

fn configure_reader(reader: &IMFSourceReader, access: Access) -> Result<StreamLayout, String> {
    unsafe {
        reader
            .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
            .and_then(|()| reader.SetStreamSelection(VIDEO_STREAM, true))
            .map_err(|error| describe("selecting the video stream", &error))?;
    }
    match access {
        Access::Shared => configure_shared(reader),
        Access::Controlling => configure_controlling(reader),
    }
}

/// A sharing instance may not change the device mode, so it reads the format
/// the controlling application chose, decoded to RGB in the reader when it is
/// not a layout `RawFrame` reads directly.
fn configure_shared(reader: &IMFSourceReader) -> Result<StreamLayout, String> {
    let current = unsafe { reader.GetCurrentMediaType(VIDEO_STREAM) }
        .map_err(|error| describe("reading the shared stream format", &error))?;
    let subtype = unsafe { current.GetGUID(&MF_MT_SUBTYPE) }
        .map_err(|error| describe("reading the shared stream format", &error))?;
    if pixel_format(subtype).is_none() {
        request_rgb_output(reader)?;
    }
    current_layout(reader)
}

fn configure_controlling(reader: &IMFSourceReader) -> Result<StreamLayout, String> {
    let mut modes = Vec::new();
    for index in 0.. {
        match unsafe { reader.GetNativeMediaType(VIDEO_STREAM, index) } {
            Ok(media_type) => modes.extend(read_mode(index, &media_type)),
            Err(error) if error.code() == MF_E_NO_MORE_TYPES => break,
            Err(error) => return Err(describe("listing device modes", &error)),
        }
    }
    let mode = choose_mode(&modes).ok_or("the device offers no video mode")?;
    let native = unsafe { reader.GetNativeMediaType(VIDEO_STREAM, mode.index) }
        .map_err(|error| describe("reading the device mode", &error))?;
    unsafe { reader.SetCurrentMediaType(VIDEO_STREAM, None, &native) }
        .map_err(|error| describe("selecting the device mode", &error))?;
    if mode.native.is_none() {
        request_rgb_output(reader)?;
    }
    current_layout(reader)
}

fn request_rgb_output(reader: &IMFSourceReader) -> Result<(), String> {
    let rgb =
        unsafe { MFCreateMediaType() }.map_err(|error| describe("creating RGB output", &error))?;
    unsafe {
        rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .and_then(|()| rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32))
            .and_then(|()| reader.SetCurrentMediaType(VIDEO_STREAM, None, &rgb))
            .map_err(|error| describe("decoding the device mode", &error))
    }
}

/// Re-reads the reader's output type — after opening, and whenever the
/// stream reports a media type change (e.g. the HDMI source switched mode).
pub(crate) fn current_layout(reader: &IMFSourceReader) -> Result<StreamLayout, String> {
    let media_type = unsafe { reader.GetCurrentMediaType(VIDEO_STREAM) }
        .map_err(|error| describe("reading the stream format", &error))?;
    let subtype = unsafe { media_type.GetGUID(&MF_MT_SUBTYPE) }
        .map_err(|error| describe("reading the stream format", &error))?;
    let format = pixel_format(subtype).ok_or("the device stream format is not supported")?;
    let (width, height) = unsafe { media_type.GetUINT64(&MF_MT_FRAME_SIZE) }
        .map(split_u64)
        .map_err(|error| describe("reading the frame size", &error))?;
    let (_, row_bytes) = format.packed_layout(width, height);
    let stride = unsafe { media_type.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
        .map(|stride| stride as i32)
        .unwrap_or(row_bytes as i32);
    let matrix = match unsafe { media_type.GetUINT32(&MF_MT_YUV_MATRIX) } {
        Ok(value) if value as i32 == MFVideoTransferMatrix_BT601.0 => YuvMatrix::Bt601,
        Ok(value) if value as i32 == MFVideoTransferMatrix_BT709.0 => YuvMatrix::Bt709,
        _ => YuvMatrix::for_height(height),
    };
    Ok(StreamLayout {
        format,
        matrix,
        width,
        height,
        stride,
    })
}

/// Copies `sample` into `dst` as packed rows (see `PixelFormat::packed_layout`).
pub(crate) fn copy_sample(
    sample: &IMFSample,
    layout: &StreamLayout,
    dst: &mut Vec<u8>,
) -> Result<(), String> {
    let (rows, row_bytes) = layout.format.packed_layout(layout.width, layout.height);
    let buffer = unsafe { sample.ConvertToContiguousBuffer() }
        .map_err(|error| describe("reading a frame", &error))?;
    dst.clear();
    dst.reserve(rows * row_bytes);

    if let Ok(buffer_2d) = buffer.cast::<IMF2DBuffer>() {
        let mut scanline0 = std::ptr::null_mut();
        let mut pitch = 0i32;
        unsafe { buffer_2d.Lock2D(&mut scanline0, &mut pitch) }
            .map_err(|error| describe("locking a frame", &error))?;
        // SAFETY: Lock2D guarantees `rows` rows of at least `|pitch|` bytes
        // starting at scanline0 and stepping by `pitch` (negative for
        // bottom-up), for the planes of the negotiated format.
        let copied = unsafe { copy_rows(scanline0, pitch as isize, rows, row_bytes, dst) };
        unsafe {
            let _ = buffer_2d.Unlock2D();
        }
        return copied;
    }

    let mut data = std::ptr::null_mut();
    let mut length = 0u32;
    unsafe { buffer.Lock(&mut data, None, Some(&mut length)) }
        .map_err(|error| describe("locking a frame", &error))?;
    let stride = layout.stride as isize;
    let needed = rows.saturating_mul(stride.unsigned_abs());
    let copied = if (length as usize) < needed || stride.unsigned_abs() < row_bytes {
        Err(format!("frame buffer is {length} bytes, expected {needed}"))
    } else {
        // A bottom-up buffer starts at its last row.
        let first = if stride < 0 {
            unsafe { data.offset(-stride * (rows as isize - 1)) }
        } else {
            data
        };
        // SAFETY: the length check above bounds every row read.
        unsafe { copy_rows(first, stride, rows, row_bytes, dst) }
    };
    unsafe {
        let _ = buffer.Unlock();
    }
    copied
}

unsafe fn copy_rows(
    first: *const u8,
    pitch: isize,
    rows: usize,
    row_bytes: usize,
    dst: &mut Vec<u8>,
) -> Result<(), String> {
    if first.is_null() || pitch.unsigned_abs() < row_bytes {
        return Err(format!(
            "invalid frame pitch {pitch} for {row_bytes}-byte rows"
        ));
    }
    for row in 0..rows {
        let start = unsafe { first.offset(pitch * row as isize) };
        dst.extend_from_slice(unsafe { std::slice::from_raw_parts(start, row_bytes) });
    }
    Ok(())
}

fn read_mode(index: u32, media_type: &IMFMediaType) -> Option<Mode> {
    let major = unsafe { media_type.GetGUID(&MF_MT_MAJOR_TYPE) }.ok()?;
    if major != MFMediaType_Video {
        return None;
    }
    let subtype = unsafe { media_type.GetGUID(&MF_MT_SUBTYPE) }.ok()?;
    let (width, height) = split_u64(unsafe { media_type.GetUINT64(&MF_MT_FRAME_SIZE) }.ok()?);
    let fps_milli = unsafe { media_type.GetUINT64(&MF_MT_FRAME_RATE) }
        .ok()
        .map(split_u64)
        .filter(|&(_, denominator)| denominator > 0)
        .map_or(0, |(numerator, denominator)| {
            (u64::from(numerator) * 1000 / u64::from(denominator)).min(u64::from(u32::MAX)) as u32
        });
    Some(Mode {
        index,
        width,
        height,
        fps_milli,
        native: pixel_format(subtype),
    })
}

fn pixel_format(subtype: windows::core::GUID) -> Option<PixelFormat> {
    if subtype == MFVideoFormat_NV12 {
        Some(PixelFormat::Nv12)
    } else if subtype == MFVideoFormat_YUY2 {
        Some(PixelFormat::Yuy2)
    } else if subtype == MFVideoFormat_RGB32 || subtype == MFVideoFormat_ARGB32 {
        Some(PixelFormat::Bgrx)
    } else {
        None
    }
}

/// MF packs two `u32`s (width/height, numerator/denominator) high word first.
fn split_u64(value: u64) -> (u32, u32) {
    ((value >> 32) as u32, value as u32)
}

fn new_attributes(size: u32) -> Result<IMFAttributes, String> {
    let mut attributes = None;
    unsafe { MFCreateAttributes(&mut attributes, size) }
        .map_err(|error| describe("allocating attributes", &error))?;
    attributes.ok_or_else(|| "allocating attributes returned nothing".to_owned())
}

fn video_capture_attributes(size: u32) -> Result<IMFAttributes, String> {
    let attributes = new_attributes(size)?;
    unsafe {
        attributes.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )
    }
    .map_err(|error| describe("selecting video devices", &error))?;
    Ok(attributes)
}

fn allocated_string(activate: &IMFActivate, key: &windows::core::GUID) -> Option<String> {
    let mut value = PWSTR::null();
    let mut length = 0u32;
    unsafe { activate.GetAllocatedString(key, &mut value, &mut length) }.ok()?;
    let text = unsafe { value.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(value.0.cast())) };
    text
}

/// Turns the HRESULTs users can act on into a sentence; everything else keeps
/// the system message.
pub(crate) fn describe(action: &str, error: &windows::core::Error) -> String {
    let code = error.code();
    if code == E_ACCESSDENIED {
        return "Windows blocked access to the video device — enable \"Let desktop apps access \
                your camera\" in Settings > Privacy & security > Camera"
            .to_owned();
    }
    if code == HRESULT::from_win32(ERROR_SHARING_VIOLATION.0)
        || code == HRESULT::from_win32(ERROR_BUSY.0)
        || code == MF_E_HW_MFT_FAILED_START_STREAMING
        || code == MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED
    {
        return "the video device is in use by another application. On Windows 11 24H2 or \
                newer GameReader shares it with OBS; otherwise close the other application \
                (e.g. OBS or the capture card's own app), or capture an OBS projector \
                window instead"
            .to_owned();
    }
    if code == MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED {
        return "the video device was disconnected".to_owned();
    }
    format!("{action} failed: {}", error.message())
}
