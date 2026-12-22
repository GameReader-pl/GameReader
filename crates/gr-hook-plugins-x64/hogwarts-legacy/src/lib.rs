//! Hogwarts Legacy hook plugin (`hogwarts_legacy_plugin_x64.dll`).
//!
//! Hogwarts Legacy (UE4 4.27) surfaces subtitles through the
//! `UI_BP_Subtitle_C::BPAddSubtitleEvent` and `Subtitles::BPAddSubtitleEvent` UFunctions.
//! Via [`gr_hook_plugins_core::Unreal4Engine`] we detour `ProcessEvent` once, match those
//! two functions by
//! FName comparison index, read the FString text parameter at parms+`0x50`, strip the
//! `<Name_Text>…</>` speaker prefix, drop sound-effect `(…)`/`[…]` and spell-only
//! `<i>…</i>` lines, de-duplicate, and emit each line; the original `ProcessEvent` is
//! always called so the game renders subtitles normally. Engine discovery scans the game
//! image for GObjects/GNames and the UObject vtable for ProcessEvent — no fixed offsets —
//! so game patches rarely break it. Adapted from the vuxify reference.
//!
//! The detour callback is a bare fn pointer without access to the plugin instance, so
//! the host handle, engine anchors, and dedup state live in `static`s set during
//! `install`.

use core::ffi::c_void;
use std::sync::OnceLock;

use gr_hook_abi::abi_stable::std_types::RResult;
use gr_hook_abi::{GamePlugin, HookError, HostServicesBox};
use gr_hook_plugins_core::{declare_plugin, Dedup, Plugin, PluginHost};

mod offsets;
mod subtitle;

use offsets::{TARGET_UFUNCTIONS, TEXT_OFFSET};

static HOST: OnceLock<PluginHost> = OnceLock::new();
static DEDUP: Dedup = Dedup::new();

/// Engine anchors for the plugin's lifetime; hook state itself lives in plugins-core
/// statics (the runtime never uninstalls detours).
#[cfg(windows)]
static ENGINE: OnceLock<gr_hook_plugins_core::Unreal4Engine> = OnceLock::new();

/// ProcessEvent callback for the matched subtitle UFunctions. Runs on a game thread
/// inside plugins-core's detour, which already catches panics.
#[cfg(windows)]
unsafe extern "C" fn hogwarts_on_match(parms: *mut c_void) {
    let Some(host) = HOST.get() else {
        return;
    };

    let text_base = parms as usize + TEXT_OFFSET;
    let Some(raw) = (unsafe { subtitle::read_fstring(text_base as *const u8) }) else {
        return;
    };
    let Some(cleaned) = subtitle::process_subtitle(&raw) else {
        return;
    };

    if DEDUP.accept(&cleaned) {
        host.emit_subtitle(&cleaned, 1.0);
    }
}

#[cfg(windows)]
fn install_hooks() -> Result<(), HookError> {
    let host = HOST
        .get()
        .ok_or_else(|| HookError::other("host services not initialized"))?;
    let module = host
        .module_base("HogwartsLegacy.exe")
        .or_else(|| host.module_base(""))
        .ok_or_else(|| HookError::not_found("HogwartsLegacy.exe module not loaded"))?;

    let engine =
        gr_hook_plugins_core::Unreal4Engine::initialize(host, module).ok_or_else(|| {
            HookError::not_found("UE4 engine init failed (GObjects/GNames/ProcessEvent not found)")
        })?;

    for &(class_name, func_name) in TARGET_UFUNCTIONS {
        if !engine.install_process_event_hook(host, class_name, func_name, hogwarts_on_match) {
            return Err(HookError::install(format!(
                "ProcessEvent hook for {class_name}::{func_name} failed"
            )));
        }
    }

    let _ = ENGINE.set(engine);
    Ok(())
}

#[cfg(not(windows))]
fn install_hooks() -> Result<(), HookError> {
    Err(HookError::not_found(
        "Hogwarts Legacy hook requires Windows (UE4 ProcessEvent detour)",
    ))
}

struct HogwartsPlugin;

impl Plugin for HogwartsPlugin {
    fn new(host: HostServicesBox) -> Result<Self, HookError> {
        // First load in the process wins; later constructions reuse the stored host.
        let _ = HOST.set(PluginHost::new(host));
        Ok(HogwartsPlugin)
    }
}

impl GamePlugin for HogwartsPlugin {
    fn install(&mut self) -> RResult<(), HookError> {
        match install_hooks() {
            Ok(()) => RResult::ROk(()),
            Err(e) => RResult::RErr(e),
        }
    }

    fn uninstall(&mut self) {}
}

declare_plugin!(HogwartsPlugin);

#[cfg(test)]
mod tests {
    use super::*;

    use gr_hook_abi::abi_stable::std_types::RVec;

    use gr_hook_abi::abi_stable::sabi_trait::TD_Opaque;
    use gr_hook_abi::abi_stable::std_types::{ROption, RStr};
    use gr_hook_abi::{HostServices, HostServices_TO, LogLevel};

    /// Mock host where the target module is "not loaded", so `install` should fail cleanly.
    struct MockHost;

    impl HostServices for MockHost {
        fn install_detour(&self, _target: usize, _detour: usize) -> RResult<usize, HookError> {
            RResult::RErr(HookError::install("mock"))
        }
        fn module_base(&self, _module: RStr<'_>) -> ROption<usize> {
            ROption::RNone
        }
        fn scan_aob(&self, _module_base: usize, _pattern: RStr<'_>) -> ROption<usize> {
            ROption::RNone
        }
        fn scan_aob_all(&self, _module_base: usize, _pattern: RStr<'_>) -> RVec<usize> {
            RVec::new()
        }
        fn read_bytes(&self, _addr: usize, _len: usize) -> RResult<RVec<u8>, HookError> {
            RResult::ROk(RVec::new())
        }
        fn emit_subtitle(&self, _text: RStr<'_>, _confidence: f32) {}
        fn log(&self, _level: LogLevel, _message: RStr<'_>) {}
    }

    #[test]
    fn install_fails_without_module() {
        let host = HostServices_TO::from_value(MockHost, TD_Opaque);
        let mut plugin = HogwartsPlugin::new(host).expect("construct");
        // HogwartsLegacy.exe is not loaded in the test process, so install reports not-found.
        assert!(matches!(plugin.install(), RResult::RErr(_)));
    }
}
