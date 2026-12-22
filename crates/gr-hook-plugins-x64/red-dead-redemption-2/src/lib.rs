//! Red Dead Redemption 2 hook plugin (`rdr2_plugin_x64.dll`).
//!
//! RDR2 (RAGE engine) routes on-screen subtitle text through a function with the shape
//! `fn(this, *const u8 utf8_text, filter)`. We locate it by AOB pattern, detour it, read the
//! UTF-8 string, clean it with [`RageTextProcessor`] (strip `~TAG~` codes, drop the speaker
//! prefix, split on `~n~`), de-duplicate, and emit each line; then we always call the
//! original so the game renders normally. A two-arg "dispatch" variant and a hardcoded
//! offset are tried as fallbacks. Patterns/offsets are adapted from the vuxify reference.
//!
//! Detour callbacks are bare `extern "system"` fn pointers with no access to the plugin
//! instance, so the host handle, trampolines, and dedup state live in `static`s set during
//! `install`.

use core::ffi::c_void;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::OnceLock;

use gr_hook_abi::abi_stable::std_types::RResult;
use gr_hook_abi::{GamePlugin, HookError, HostServicesBox};
use gr_hook_plugins_core::{declare_plugin, Dedup, Plugin, PluginHost, RageTextProcessor};

/// `fn(this, *const u8 utf8_text, filter)` — the main subtitle entry. A 4th slot (R9) is
/// captured and forwarded untouched: live captures show R8 stuck at `0x14` for every text
/// style, so if a discriminating "filter" exists it may live in R9 instead.
type SubtitleFn = unsafe extern "system" fn(*mut c_void, *const u8, usize, usize);
/// `fn(this, *const u8 utf8_text)` — the two-arg dispatch variant.
type DispatchFn = unsafe extern "system" fn(*mut c_void, *const u8);

static HOST: OnceLock<PluginHost> = OnceLock::new();
static SUBTITLE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static DISPATCH_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static DEDUP: Dedup = Dedup::new();
// DIAGNOSTIC: counts detour invocations so logs can show whether the hooked function is
// being called at all, and with what filter values. Remove once HOOK detection is confirmed.
static HOOK_CALLS: AtomicUsize = AtomicUsize::new(0);

const MAX_TEXT_LEN: usize = 1024;

/// An AOB signature plus the signed offset from the match to the function start.
struct Pattern {
    name: &'static str,
    sig: &'static str,
    offset: isize,
}

/// Patterns for the 3-arg subtitle function.
const SUBTITLE_PATTERNS: &[Pattern] = &[
    Pattern {
        name: "short-prologue",
        sig: "48 83 EC ?? 45 33 ?? 4C 8B CA 48 85 D2",
        offset: 0,
    },
    Pattern {
        name: "prologue-extended",
        sig: "48 83 EC ?? 45 33 ?? 4C 8B CA 48 85 D2 75 ?? 4C 39 59 20",
        offset: 0,
    },
    Pattern {
        name: "string-compare-setup",
        sig: "48 8B 41 20 EB ?? 48 8D 05 ?? ?? ?? ?? 4D 8B D1 4C 2B D0",
        offset: -28,
    },
    Pattern {
        name: "strcmp-loop",
        sig: "0F B6 10 46 0F B6 04 10 41 2B D0 75 ?? 48 FF C0 45 85 C0 75",
        offset: -47,
    },
];

/// Patterns for the 2-arg dispatch function.
const DISPATCH_PATTERNS: &[Pattern] = &[Pattern {
    name: "type-0b-dispatch",
    sig: "41 B9 0B 00 00 00 4C 63 C3 48 8B D7 48 8B CE 48 8B 00 48 89 44 24 20 E8",
    offset: -61,
}];

/// Last-resort fixed offset from the module base (a known build).
const FALLBACK_OFFSET: usize = 0x3747BC;

