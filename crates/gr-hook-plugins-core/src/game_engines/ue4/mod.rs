//! UE4 engine adapter: GObjects/GNames discovery plus a shared `ProcessEvent` detour
//! with per-call UFunction matching. Ported from the vuxify reference
//! (`vuxhook-dll-core`'s `engines/unreal4`); the detour is installed through the host's
//! detour service instead of an in-plugin engine, and matchers live in statics because
//! detour callbacks are bare `extern "system"` fn pointers with no instance access.
//!
//! For games whose subtitles never reach a UFunction parameter, the module also offers the
//! pieces a native-function hook needs: reflection lookups that turn a class or UFUNCTION
//! name into code addresses ([`Unreal4Engine::native_function`],
//! [`Unreal4Engine::class_constructor`]), signature- and RVA-pinned sites
//! ([`SignatureSite`], [`PinnedSite`]), and fault-safe readers for [`read_fstring`],
//! [`read_ftext`] and a Blueprint frame's local variables ([`read_local_fstring`]).

mod constants;
mod frame;
mod fstring;
mod ftext;
mod gnames;
mod gobjects;
mod host_mem;
mod mem;
mod process_event;
mod reflection;
mod site;

pub use frame::{read_local_fstring, FFRAME_LOCALS};
pub use fstring::{read_fstring, FSTRING_DATA, FSTRING_NUM, FSTRING_SIZE, MAX_FSTRING_CHARS};
pub use ftext::{ftext_candidates, is_plausible_text, read_ftext};
pub use reflection::constructor_body;
pub use site::{PinnedSite, SignatureSite};

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::RwLock;

use crate::PluginHost;

use constants::{
    TUOBJECTARRAY_NumElements, TUOBJECTARRAY_Objects, UOBJECT_NamePrivate, UOBJECT_OuterPrivate,
    VALID_PTR_MIN,
};
use gnames::resolve_fname;
use gobjects::read_object_array_entry;

/// Callback invoked when a matching ProcessEvent call is intercepted. Receives the raw
/// parms pointer of the UFunction call.
pub type OnMatchCallback = unsafe extern "C" fn(parms: *mut c_void);

type ProcessEventFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void);

/// Trampoline to the original ProcessEvent, set once the detour is installed.
static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);

/// Registered UFunction matchers, iterated on every ProcessEvent call.
static HOOK_STATE: RwLock<Vec<Matcher>> = RwLock::new(Vec::new());

/// Anchors from the first successful discovery, keyed by module base.
///
/// Discovery scans the whole game image and costs ~10s on a large title. The runtime's install
/// ladder retries when a *hook* fails, and re-running discovery on each attempt stretched a
/// nominally ~26s ladder past 90s while hammering a still-booting game. The anchors cannot move
/// once the image is mapped, so the scan is worth doing exactly once.
static DISCOVERED: RwLock<Option<(usize, Unreal4Engine)>> = RwLock::new(None);

struct Matcher {
    gnames_addr: usize,
    target_class_name: &'static str,
    target_func_name: &'static str,
    /// Cached function-name comparison index (`-1` = not resolved yet → lazy match).
    cached_func_ci: AtomicI32,
    /// Cached outer-class-name comparison index (`-1` = not resolved yet).
    cached_class_ci: AtomicI32,
    on_match: OnMatchCallback,
}

unsafe extern "system" fn process_event_detour(
    context: *mut c_void,
    function: *mut c_void,
    parms: *mut c_void,
) {
    // A panic must never unwind across the FFI boundary back into the game; the original
    // is still called so the game keeps running.
    let result = catch_unwind(AssertUnwindSafe(|| {
        let trampoline_ptr = TRAMPOLINE.load(Ordering::Acquire);
        let trampoline: Option<ProcessEventFn> = if trampoline_ptr != 0 {
            Some(unsafe { std::mem::transmute::<usize, ProcessEventFn>(trampoline_ptr) })
        } else {
            None
        };

        let state_guard = match HOOK_STATE.read() {
            Ok(g) => g,
            Err(_) => {
                if let Some(orig) = trampoline {
                    unsafe { orig(context, function, parms) };
                }
                return;
            }
        };
        if state_guard.is_empty() {
            if let Some(orig) = trampoline {
                unsafe { orig(context, function, parms) };
            }
            return;
        }

        // SAFETY: every game-memory read below is address- and readability-guarded; the
        // matchers' `on_match` callbacks are the consuming plugin's own.
        unsafe {
            let func_ci = match read_u32_at(function as usize, UOBJECT_NamePrivate) {
                Some(v) => v as i32,
                None => {
                    if let Some(orig) = trampoline {
                        orig(context, function, parms);
                    }
                    return;
                }
            };

            for state in state_guard.iter() {
                let cached_func_ci = state.cached_func_ci.load(Ordering::Acquire);

                if cached_func_ci != -1 {
                    if func_ci == cached_func_ci {
                        let class_ci = read_outer_comparison_index(function as usize);
                        if class_ci == Some(state.cached_class_ci.load(Ordering::Acquire)) {
                            (state.on_match)(parms);
                        }
                    }
                    continue;
                }

                let func_name = resolve_fname(func_ci as u32, state.gnames_addr);
                if func_name.as_deref() != Some(state.target_func_name) {
                    continue;
                }

                let class_ci = match read_outer_comparison_index(function as usize) {
                    Some(v) => v,
                    None => continue,
                };

                let class_name = resolve_fname(class_ci as u32, state.gnames_addr);
                if class_name.as_deref() != Some(state.target_class_name) {
                    continue;
                }

                state.cached_func_ci.store(func_ci, Ordering::Release);
                state.cached_class_ci.store(class_ci, Ordering::Release);

                (state.on_match)(parms);
            }
        }

        if let Some(orig) = trampoline {
            unsafe { orig(context, function, parms) };
        }
    }));

    if result.is_err() {
        let trampoline_ptr = TRAMPOLINE.load(Ordering::Acquire);
        if trampoline_ptr != 0 {
            let orig: ProcessEventFn = unsafe { std::mem::transmute(trampoline_ptr) };
            unsafe { orig(context, function, parms) };
        }
    }
}

