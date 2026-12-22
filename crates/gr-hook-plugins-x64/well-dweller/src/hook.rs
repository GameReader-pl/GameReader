use core::ffi::c_void;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::panic::{catch_unwind, AssertUnwindSafe};

use gr_hook_abi::HookError;

use crate::capture::capture_args;
use crate::plugin::HOST;
use crate::sites::{CallerIndex, CALLERS};

type ScribbleFn = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    *mut c_void,
    i32,
    *const usize,
) -> *mut c_void;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static MODULE_BASE: AtomicUsize = AtomicUsize::new(0);

#[link(name = "kernel32")]
extern "system" {
    fn RtlCaptureStackBackTrace(
        frames_to_skip: u32,
        frames_to_capture: u32,
        back_trace: *mut *mut c_void,
        back_trace_hash: *mut u32,
    ) -> u16;
}

fn direct_game_caller(module_base: usize) -> Option<u32> {
    let callers = CALLERS.get()?;
    let mut frames = [core::ptr::null_mut(); 8];
    // SAFETY: `frames` has room for all eight requested pointers and the hash is optional.
    let count = unsafe {
        RtlCaptureStackBackTrace(
            0,
            frames.len() as u32,
            frames.as_mut_ptr(),
            core::ptr::null_mut(),
        )
    };
    frames[..count as usize].iter().find_map(|&address| {
        let rva = (address as usize)
            .checked_sub(module_base)
            .and_then(|offset| u32::try_from(offset).ok())?;
        callers.has_function(rva).then_some(rva)
    })
}

unsafe extern "system" fn scribble_hook(
    self_instance: *mut c_void,
    result: *mut c_void,
    other: *mut c_void,
    count: i32,
    raw_args: *const usize,
) -> *mut c_void {
    // Game callbacks must never unwind across the detour boundary.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(caller) = direct_game_caller(MODULE_BASE.load(Ordering::Acquire)) {
            capture_args(count, raw_args as usize, caller);
        }
    }));

    let trampoline = loop {
        let value = ORIGINAL.load(Ordering::Acquire);
        if value != 0 {
            break value;
        }
        std::hint::spin_loop();
    };
    // SAFETY: The detour engine returned a trampoline for the same five-argument
    // Scribble entry. Its pointer result is forwarded unchanged to the game.
    let original: ScribbleFn = unsafe { core::mem::transmute(trampoline) };
    unsafe { original(self_instance, result, other, count, raw_args) }
}

pub(super) fn install() -> Result<(), HookError> {
    let host = HOST
        .get()
        .ok_or_else(|| HookError::other("host services not initialized"))?;
    let module = host
        .module_base("WellDweller.exe")
        .ok_or_else(|| HookError::not_found("WellDweller.exe module not loaded"))?;
    let callers = CallerIndex::load(host, module)?;
    let start = callers.scribble_start(host).ok_or_else(|| {
        HookError::not_found("Well Dweller Scribble function name missing or ambiguous")
    })?;
    let _ = CALLERS.set(callers);

    MODULE_BASE.store(module, Ordering::Release);
    let trampoline =
        host.install_detour(module + start as usize, scribble_hook as *const () as usize)?;
    ORIGINAL.store(trampoline, Ordering::Release);
    host.info(&format!(
        "Well Dweller Scribble entry hooked at WellDweller.exe+{start:#x}"
    ));
    Ok(())
}
