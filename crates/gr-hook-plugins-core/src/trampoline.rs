//! [`TrampolineSlot`]: where a detour finds the original function.

use core::sync::atomic::{AtomicUsize, Ordering};

/// Holds the trampoline address `install_detour` returned, for a detour callback (a bare fn
/// with no plugin state) to call the original through.
///
/// The detour goes live inside `install_detour`, before its return value can be stored, so
/// a game thread may enter the detour first; [`TrampolineSlot::get`] waits out that window.
///
/// `repr(transparent)` over one pointer-sized word, so a naked assembly shim can test and
/// jump through the slot directly.
#[derive(Debug, Default)]
#[repr(transparent)]
pub struct TrampolineSlot(AtomicUsize);

impl TrampolineSlot {
    /// An empty slot, for a `static`.
    pub const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    /// Publish the trampoline.
    pub fn set(&self, trampoline: usize) {
        self.0.store(trampoline, Ordering::Release);
    }

    /// Whether [`TrampolineSlot::set`] has published a trampoline.
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }

    /// The trampoline, spinning until [`TrampolineSlot::set`] has published it.
    pub fn get(&self) -> usize {
        loop {
            let trampoline = self.0.load(Ordering::Acquire);
            if trampoline != 0 {
                return trampoline;
            }
            core::hint::spin_loop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TrampolineSlot;

    #[test]
    fn get_waits_for_the_published_address() {
        static SLOT: TrampolineSlot = TrampolineSlot::new();
        let reader = std::thread::spawn(|| SLOT.get());
        SLOT.set(0x1234);
        assert_eq!(reader.join().unwrap(), 0x1234);
        assert!(SLOT.is_set());
        assert!(!TrampolineSlot::new().is_set());
    }
}