/// Read a `u32` at `base + offset`, guarded by address plausibility and readability.
unsafe fn read_u32_at(base: usize, offset: usize) -> Option<u32> {
    unsafe {
        let addr = base.wrapping_add(offset);
        if addr < VALID_PTR_MIN {
            return None;
        }
        if !mem::is_safely_readable_n(addr, std::mem::size_of::<u32>()) {
            return None;
        }
        Some(std::ptr::read_volatile(addr as *const u32))
    }
}

/// Comparison index of `function`'s Outer — the owning class's FName index.
unsafe fn read_outer_comparison_index(function: usize) -> Option<i32> {
    unsafe {
        let outer_addr = function.wrapping_add(UOBJECT_OuterPrivate);
        if outer_addr < VALID_PTR_MIN
            || !mem::is_safely_readable_n(outer_addr, std::mem::size_of::<usize>())
        {
            return None;
        }
        let outer_ptr = std::ptr::read_volatile(outer_addr as *const usize);
        if outer_ptr < VALID_PTR_MIN {
            return None;
        }
        let ci_addr = outer_ptr.wrapping_add(UOBJECT_NamePrivate);
        if ci_addr < VALID_PTR_MIN
            || !mem::is_safely_readable_n(ci_addr, std::mem::size_of::<i32>())
        {
            return None;
        }
        Some(std::ptr::read_volatile(ci_addr as *const i32))
    }
}

/// Walk GObjects for the UFunction `target_class_name::target_func_name`; used to
/// pre-warm a matcher's comparison-index cache so the detour's hot path never resolves
/// FNames.
unsafe fn find_ufunction(
    gobjects_addr: usize,
    target_class_name: &str,
    target_func_name: &str,
    gnames_addr: usize,
) -> Option<usize> {
    unsafe {
        let objects_ptr = read_ptr_guarded(gobjects_addr, TUOBJECTARRAY_Objects)?;
        let num_elements = read_u32_at(gobjects_addr, TUOBJECTARRAY_NumElements)? as i32;
        if num_elements <= 0 || num_elements > 0x400000 {
            return None;
        }

        let max_iterations = num_elements.min(10000);
        for index in 0..max_iterations {
            let Some(obj_ptr) = read_object_array_entry(objects_ptr, index) else {
                continue;
            };

            let Some(obj_ci) = read_u32_at(obj_ptr, UOBJECT_NamePrivate) else {
                continue;
            };

            if resolve_fname(obj_ci, gnames_addr).as_deref() != Some(target_func_name) {
                continue;
            }

            if let Some(ci) = read_outer_comparison_index(obj_ptr) {
                if resolve_fname(ci as u32, gnames_addr).as_deref() == Some(target_class_name) {
                    return Some(obj_ptr);
                }
            }
        }

        None
    }
}

/// Read a pointer at `gobjects_addr + offset`. The GObjects header was fully validated
/// during the discovery scan, so only address plausibility is re-checked.
unsafe fn read_ptr_guarded(base: usize, offset: usize) -> Option<usize> {
    mem::read_ptr(base.wrapping_add(offset))
}

/// A discovered UE4 engine instance: the three anchor addresses the ProcessEvent hook
/// needs. Cheap to drop — all live hook state lives in this module's statics, which is
/// deliberate: the runtime never uninstalls a plugin's detours.
#[derive(Debug, Clone, Copy)]
pub struct Unreal4Engine {
    gobjects_addr: usize,
    gnames_addr: usize,
    process_event_addr: usize,
    /// `sizeof(UStruct)`: where `UFunction::FunctionFlags` and `UClass::ClassConstructor`
    /// start in this build.
    struct_size: usize,
    /// The game image, which every native code pointer read by reflection must lie in.
    module: mem::ModuleRange,
}

