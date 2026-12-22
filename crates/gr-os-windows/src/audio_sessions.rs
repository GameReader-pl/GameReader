//! WASAPI render-session enumeration, shared by live ducking and crash recovery.
//!
//! Everything here is best-effort by design: this list routinely contains expired and
//! half-torn-down sessions, so a single unreadable entry must never abort a pass.

#![allow(unsafe_code)]

mod com_apartment;

use com_apartment::ComApartment;
use windows::core::Interface;
use windows::Win32::Media::Audio::{
    eConsole, eRender, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionEnumerator,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

/// One render audio session, resolved far enough to decide and act on it.
///
/// Only the two cheap discriminators — pid and expiry — are read eagerly. The
/// identifier strings are callee-allocated wide strings (a device GUID plus two full
/// paths, routinely 200+ characters) and both callers reject most sessions on pid
/// alone, so they are read on demand instead of for every entry in the enumerator.
pub(crate) struct SessionView {
    pub(crate) pid: u32,
    pub(crate) expired: bool,
    control: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
}

impl SessionView {
    /// `GetSessionInstanceIdentifier` — unique per session *instance*. Pids are recycled
    /// by Windows, so keying saved levels by pid can restore one app's volume onto an
    /// unrelated process that later inherited its pid. This is the in-memory key.
    ///
    /// `None` when the identifier is unreadable or empty; an empty one would alias
    /// unrelated sessions together if it were used as a map key.
    pub(crate) fn instance_id(&self) -> Option<String> {
        // SAFETY: `control` is a live COM interface for this session; `co_string` takes
        // ownership of the returned buffer and frees it on every path.
        co_string(unsafe { self.control.GetSessionInstanceIdentifier() })
    }

    /// `GetSessionIdentifier` — stable across launches of the same application. The
    /// instance id is not, so this is the key that survives to the crash-recovery
    /// journal: after a crash the other app may well have restarted, and Windows will
    /// have restored our ducked level from its persisted volume store.
    pub(crate) fn session_id(&self) -> Option<String> {
        // SAFETY: as `instance_id`.
        co_string(unsafe { self.control.GetSessionIdentifier() })
    }

    /// This session's current master volume in `0.0..=1.0`.
    pub(crate) fn master_volume(&self) -> windows::core::Result<f32> {
        // SAFETY: `volume` is a live COM interface for this session.
        unsafe { self.volume.GetMasterVolume() }
    }

    /// Writes this session's master volume. The null event context means "no originating
    /// control", so every listener — including the Windows mixer — sees the change.
    pub(crate) fn set_master_volume(&self, level: f32) -> windows::core::Result<()> {
        // SAFETY: `volume` is a live COM interface for this session.
        unsafe { self.volume.SetMasterVolume(level, std::ptr::null()) }
    }
}

fn device_enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    // SAFETY: both visitors keep COM initialized for the entire sweep.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// Visits sessions on the default render endpoint used for ducking.
pub(crate) fn visit_default_sessions<F>(visit: &mut F) -> windows::core::Result<()>
where
    F: FnMut(&SessionView) -> windows::core::Result<()>,
{
    let _apartment = ComApartment::enter()?;
    let enumerator = device_enumerator()?;
    // SAFETY: checked wrapper on a live enumerator.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }?;
    visit_sessions(&device, visit)
}

/// Every active render endpoint. Restoring sweeps all of them so a session that moved
/// device — or an endpoint that stopped being the default — is still put back.
fn active_render_endpoints() -> windows::core::Result<Vec<IMMDevice>> {
    let enumerator = device_enumerator()?;
    // SAFETY: checked wrappers; `Item` is only called for indices below `GetCount`.
    unsafe {
        let collection = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let count = collection.GetCount()?;
        let mut devices = Vec::with_capacity(count as usize);
        for index in 0..count {
            match collection.Item(index) {
                Ok(device) => devices.push(device),
                Err(e) => tracing::debug!(index, error = %e, "skipping audio endpoint"),
            }
        }
        Ok(devices)
    }
}

/// Visits every render session on `device`.
///
/// Per-session failures are logged and skipped rather than propagated: expired and
/// half-torn-down sessions are a normal part of this list, and one of them must never
/// abort the pass and leave every session after it in the enumerator untouched. Only a
/// failure to reach the device's session list is returned.
fn visit_sessions<F>(device: &IMMDevice, visit: &mut F) -> windows::core::Result<()>
where
    F: FnMut(&SessionView) -> windows::core::Result<()>,
{
    // SAFETY: the standard WASAPI session-enumeration sequence. Every interface is
    // obtained through a checked call and used only while it is alive.
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let sessions: IAudioSessionEnumerator = manager.GetSessionEnumerator()?;
        let count = sessions.GetCount()?;
        for index in 0..count {
            let Some(view) = session_view(&sessions, index) else {
                continue;
            };
            if let Err(e) = visit(&view) {
                tracing::debug!(pid = view.pid, error = %e, "skipping audio session");
            }
        }
    }
    Ok(())
}

/// Runs `visit` against every session on every active render endpoint.
///
/// Returns `false` if any endpoint could not be walked — callers that owe work use that
/// to decide whether it is safe to consider the sweep finished.
pub(crate) fn visit_all_sessions<F>(visit: &mut F) -> windows::core::Result<bool>
where
    F: FnMut(&SessionView) -> windows::core::Result<()>,
{
    let _apartment = ComApartment::enter()?;
    let mut complete = true;
    for device in &active_render_endpoints()? {
        if let Err(e) = visit_sessions(device, visit) {
            tracing::warn!(error = %e, "could not walk an audio endpoint");
            complete = false;
        }
    }
    Ok(complete)
}

/// Resolves one enumerator entry, or `None` if any part of it is unreadable.
///
/// # Safety
///
/// `sessions` must be a live enumerator and `index` below its `GetCount`.
unsafe fn session_view(sessions: &IAudioSessionEnumerator, index: i32) -> Option<SessionView> {
    let read = || -> windows::core::Result<SessionView> {
        let control = sessions.GetSession(index)?;
        let control2: IAudioSessionControl2 = control.cast()?;
        let expired = control.GetState()? == AudioSessionStateExpired;
        let pid = control2.GetProcessId()?;
        let volume: ISimpleAudioVolume = control.cast()?;
        Ok(SessionView {
            pid,
            expired,
            control: control2,
            volume,
        })
    };
    match read() {
        Ok(view) => Some(view),
        Err(e) => {
            tracing::debug!(index, error = %e, "skipping unreadable audio session");
            None
        }
    }
}

/// Takes ownership of a COM-allocated wide string, returning it as an owned `String`.
///
/// `None` for an unreadable or empty result — an empty identifier would alias unrelated
/// sessions together if it were used as a map key.
fn co_string(raw: windows::core::Result<windows::core::PWSTR>) -> Option<String> {
    let raw = raw.ok()?;
    // SAFETY: `raw` is a NUL-terminated buffer allocated by the callee, valid until we
    // free it. It is freed on every path, including when the conversion fails.
    unsafe {
        let text = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        text.filter(|text| !text.is_empty())
    }
}

#[cfg(test)]
mod tests;
