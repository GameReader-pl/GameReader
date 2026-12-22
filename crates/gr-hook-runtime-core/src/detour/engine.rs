//! Installing and removing an inline detour.
//!
//! The patch itself is deliberately minimal — five bytes, one `E9 rel32` jump, exactly what
//! every inline hooking library writes. Everything careful happens around it: the stolen
//! instructions are re-emitted elsewhere, every other thread is stopped, and any thread caught
//! standing inside the bytes about to change is moved to the equivalent spot in the trampoline
//! before the write lands.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::{GetThreadContext, SetThreadContext, CONTEXT};
use windows_sys::Win32::System::Memory::{VirtualQuery, MEMORY_BASIC_INFORMATION};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessMitigationPolicy, OpenThread, ResumeThread, SuspendThread,
    THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME,
};

#[cfg(target_arch = "x86_64")]
use super::alloc::alloc_nearby;
use super::alloc::{alloc_trampoline, Trampoline};
#[cfg(target_arch = "x86_64")]
use super::cave::{claim_relay_cave, RelayCave};
use super::disasm::{relocate, stolen_len};
use super::mem::write_memory;
use super::threads::other_process_threads;

/// Bytes overwritten at the hook site: `E9` plus a 32-bit displacement.
const PATCH_LEN: usize = 5;

/// Room for the re-encoded stolen instructions plus the jump back. Generous because re-encoding
/// can widen a relative branch into an absolute one; [`relocate`] enforces the bound.
const TRAMPOLINE_SIZE: usize = 256;

/// How far up the stack to look for return addresses pointing into the patched range.
const STACK_SCAN_DEPTH: usize = 512;

// CONTEXT_AMD64/CONTEXT_i386 | CONTROL | INTEGER | SEGMENTS. Stable Win32 values that
// windows-sys does not expose as constants.
#[cfg(target_arch = "x86")]
const CONTEXT_QUERY_FLAGS: u32 = 0x0001_0007;
#[cfg(target_arch = "x86_64")]
const CONTEXT_QUERY_FLAGS: u32 = 0x0010_0007;

/// `ProcessDynamicCodePolicy` from `PROCESS_MITIGATION_POLICY`. Spelled out rather than imported
/// so the probe below does not depend on windows-sys naming for a diagnostic-only path.
const PROCESS_DYNAMIC_CODE_POLICY: i32 = 2;

/// Whether this process forbids new executable memory (Arbitrary Code Guard).
///
/// Worth reporting on an allocation failure: when it is on, *no* search window is big enough,
/// because every `PAGE_EXECUTE_*` allocation fails regardless of where it is attempted.
fn dynamic_code_blocked() -> Option<bool> {
    let mut flags: u32 = 0;
    let ok = unsafe {
        GetProcessMitigationPolicy(
            GetCurrentProcess(),
            PROCESS_DYNAMIC_CODE_POLICY,
            &mut flags as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>(),
        )
    };
    if ok == 0 {
        return None;
    }
    // Bit 0 is ProhibitDynamicCode.
    Some((flags & 1) != 0)
}

fn describe_dynamic_code_policy() -> &'static str {
    match dynamic_code_blocked() {
        Some(true) => {
            "; ProhibitDynamicCode is ENABLED for this process, so no executable \
                       allocation can succeed anywhere"
        }
        Some(false) => "; ProhibitDynamicCode is off",
        None => "; ProhibitDynamicCode could not be queried",
    }
}

/// Displacement for a 5-byte relative jump at `source` reaching `destination`.
fn rel32_offset(source: usize, destination: usize) -> Option<i32> {
    let distance = (destination as i64) - (source as i64) - (PATCH_LEN as i64);
    i32::try_from(distance).ok()
}

/// Where each stolen instruction moved to, used to rescue threads stopped mid-patch.
struct RedirectMap {
    target_start: usize,
    trampoline_start: usize,
    old_offsets: Vec<u32>,
    new_offsets: Vec<u32>,
    stolen_len: usize,
}

