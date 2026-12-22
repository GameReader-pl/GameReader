//! The Mono embedding exports the adapter calls, resolved once into a table of fn pointers.
//!
//! Only exports present in **both** runtimes Unity ships are listed: the legacy `mono.dll`
//! (Unity ≤ 2018 "Mono 2.x" scripting runtime) and MonoBleedingEdge's `mono-2.0-bdwgc.dll`.
//! The legacy runtime lacks `mono_string_chars` / `mono_string_length`, which is why strings
//! are read from their fixed object layout in [`super::object`] instead.
//!
//! Every export is `cdecl` (plain `ret` on x86), so the pointers are typed `extern "C"`.

use core::ffi::{c_char, c_void};

use gr_hook_abi::HookError;

type Ptr = *mut c_void;

type GetRootDomain = unsafe extern "C" fn() -> Ptr;
type ThreadAttach = unsafe extern "C" fn(Ptr) -> Ptr;
type ThreadDetach = unsafe extern "C" fn(Ptr);
type ImageLoaded = unsafe extern "C" fn(*const c_char) -> Ptr;
type ClassFromName = unsafe extern "C" fn(Ptr, *const c_char, *const c_char) -> Ptr;
type ClassInit = unsafe extern "C" fn(Ptr) -> i32;
type MethodFromName = unsafe extern "C" fn(Ptr, *const c_char, i32) -> Ptr;
type MethodGetFlags = unsafe extern "C" fn(Ptr, *mut u32) -> u32;
type CompileMethod = unsafe extern "C" fn(Ptr) -> Ptr;
type FieldFromName = unsafe extern "C" fn(Ptr, *const c_char) -> Ptr;
type FieldGetFlags = unsafe extern "C" fn(Ptr) -> u32;
type FieldGetOffset = unsafe extern "C" fn(Ptr) -> u32;
type ClassVtable = unsafe extern "C" fn(Ptr, Ptr) -> Ptr;
pub(crate) type FieldStaticGetValue = unsafe extern "C" fn(Ptr, Ptr, *mut c_void);

/// Resolved Mono exports. `Copy` so detour-time readers can carry the one pointer they need.
#[derive(Clone, Copy)]
pub(crate) struct MonoApi {
    pub get_root_domain: GetRootDomain,
    pub thread_attach: ThreadAttach,
    pub thread_detach: ThreadDetach,
    pub image_loaded: ImageLoaded,
    pub class_from_name: ClassFromName,
    pub class_init: ClassInit,
    pub class_get_method_from_name: MethodFromName,
    pub method_get_flags: MethodGetFlags,
    pub compile_method: CompileMethod,
    pub class_get_field_from_name: FieldFromName,
    pub field_get_flags: FieldGetFlags,
    pub field_get_offset: FieldGetOffset,
    pub class_vtable: ClassVtable,
    pub field_static_get_value: FieldStaticGetValue,
}

impl MonoApi {
    /// Resolve every export through `lookup` (export name → address). Fails naming the first
    /// export that is missing, so an unsupported runtime is reported precisely.
    pub(crate) fn resolve(lookup: impl Fn(&str) -> Option<usize>) -> Result<Self, HookError> {
        macro_rules! export {
            ($name:literal as $ty:ty) => {{
                let address = lookup($name)
                    .ok_or_else(|| HookError::not_found(concat!("Mono export ", $name)))?;
                // SAFETY: `address` is the named Mono export, whose C signature is `$ty`.
                unsafe { core::mem::transmute::<usize, $ty>(address) }
            }};
        }

        Ok(Self {
            get_root_domain: export!("mono_get_root_domain" as GetRootDomain),
            thread_attach: export!("mono_thread_attach" as ThreadAttach),
            thread_detach: export!("mono_thread_detach" as ThreadDetach),
            image_loaded: export!("mono_image_loaded" as ImageLoaded),
            class_from_name: export!("mono_class_from_name" as ClassFromName),
            class_init: export!("mono_class_init" as ClassInit),
            class_get_method_from_name: export!(
                "mono_class_get_method_from_name" as MethodFromName
            ),
            method_get_flags: export!("mono_method_get_flags" as MethodGetFlags),
            compile_method: export!("mono_compile_method" as CompileMethod),
            class_get_field_from_name: export!("mono_class_get_field_from_name" as FieldFromName),
            field_get_flags: export!("mono_field_get_flags" as FieldGetFlags),
            field_get_offset: export!("mono_field_get_offset" as FieldGetOffset),
            class_vtable: export!("mono_class_vtable" as ClassVtable),
            field_static_get_value: export!("mono_field_static_get_value" as FieldStaticGetValue),
        })
    }
}
