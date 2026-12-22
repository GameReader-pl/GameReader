//! Inline detour service backed by the runtime's own engine in [`crate::detour`]. A trait seam
//! (`DetourEngine`) keeps the implementation swappable.
//!
//! The engine is deliberately in-tree rather than a hooking library. What a game like Hogwarts
//! Legacy exhausts is not the hooking technique but the *address space*: a 5-byte `E9 rel32`
//! patch can only jump ±2GB, and a library that searches a conservative fraction of that window
//! reports "out of memory" while reachable pages are still free. Owning the allocator lets the
//! search cover the full rel32 reach and lets the trampoline body — whose jumps are absolute —
//! be placed anywhere instead of competing for the scarce nearby pages.
//!
//! Installed hooks are held here because dropping one restores the patched bytes; the engine
//! owning them is what keeps the detours alive for the game's lifetime.

use std::sync::Mutex;

use gr_hook_abi::HookError;

use crate::detour::InstalledHook;

/// Installs inline detours and hands back trampolines.
pub trait DetourEngine: Send + Sync {
    /// Install a detour at `target` redirecting to `detour`; return the trampoline address
    /// used to call the original.
    fn install(&self, target: usize, detour: usize) -> Result<usize, HookError>;

    /// Remove every installed detour, restoring the original bytes. Part of the teardown seam;
    /// not yet wired because the runtime currently lives until the game process exits (which
    /// unmaps everything), but kept so a future graceful detach can call it.
    #[allow(dead_code)]
    fn disable_all(&self);
}

/// [`DetourEngine`] over the in-tree inline hook engine.
#[derive(Default)]
pub struct InlineDetourEngine {
    installed: Mutex<Vec<(usize, InstalledHook)>>,
}

impl InlineDetourEngine {
    pub fn new() -> Self {
        Self::default()
    }
}

impl DetourEngine for InlineDetourEngine {
    fn install(&self, target: usize, detour: usize) -> Result<usize, HookError> {
        let mut installed = self.installed.lock().unwrap_or_else(|e| e.into_inner());

        // Hooking an already-hooked address would relocate our own jump into the new
        // trampoline and patch over it again, chaining the site to itself. Refuse instead:
        // callers that legitimately want a second matcher reuse the first trampoline.
        if installed.iter().any(|(addr, _)| *addr == target) {
            return Err(HookError::install(format!(
                "{target:#x}: already detoured by this runtime"
            )));
        }

        // SAFETY: `target`/`detour` are caller-supplied code addresses in this process; the
        // plugin owns their validity.
        let (hook, trampoline) =
            unsafe { InstalledHook::install(target as *mut u8, detour as *const u8) }
                .map_err(|e| HookError::install(format!("{target:#x}: {e}")))?;

        installed.push((target, hook));

        Ok(trampoline as usize)
    }

    fn disable_all(&self) {
        // Dropping each hook restores the bytes it patched.
        self.installed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Each test patches its *own* function. Cargo runs tests in parallel, and the
    // duplicate-target guard is per-engine, so two tests sharing a hook site would corrupt
    // each other. The distinct return values also stop the linker folding these identical
    // bodies together (/OPT:ICF), which would quietly reintroduce the sharing.
    macro_rules! hook_target {
        ($name:ident, $value:expr) => {
            #[inline(never)]
            extern "C" fn $name() -> u32 {
                std::hint::black_box($value)
            }
        };
    }

    hook_target!(redirect_me, 0x1111);
    hook_target!(redirect_to, 0x2222);
    hook_target!(twice_me, 0x3333);
    hook_target!(twice_to, 0x4444);
    hook_target!(null_to, 0x5555);

    /// Coerce to a fn pointer before taking the address — casting a function *item* straight
    /// to an integer is a different (and lint-flagged) operation.
    fn fn_addr(f: extern "C" fn() -> u32) -> usize {
        f as usize
    }

    #[test]
    fn installs_redirects_and_restores() {
        let engine = InlineDetourEngine::new();

        assert_eq!(redirect_me(), 0x1111);

        let trampoline = engine
            .install(fn_addr(redirect_me), fn_addr(redirect_to))
            .expect("install detour on our own function");

        // The patched function now runs the replacement…
        assert_eq!(redirect_me(), 0x2222);

        // …while the trampoline still reaches the original body.
        let call_original: extern "C" fn() -> u32 =
            unsafe { std::mem::transmute::<usize, extern "C" fn() -> u32>(trampoline) };
        assert_eq!(call_original(), 0x1111);

        // Teardown puts the original bytes back.
        engine.disable_all();
        assert_eq!(redirect_me(), 0x1111);
    }

    #[test]
    fn refuses_to_hook_the_same_site_twice() {
        let engine = InlineDetourEngine::new();
        engine
            .install(fn_addr(twice_me), fn_addr(twice_to))
            .expect("first install");

        let second = engine.install(fn_addr(twice_me), fn_addr(twice_to));
        engine.disable_all();

        let err = second.expect_err("a second hook on the same site must be refused");
        assert!(err.to_string().contains("already detoured"), "{err}");
        assert_eq!(twice_me(), 0x3333);
    }

    #[test]
    fn rejects_a_null_target() {
        let engine = InlineDetourEngine::new();
        assert!(engine.install(0, fn_addr(null_to)).is_err());
    }
}