/// A live inline hook. Dropping it restores the original bytes and frees the trampoline, so it
/// must outlive the patch.
pub(crate) struct InstalledHook {
    target: *mut u8,
    orig_bytes: Vec<u8>,
    _trampoline: Trampoline,
    /// Kept alive only when the detour was too far for a direct rel32 jump.
    _relay: Relay,
}

/// Where the hook site's 5-byte jump actually lands.
///
/// The payloads are never read — they are held purely so their `Drop` runs when the hook is
/// removed, freeing the relay page or handing the borrowed module padding back.
#[allow(dead_code)]
enum Relay {
    /// The detour was already within rel32 reach; no relay needed.
    None,
    /// A page we allocated near the target.
    Page(Trampoline),
    /// Borrowed alignment padding inside the target's own module, used when the address space
    /// around it has no free region at all.
    #[cfg(target_arch = "x86_64")]
    Cave(RelayCave),
}

// The pointers describe process-global code; the hook is only ever mutated under the engine's
// lock, and the memory it refers to outlives any thread.
unsafe impl Send for InstalledHook {}
unsafe impl Sync for InstalledHook {}

impl std::fmt::Debug for InstalledHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InstalledHook")
            .field("target", &self.target)
            .field("stolen", &self.orig_bytes.len())
            .finish()
    }
}

impl InstalledHook {
    /// Redirect `target` to `detour`, returning the hook and the trampoline that still calls the
    /// original function.
    ///
    /// # Safety
    /// `target` and `detour` must be valid, non-null, executable addresses in this process, and
    /// `target` must begin a function whose first instructions are safe to relocate.
    pub unsafe fn install(target: *mut u8, detour: *const u8) -> Result<(Self, *mut u8), String> {
        if target.is_null() || detour.is_null() {
            return Err("null target or detour".to_owned());
        }

        let stolen = unsafe { stolen_len(target, PATCH_LEN) }?;

        let trampoline = alloc_trampoline(target as usize, TRAMPOLINE_SIZE).ok_or_else(|| {
            format!(
                "could not allocate a {TRAMPOLINE_SIZE}-byte trampoline{}",
                describe_dynamic_code_policy()
            )
        })?;

        let mapping = unsafe { relocate(target, trampoline.ptr(), trampoline.size(), stolen) }?;
        if !trampoline.make_rx() {
            return Err("could not mark the trampoline executable".to_owned());
        }

        // Only the thing the 5-byte jump points at has to be within rel32 reach; the detour
        // itself lives in the plugin DLL, which is almost never that close.
        let (patch_dest, relay) = resolve_patch_target(target, detour)?;
        let displacement = rel32_offset(target as usize, patch_dest as usize)
            .ok_or_else(|| "hook target is out of rel32 range".to_owned())?;

        // NOP-pad so no partial instruction is left behind in the stolen range.
        let mut patch = vec![0x90u8; stolen];
        patch[0] = 0xE9;
        patch[1..PATCH_LEN].copy_from_slice(&displacement.to_le_bytes());

        let trampoline_ptr = trampoline.ptr();
        let map = RedirectMap {
            target_start: target as usize,
            trampoline_start: trampoline_ptr as usize,
            old_offsets: mapping.old_instruction_offsets,
            new_offsets: mapping.new_instruction_offsets,
            stolen_len: stolen,
        };

        let written = with_threads_suspended(|handles| {
            for &handle in handles {
                unsafe { redirect_thread(handle, &map) };
            }
            unsafe { write_memory(target, patch.as_ptr(), stolen) }
        });

        let Some(orig_bytes) = written else {
            // Threads may already have been moved into the trampoline before the write failed,
            // and they are running again by now. Releasing those pages would pull the ground
            // out from under them — leak instead. A wasted page beats a crash on a path that
            // has already failed.
            std::mem::forget(trampoline);
            std::mem::forget(relay);
            return Err("could not make the hook site writable".to_owned());
        };

        Ok((
            InstalledHook {
                target,
                orig_bytes,
                _trampoline: trampoline,
                _relay: relay,
            },
            trampoline_ptr,
        ))
    }
}