/// The third argument does not discriminate subtitles: live captures show every text style
/// — dialogue, UI label keys, HUD strings, dialog prompts — arriving with `filter=0x14`.
/// Gate on the text's shape instead: dialogue is `~TAG~`-formatted prose, while UI noise is
/// either untagged (label keys, HUD strings) or tag-only (stripped to nothing downstream).
/// Deliberately permissive — a missed subtitle is worse than an extra line that the pack
/// fuzzy-match will reject.
fn is_dialogue_text(raw: &str) -> bool {
    raw.contains('~') && raw.contains(char::is_alphabetic)
}

/// Read a bounded, NUL-terminated UTF-8 string the game passed by pointer.
unsafe fn read_text(ptr: *const u8) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0;
    while len < MAX_TEXT_LEN && unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    if len == 0 {
        return None;
    }
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    Some(String::from_utf8_lossy(bytes).into_owned())
}

/// Clean, de-duplicate, and emit the lines from one raw subtitle string.
fn emit_processed(raw: &str) {
    let Some(host) = HOST.get() else {
        return;
    };
    for line in RageTextProcessor::new(raw).process(raw) {
        if DEDUP.accept(&line) {
            host.emit_subtitle(&line, 1.0);
        }
    }
}

unsafe extern "system" fn subtitle_hook(
    this: *mut c_void,
    text: *const u8,
    filter: usize,
    arg4: usize,
) {
    // A panic must never unwind across the FFI boundary back into the game.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // DIAGNOSTIC: surface the first calls (and a periodic heartbeat) with their R8/R9
        // values, to find which register (if any) discriminates dialogue from UI text.
        let n = HOOK_CALLS.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 20 || n.is_multiple_of(500) {
            if let Some(host) = HOST.get() {
                let snippet = unsafe { read_text(text) }
                    .map(|s| s.chars().take(60).collect::<String>())
                    .unwrap_or_else(|| "<null/empty>".to_owned());
                host.info(&format!(
                    "rdr2 subtitle_hook call #{n} filter={filter:#x} arg4={arg4:#x} text={snippet:?}"
                ));
            }
        }
        if let Some(raw) = unsafe { read_text(text) } {
            if is_dialogue_text(&raw) {
                emit_processed(&raw);
            }
        }
    }));
    let trampoline = SUBTITLE_ORIGINAL.load(Ordering::Acquire);
    if trampoline != 0 {
        let original: SubtitleFn = unsafe { core::mem::transmute::<usize, SubtitleFn>(trampoline) };
        unsafe { original(this, text, filter, arg4) };
    }
}

unsafe extern "system" fn dispatch_hook(this: *mut c_void, text: *const u8) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(raw) = unsafe { read_text(text) } {
            if is_dialogue_text(&raw) {
                emit_processed(&raw);
            }
        }
    }));
    let trampoline = DISPATCH_ORIGINAL.load(Ordering::Acquire);
    if trampoline != 0 {
        let original: DispatchFn = unsafe { core::mem::transmute::<usize, DispatchFn>(trampoline) };
        unsafe { original(this, text) };
    }
}

/// Try every candidate match of `pattern`, installing `detour` at the first that the engine
/// accepts. Returns `(trampoline, target)` on success.
fn try_pattern(
    host: &PluginHost,
    module: usize,
    pattern: &Pattern,
    detour: usize,
) -> Option<(usize, usize)> {
    let matches = host.scan_aob_all(module, pattern.sig);
    // An ambiguous pattern is a real risk of hooking the wrong function: the first match
    // the detour engine accepts wins. Log the candidates so ambiguity is visible.
    if matches.len() > 1 {
        let offsets: Vec<String> = matches
            .iter()
            .take(8)
            .map(|m| format!("+{:#x}", m.wrapping_sub(module)))
            .collect();
        host.warn(&format!(
            "rdr2 pattern `{}` is ambiguous: {} candidates [{}{}]",
            pattern.name,
            matches.len(),
            offsets.join(", "),
            if matches.len() > 8 { ", …" } else { "" }
        ));
    }
    for matched in matches {
        let Some(target) = (matched as isize).checked_add(pattern.offset) else {
            continue;
        };
        if target <= 0 {
            continue;
        }
        match host.install_detour(target as usize, detour) {
            Ok(trampoline) => return Some((trampoline, target as usize)),
            Err(e) => host.warn(&format!(
                "rdr2 pattern `{}` @ {:#x} rejected: {e}",
                pattern.name, target
            )),
        }
    }
    None
}

