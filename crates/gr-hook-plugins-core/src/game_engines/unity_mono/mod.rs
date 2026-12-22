//! Unity **Mono** scripting-backend adapter (not IL2CPP).
//!
//! A Unity Mono game runs its C# through an embedded Mono runtime (`mono-2.0-bdwgc.dll`, or
//! `mono.dll` on Unity ≤ 2018's legacy runtime) whose embedding API is exported. A plugin
//! uses it to turn a managed method into a hookable native address:
//!
//! 1. [`MonoRuntime::attach`] — find the module, resolve exports, attach the install thread.
//! 2. [`MonoRuntime::class`] — resolve a class in a loaded assembly.
//! 3. [`MonoClass::instance_method_code`] — JIT-compile the method and return its entry, the
//!    target for the host's `install_detour`; [`MonoClass::field_offset`] /
//!    [`MonoClass::static_field`] locate the data the detour reads.
//! 4. Inside the detour, [`MonoObject`] reads fields and strings of the live arguments.
//!
//! **Detour calling convention.** Mono's JIT uses the platform C convention for managed
//! instance methods: on x86 every argument is on the stack with `this` first and the caller
//! pops (plain `ret`); on x64 it is the Windows x64 ABI with `this` in `RCX`. So a detour is
//! an `extern "C"` fn taking `this` plus one pointer-sized value per parameter, and
//! forwarding them unchanged to the trampoline. Declare `bool`/`int` parameters as `usize`
//! too, so the whole register or stack slot is forwarded. Do not hook generic methods: Mono
//! passes a hidden context argument in a register for shared generic code.
//!
//! Nothing here deduplicates or polls; a plugin emits from its detour, once per call.

mod api;
mod class;
#[cfg(windows)]
mod exports;
mod object;
mod runtime;
#[cfg(test)]
mod tests;

pub use class::{MonoClass, MonoStaticField};
pub use object::MonoObject;
pub use runtime::MonoRuntime;
