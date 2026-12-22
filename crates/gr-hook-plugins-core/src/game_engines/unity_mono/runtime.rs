//! [`MonoRuntime`]: the attached Mono runtime a plugin resolves its hook targets through.

use core::ffi::c_void;
use std::ffi::CString;

use gr_hook_abi::HookError;

use super::api::MonoApi;
use super::class::MonoClass;

/// The game's Mono runtime, with the calling thread attached to its root domain for as long
/// as this value lives.
///
/// Metadata lookups and `mono_compile_method` need a thread Mono knows about, so the install
/// thread is attached here and **detached on drop**. It must not stay attached: the runtime's
/// bootstrap thread lives as long as the game, idling in native code, and Unity's quit calls
/// `mono_thread_suspend_all_other_threads`, which waits for every attached thread to
/// acknowledge a suspend request. A thread that never re-enters managed code never does, so
/// the game hung on exit. Keep a `MonoRuntime` only for the duration of an install, and never
/// build one in a detour (game threads are already managed threads).
pub struct MonoRuntime {
    pub(crate) api: MonoApi,
    pub(crate) domain: usize,
    /// The `MonoThread` attaching registered, detached again on drop.
    thread: usize,
    module: &'static str,
}

impl Drop for MonoRuntime {
    fn drop(&mut self) {
        // SAFETY: `thread` is the calling thread's registration from `attach_with`; a
        // `MonoRuntime` is created and dropped on the same install thread.
        unsafe { (self.api.thread_detach)(self.thread as *mut c_void) };
    }
}

impl MonoRuntime {
    /// Find the game's Mono module (`mono-2.0-bdwgc.dll` or `mono.dll`), resolve its exports
    /// and attach the calling thread. Fails with [`HookError::NotFound`] while Mono is not
    /// mapped or its root domain does not exist yet, so the install ladder retries.
    #[cfg(windows)]
    pub fn attach() -> Result<Self, HookError> {
        let (lookup, module) = super::exports::find_mono_module().ok_or_else(|| {
            HookError::not_found(format!(
                "Unity Mono runtime not loaded (looked for {})",
                super::exports::MONO_MODULES.join(", ")
            ))
        })?;
        Self::attach_with(lookup, module)
    }

    /// [`MonoRuntime::attach`] over an explicit export lookup, named `module` in messages.
    pub(crate) fn attach_with(
        lookup: impl Fn(&str) -> Option<usize>,
        module: &'static str,
    ) -> Result<Self, HookError> {
        let api = MonoApi::resolve(lookup)?;
        // SAFETY: resolved `mono_get_root_domain`, no arguments.
        let domain = unsafe { (api.get_root_domain)() } as usize;
        if domain == 0 {
            return Err(HookError::not_found(format!(
                "{module}: Mono root domain not created yet"
            )));
        }
        // SAFETY: `domain` is the live root domain returned just above.
        let thread = unsafe { (api.thread_attach)(domain as *mut c_void) } as usize;
        if thread == 0 {
            return Err(HookError::other(format!(
                "{module}: mono_thread_attach failed"
            )));
        }
        Ok(Self {
            api,
            domain,
            thread,
            module,
        })
    }

    /// File name of the Mono module this runtime was resolved from.
    pub fn module(&self) -> &'static str {
        self.module
    }

    /// Resolve `namespace.name` in the loaded assembly `image` (its name without `.dll`,
    /// e.g. `Assembly-CSharp`) and initialize it so its fields have offsets.
    pub fn class(
        &self,
        image: &str,
        namespace: &str,
        name: &str,
    ) -> Result<MonoClass<'_>, HookError> {
        let image_name = c_string(image)?;
        // SAFETY: resolved `mono_image_loaded` with a NUL-terminated assembly name.
        let image_ptr = unsafe { (self.api.image_loaded)(image_name.as_ptr()) };
        if image_ptr.is_null() {
            return Err(HookError::not_found(format!(
                "assembly {image} not loaded yet"
            )));
        }
        let (ns, class_name) = (c_string(namespace)?, c_string(name)?);
        // SAFETY: live image and NUL-terminated names.
        let class =
            unsafe { (self.api.class_from_name)(image_ptr, ns.as_ptr(), class_name.as_ptr()) };
        if class.is_null() {
            return Err(HookError::not_found(format!(
                "class {} not found in {image}",
                qualified(namespace, name)
            )));
        }
        // SAFETY: `class` is a live MonoClass.
        unsafe { (self.api.class_init)(class) };
        Ok(MonoClass::new(
            self,
            class as usize,
            qualified(namespace, name),
        ))
    }
}

pub(crate) fn c_string(value: &str) -> Result<CString, HookError> {
    CString::new(value).map_err(|_| HookError::other(format!("name contains NUL: {value:?}")))
}

fn qualified(namespace: &str, name: &str) -> String {
    if namespace.is_empty() {
        name.to_owned()
    } else {
        format!("{namespace}.{name}")
    }
}