fn install_hooks() -> Result<(), HookError> {
    let host = HOST
        .get()
        .ok_or_else(|| HookError::other("host services not initialized"))?;
    let module = host
        .module_base("RDR2.exe")
        .or_else(|| host.module_base(""))
        .ok_or_else(|| HookError::not_found("RDR2.exe module not loaded"))?;

    for pattern in SUBTITLE_PATTERNS {
        if let Some((trampoline, target)) =
            try_pattern(host, module, pattern, subtitle_hook as *const () as usize)
        {
            SUBTITLE_ORIGINAL.store(trampoline, Ordering::Release);
            host.info(&format!(
                "rdr2 subtitle hook installed via `{}` at RDR2.exe+{:#x}",
                pattern.name,
                target.wrapping_sub(module)
            ));
            return Ok(());
        }
    }

    for pattern in DISPATCH_PATTERNS {
        if let Some((trampoline, target)) =
            try_pattern(host, module, pattern, dispatch_hook as *const () as usize)
        {
            DISPATCH_ORIGINAL.store(trampoline, Ordering::Release);
            host.info(&format!(
                "rdr2 dispatch hook installed via `{}` at RDR2.exe+{:#x}",
                pattern.name,
                target.wrapping_sub(module)
            ));
            return Ok(());
        }
    }

    match host.install_detour(
        module + FALLBACK_OFFSET,
        subtitle_hook as *const () as usize,
    ) {
        Ok(trampoline) => {
            SUBTITLE_ORIGINAL.store(trampoline, Ordering::Release);
            host.info("rdr2 subtitle hook installed via fallback offset");
            Ok(())
        }
        Err(_) => Err(HookError::not_found(
            "no RDR2 subtitle pattern matched (game patched?)",
        )),
    }
}

struct Rdr2Plugin;

impl Plugin for Rdr2Plugin {
    fn new(host: HostServicesBox) -> Result<Self, HookError> {
        // First load in the process wins; later constructions reuse the stored host.
        let _ = HOST.set(PluginHost::new(host));
        Ok(Rdr2Plugin)
    }
}

impl GamePlugin for Rdr2Plugin {
    fn install(&mut self) -> RResult<(), HookError> {
        match install_hooks() {
            Ok(()) => RResult::ROk(()),
            Err(e) => RResult::RErr(e),
        }
    }

    fn uninstall(&mut self) {}
}

declare_plugin!(Rdr2Plugin);

#[cfg(test)]
mod tests {
    use super::*;

    use gr_hook_abi::abi_stable::std_types::RVec;

    use std::sync::{Arc, Mutex};

    use gr_hook_abi::abi_stable::sabi_trait::TD_Opaque;
    use gr_hook_abi::abi_stable::std_types::{ROption, RStr};
    use gr_hook_abi::{HostServices, HostServices_TO, LogLevel};

    /// Mock host where the target module is "not loaded", so `install` should fail cleanly.
    #[derive(Clone, Default)]
    struct MockHost {
        subtitles: Arc<Mutex<Vec<String>>>,
    }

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
        fn emit_subtitle(&self, text: RStr<'_>, _confidence: f32) {
            self.subtitles
                .lock()
                .expect("mock mutex")
                .push(text.as_str().to_owned());
        }
        fn log(&self, _level: LogLevel, _message: RStr<'_>) {}
    }

    #[test]
    fn install_fails_without_module() {
        let host = HostServices_TO::from_value(MockHost::default(), TD_Opaque);
        let mut plugin = Rdr2Plugin::new(host).expect("construct");
        // RDR2.exe is not loaded in the test process, so install reports not-found.
        assert!(matches!(plugin.install(), RResult::RErr(_)));
    }
}
