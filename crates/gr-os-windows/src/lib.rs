//! OS-specific integrations for Windows. Currently provides WASAPI audio
//! ducking (`WindowsAudioDucking`), screen capture (`WindowsCapture`) and
//! Microsoft Store package detection (`package_local_state_dir`).
//! On non-Windows targets a no-op stand-in is exported so the workspace
//! still compiles everywhere.

#[cfg(windows)]
mod capabilities;
#[cfg(windows)]
pub use capabilities::capabilities;

#[cfg(windows)]
mod windows_impl;
#[cfg(windows)]
pub use windows_impl::WindowsAudioDucking;

#[cfg(not(windows))]
mod fallback;
#[cfg(not(windows))]
pub use fallback::{
    capabilities, package_local_state_dir, recover_ducked_volumes, WindowsAudioDucking,
};

#[cfg(windows)]
mod package_storage;
#[cfg(windows)]
pub use package_storage::package_local_state_dir;

#[cfg(windows)]
mod store_updates;
#[cfg(windows)]
pub use store_updates::StoreUpdateSource;

#[cfg(windows)]
mod audio_sessions;
#[cfg(windows)]
mod duck_journal;
#[cfg(windows)]
pub use duck_journal::recover as recover_ducked_volumes;

#[cfg(windows)]
mod process_power;

#[cfg(windows)]
mod process_tree;

#[cfg(windows)]
mod enumeration;
#[cfg(windows)]
pub use enumeration::{
    list_monitor_infos, list_window_infos, process_id_for_window, process_name_for_window,
    target_info,
};

#[cfg(windows)]
mod foreground_scope;
#[cfg(windows)]
pub use foreground_scope::ForegroundScope;

#[cfg(windows)]
mod overlay_geometry;
#[cfg(windows)]
pub use overlay_geometry::WindowsTargetGeometry;

#[cfg(not(windows))]
mod overlay_geometry_fallback;
#[cfg(not(windows))]
pub use overlay_geometry_fallback::WindowsTargetGeometry;

#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub use capture::{CaptureError, WindowsCapture};
#[cfg(windows)]
pub mod picker_thumbnail;
#[cfg(windows)]
pub use picker_thumbnail::{
    encode_thumbnail_jpeg, CaptureBatchError, PickerBatchCapture, PickerBatchTimings,
    PickerThumbnail, MAX_THUMB_WIDTH,
};

#[cfg(windows)]
mod bgra;
#[cfg(windows)]
pub(crate) mod gpu_capture;
#[cfg(windows)]
pub(crate) use gpu_capture::geometry::{resolve_monitor, window_dims as engine_window_dims};
#[cfg(windows)]
pub(crate) use gpu_capture::global as engine_global;
#[cfg(windows)]
pub use gpu_capture::{EngineError, GpuCaptureEngine, SessionKey, Tier};

#[cfg(windows)]
mod video_device;
#[cfg(windows)]
pub use video_device::list_capture_device_infos;

#[cfg(not(windows))]
mod capture_fallback;
#[cfg(not(windows))]
pub use capture_fallback::{
    list_capture_device_infos, list_monitor_infos, list_window_infos, process_id_for_window,
    process_name_for_window, target_info, CaptureError, WindowsCapture,
};
#[cfg(not(windows))]
mod picker_thumbnail_fallback;
#[cfg(not(windows))]
pub use picker_thumbnail_fallback::{
    encode_thumbnail_jpeg, CaptureBatchError, PickerBatchCapture, PickerBatchTimings,
    PickerThumbnail, MAX_THUMB_WIDTH,
};