impl Drop for InstalledHook {
    fn drop(&mut self) {
        let target = self.target;
        let orig = std::mem::take(&mut self.orig_bytes);
        // Same suspension discipline as install: a thread executing the patched bytes while
        // they are half-restored would run garbage.
        with_threads_suspended(|_| unsafe { write_memory(target, orig.as_ptr(), orig.len()) });
    }
}

/// Decide what the 5-byte jump should point at, allocating a near relay if the detour is too far.
fn resolve_patch_target(target: *mut u8, detour: *const u8) -> Result<(*const u8, Relay), String> {
    if rel32_offset(target as usize, detour as usize).is_some() {
        return Ok((detour, Relay::None));
    }

    #[cfg(target_arch = "x86_64")]
    {
        use super::disasm::{write_abs_jump, ABS_JUMP_LEN};

        // First choice: a page of our own near the target.
        let report = match alloc_nearby(target as usize, ABS_JUMP_LEN) {
            Ok(relay) => {
                unsafe { write_abs_jump(relay.ptr(), detour as u64) };
                if !relay.make_rx() {
                    return Err("could not mark the detour relay executable".to_owned());
                }
                return Ok((relay.ptr() as *const u8, Relay::Page(relay)));
            }
            Err(report) => report,
        };

        // Fall back to padding inside the game's own image. Large titles can reserve the entire
        // ±2GB window, leaving nothing to allocate — but the module being hooked is in range by
        // construction, and its section padding is executable and unused.
        let mut stub = [0u8; ABS_JUMP_LEN];
        unsafe { write_abs_jump(stub.as_mut_ptr(), detour as u64) };
        if let Some(cave) = claim_relay_cave(target as usize, &stub, |addr| {
            rel32_offset(target as usize, addr).is_some()
        }) {
            return Ok((cave.ptr() as *const u8, Relay::Cave(cave)));
        }

        Err(format!(
            "no relay within rel32 reach of {:#x}: no free page ({report}{}) and no usable              padding in the target's module",
            target as usize,
            describe_dynamic_code_policy()
        ))
    }

    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = target;
        Err("detour is out of rel32 range".to_owned())
    }
}

/// Run `f` with every other thread in the process suspended.
fn with_threads_suspended<T>(f: impl FnOnce(&[HANDLE]) -> T) -> T {
    let access =
        THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_QUERY_INFORMATION;
    let mut handles: Vec<HANDLE> = Vec::new();

    for tid in other_process_threads() {
        unsafe {
            let handle = OpenThread(access, 0, tid);
            if handle.is_null() {
                continue;
            }
            if SuspendThread(handle) == u32::MAX {
                CloseHandle(handle);
                continue;
            }
            handles.push(handle);
        }
    }

    let result = f(&handles);

    for handle in handles {
        unsafe {
            ResumeThread(handle);
            CloseHandle(handle);
        }
    }

    result
}

/// Move a suspended thread out of the bytes that are about to change.
///
/// Covers both a thread stopped *inside* the stolen range and one that will *return* into it.
unsafe fn redirect_thread(handle: HANDLE, map: &RedirectMap) {
    #[repr(align(16))]
    struct AlignedContext(CONTEXT);

    unsafe {
        let mut wrapper: AlignedContext = std::mem::zeroed();
        let context = &mut wrapper.0;
        context.ContextFlags = CONTEXT_QUERY_FLAGS;

        if GetThreadContext(handle, context) == 0 {
            return;
        }

        #[cfg(target_arch = "x86_64")]
        let (ip, sp) = (context.Rip as usize, context.Rsp as usize);
        #[cfg(target_arch = "x86")]
        let (ip, sp) = (context.Eip as usize, context.Esp as usize);

        let target_end = map.target_start + map.stolen_len;

        if ip >= map.target_start && ip < target_end {
            if let Some(new_ip) = map_offset(map, ip) {
                #[cfg(target_arch = "x86_64")]
                {
                    context.Rip = new_ip as u64;
                }
                #[cfg(target_arch = "x86")]
                {
                    context.Eip = new_ip as u32;
                }
                SetThreadContext(handle, context);
            }
        }

        // Bound the scan by the thread's own stack region so a short stack is never walked off.
        let mut mbi: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        if VirtualQuery(
            sp as *const _,
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        ) == 0
        {
            return;
        }
        let stack_top = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize);

        for slot in 0..STACK_SCAN_DEPTH {
            let slot_addr = sp + slot * std::mem::size_of::<usize>();
            if slot_addr + std::mem::size_of::<usize>() > stack_top {
                break;
            }
            let mut value: usize = 0;
            std::ptr::copy_nonoverlapping(slot_addr as *const usize, &mut value, 1);
            if value >= map.target_start && value < target_end {
                if let Some(new_value) = map_offset(map, value) {
                    std::ptr::copy_nonoverlapping(&new_value, slot_addr as *mut usize, 1);
                }
            }
        }
    }
}

