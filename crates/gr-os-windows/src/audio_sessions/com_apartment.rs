use std::marker::PhantomData;

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

// Each successful initialization belongs to the calling thread. The raw pointer
// marker keeps the guard from being sent to a different thread for cleanup.
pub(super) struct ComApartment(PhantomData<*mut ()>);

impl ComApartment {
    pub(super) fn enter() -> windows::core::Result<Option<Self>> {
        // SAFETY: the reserved argument is null. Both S_OK and S_FALSE acquire
        // a reference, which the guard releases after the last audio interface.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result == RPC_E_CHANGED_MODE {
            // The caller already owns an apartment in another mode.
            return Ok(None);
        }
        result.ok()?;
        Ok(Some(Self(PhantomData)))
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        // SAFETY: this guard owns one successful call on this thread.
        unsafe { CoUninitialize() };
    }
}