/// Anchors already discovered for `module_base`, if discovery has succeeded once.
fn cached_anchors(module_base: usize) -> Option<Unreal4Engine> {
    match *DISCOVERED.read().unwrap_or_else(|e| e.into_inner()) {
        Some((base, engine)) if base == module_base => Some(engine),
        _ => None,
    }
}

impl Unreal4Engine {
    /// Locate GObjects, GNames, and ProcessEvent in the PE image at `module_base`.
    ///
    /// Returns `None` (with a host log naming the failing stage) when an anchor cannot
    /// be found — e.g. before the engine finished booting, which is what the runtime's
    /// install retry ladder exists for.
    pub fn initialize(host: &PluginHost, module_base: usize) -> Option<Self> {
        if let Some(cached) = cached_anchors(module_base) {
            host.info("UE4: reusing engine anchors from the first scan");
            return Some(cached);
        }

        let gobjects = gobjects::find_gobjects(host, module_base)?;
        host.info(&format!("UE4: GObjects at {gobjects:#x}"));

        let gnames = gnames::find_gnames(module_base)?;
        host.info(&format!("UE4: GNames at {gnames:#x}"));

        // SAFETY: `gnames` was just validated as an FNameEntryAllocator by the scan.
        match unsafe { gnames::resolve_fname(0, gnames) } {
            Some(name) if name == "None" => {}
            _ => {
                host.warn("UE4: FName[0] is not \"None\" — GNames candidate rejected");
                return None;
            }
        }

        // SAFETY: `gobjects` was validated by the discovery scan; the vtable walk below
        // only makes guarded reads.
        let (pe_addr, struct_size) = unsafe { process_event::find_process_event(gobjects) }?;
        host.info(&format!(
            "UE4: ProcessEvent at {pe_addr:#x} (UFunction flags at +{struct_size:#x})"
        ));
        let module = mem::module_range(module_base)?;

        let engine = Self {
            gobjects_addr: gobjects,
            gnames_addr: gnames,
            process_event_addr: pe_addr,
            struct_size,
            module,
        };
        *DISCOVERED.write().unwrap_or_else(|e| e.into_inner()) = Some((module_base, engine));
        Some(engine)
    }

    /// Register a ProcessEvent matcher for `target_class_name::target_func_name`.
    ///
    /// The first registered matcher also installs the shared ProcessEvent detour through
    /// the host; later matchers reuse it. Returns `false` when the detour could not be
    /// installed (the matcher is rolled back so a retry starts clean).
    pub fn install_process_event_hook(
        &self,
        host: &PluginHost,
        target_class_name: &'static str,
        target_func_name: &'static str,
        on_match: OnMatchCallback,
    ) -> bool {
        // SAFETY: the engine anchors were validated by `initialize`; the walk below only
        // reads guarded memory.
        let (func_ci, class_ci) = unsafe {
            find_ufunction(
                self.gobjects_addr,
                target_class_name,
                target_func_name,
                self.gnames_addr,
            )
            .map(|ufunc| {
                let fc = read_u32_at(ufunc, UOBJECT_NamePrivate).unwrap_or(0) as i32;
                let cc = read_outer_comparison_index(ufunc).unwrap_or(-1);
                (fc, cc)
            })
            .unwrap_or((-1, -1))
        };

        if func_ci != -1 {
            host.info(&format!(
                "UE4: pre-cached {target_class_name}::{target_func_name} (func_ci={func_ci}, \
                 class_ci={class_ci})"
            ));
        } else {
            host.info(&format!(
                "UE4: {target_class_name}::{target_func_name} not found at startup — lazy \
                 match active"
            ));
        }

        let matcher = Matcher {
            gnames_addr: self.gnames_addr,
            target_class_name,
            target_func_name,
            cached_func_ci: AtomicI32::new(func_ci),
            cached_class_ci: AtomicI32::new(class_ci),
            on_match,
        };

        {
            let mut states = HOOK_STATE.write().unwrap_or_else(|e| e.into_inner());
            states.push(matcher);
        }

        if TRAMPOLINE.load(Ordering::Acquire) != 0 {
            host.info(&format!(
                "UE4: registered additional ProcessEvent matcher for \
                 {target_class_name}::{target_func_name}"
            ));
            return true;
        }

        match host.install_detour(
            self.process_event_addr,
            process_event_detour as *const () as usize,
        ) {
            Ok(trampoline) => {
                TRAMPOLINE.store(trampoline, Ordering::Release);
                host.info(&format!(
                    "UE4: ProcessEvent hook installed for {target_class_name}::{target_func_name}"
                ));
                true
            }
            Err(e) => {
                let mut states = HOOK_STATE.write().unwrap_or_else(|e| e.into_inner());
                states.pop();
                host.warn(&format!("UE4: ProcessEvent detour install failed: {e}"));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;