/// Translate an address inside the stolen range to the matching trampoline address.
fn map_offset(map: &RedirectMap, addr: usize) -> Option<usize> {
    let old_rel = u32::try_from(addr.checked_sub(map.target_start)?).ok()?;
    let index = map.old_offsets.iter().position(|&o| o == old_rel)?;
    let new_rel = *map.new_offsets.get(index)?;
    if new_rel == u32::MAX {
        return None;
    }
    Some(map.trampoline_start + new_rel as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel32_rejects_a_distance_beyond_two_gigabytes() {
        assert!(rel32_offset(0x1000, 0x8000_1005).is_none());
    }

    #[test]
    fn rel32_accepts_a_reachable_distance() {
        assert_eq!(rel32_offset(0x1000, 0x1000 + 5), Some(0));
        assert_eq!(rel32_offset(0x1000, 0x2000), Some(0x2000 - 0x1000 - 5));
    }

    #[test]
    fn rel32_handles_a_backwards_jump() {
        assert_eq!(rel32_offset(0x2000, 0x1000), Some(-(0x1000 + 5)));
    }

    #[test]
    fn map_offset_translates_known_instruction_starts_only() {
        let map = RedirectMap {
            target_start: 0x1000,
            trampoline_start: 0x9000,
            old_offsets: vec![0, 3],
            new_offsets: vec![0, 3],
            stolen_len: 7,
        };
        assert_eq!(map_offset(&map, 0x1000), Some(0x9000));
        assert_eq!(map_offset(&map, 0x1003), Some(0x9003));
        // Mid-instruction addresses have no equivalent and must not be invented.
        assert_eq!(map_offset(&map, 0x1001), None);
    }

    /// In-process detours are usually within rel32 reach of each other, so the relay path is
    /// never taken by the self-hook test. Force it with a deliberately unreachable detour.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn a_far_detour_gets_a_relay_within_reach() {
        use super::super::disasm::ABS_JUMP_LEN;

        let target = a_far_detour_gets_a_relay_within_reach as fn() as usize as *mut u8;
        let far = (target as usize).wrapping_add(0x1_0000_0000) as *const u8;
        assert!(
            rel32_offset(target as usize, far as usize).is_none(),
            "the detour must be out of direct reach for this test to mean anything"
        );

        let (patch_dest, relay) = resolve_patch_target(target, far).expect("build a relay");
        assert!(!matches!(relay, Relay::None), "a relay was required");

        // The 5-byte jump must be able to reach whatever we return…
        assert!(
            rel32_offset(target as usize, patch_dest as usize).is_some(),
            "relay at {patch_dest:p} is not reachable from {target:p}"
        );

        // …and that relay must carry an absolute jump to the real detour.
        let stub = unsafe { std::slice::from_raw_parts(patch_dest, ABS_JUMP_LEN) };
        assert_eq!(&stub[0..2], &[0xFF, 0x25]);
        let dest = u64::from_le_bytes(stub[6..14].try_into().expect("8 bytes"));
        assert_eq!(dest, far as u64);
    }

    #[test]
    fn dynamic_code_policy_is_describable() {
        // Never panics, whatever the host policy is — it feeds an error message.
        assert!(!describe_dynamic_code_policy().is_empty());
    }
}
