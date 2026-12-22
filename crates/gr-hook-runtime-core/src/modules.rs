//! Module resolution: base address by file name, and image size for bounding AOB scans.

use core::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::{GetModuleInformation, MODULEINFO};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Base address of a loaded module by file name (e.g. `UE4.dll`), or `None` if not loaded.
/// An empty name resolves to the main executable's base.
pub fn module_base(name: &str) -> Option<usize> {
    let handle = if name.is_empty() {
        unsafe { GetModuleHandleW(core::ptr::null()) }
    } else {
        let wide: Vec<u16> = name.encode_utf16().chain(core::iter::once(0)).collect();
        unsafe { GetModuleHandleW(wide.as_ptr()) }
    };
    if handle.is_null() {
        None
    } else {
        Some(handle as usize)
    }
}

/// `SizeOfImage` for the module loaded at `base`, used to bound a memory scan.
pub fn module_size(base: usize) -> Option<usize> {
    let mut info: MODULEINFO = unsafe { zeroed() };
    let ok = unsafe {
        GetModuleInformation(
            GetCurrentProcess(),
            base as HMODULE,
            &mut info,
            size_of::<MODULEINFO>() as u32,
        )
    };
    if ok == 0 {
        None
    } else {
        Some(info.SizeOfImage as usize)
    }
}
