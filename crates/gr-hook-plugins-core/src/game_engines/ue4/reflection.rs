//! Reflection lookups: from a class or UFUNCTION *name* to the native code behind it.
//!
//! Shipping builds strip symbols, and the code a hook wants is often too generic to find by
//! byte signature: every `P_GET_OBJECT` exec thunk or trivial UObject constructor compiles
//! to the same instructions. UE4 keeps names for both in its object graph, though, and a
//! game update that recompiles them keeps the names. So:
//!
//! - [`Unreal4Engine::native_function`] reads `UFunction::Func`, the exec thunk the
//!   Blueprint VM calls (`void execFoo(UObject* Context, FFrame& Stack, void* Result)`).
//! - [`Unreal4Engine::class_constructor`] reads `UClass::ClassConstructor`, the
//!   `InternalConstructor<T>` every construction of the class (and of Blueprint subclasses,
//!   which inherit it) goes through; [`constructor_body`] follows its tail jump into `T::T`.
//!
//! The walks cover all of GObjects and resolve each distinct FName once, so they cost a
//! fraction of a second — call them at install time, never from a detour.

use std::collections::HashMap;

use gr_hook_abi::HookError;

use super::constants::{
    FUNC_Native, TUOBJECTARRAY_NumElements, TUOBJECTARRAY_Objects, UFUNCTION_Func_AfterFlags,
    UOBJECT_ClassPrivate, UOBJECT_NamePrivate, UOBJECT_OuterPrivate,
};
use super::gnames::resolve_fname;
use super::gobjects::read_object_array_entry;
use super::mem::{self, is_safely_readable_n};
use super::Unreal4Engine;
use crate::PluginHost;

/// Name of the `UClass` describing every class object.
const CLASS_CLASS: &str = "Class";

impl Unreal4Engine {
    /// The native exec thunk of `class_name::function_name` (`UFunction::Func`).
    ///
    /// Fails when the UFUNCTION is not registered yet, is not native (`FUNC_Native`
    /// clear — a Blueprint-implemented function has no thunk of its own), or its pointer
    /// lies outside the game image.
    pub fn native_function(
        &self,
        class_name: &str,
        function_name: &str,
    ) -> Result<usize, HookError> {
        let label = format!("{class_name}::{function_name}");
        let function = self
            .find_object(function_name, |object, names| {
                names.name_of_field(object, UOBJECT_OuterPrivate).as_deref() == Some(class_name)
            })
            .ok_or_else(|| HookError::not_found(format!("UE4: UFunction {label} not found")))?;

        let flags = read_word::<u32>(function + self.struct_size)
            .ok_or_else(|| HookError::memory(format!("UE4: {label} flags unreadable")))?;
        if flags & FUNC_Native == 0 {
            return Err(HookError::not_found(format!(
                "UE4: {label} is not native (flags {flags:#x})"
            )));
        }
        self.code_pointer(
            function + self.struct_size + UFUNCTION_Func_AfterFlags,
            &label,
        )
    }

    /// `UClass::ClassConstructor` of the native class `class_name`
    /// (`InternalConstructor<T>`, taking `const FObjectInitializer&`).
    pub fn class_constructor(&self, class_name: &str) -> Result<usize, HookError> {
        let class = self
            .find_object(class_name, |object, names| {
                names.name_of_field(object, UOBJECT_ClassPrivate).as_deref() == Some(CLASS_CLASS)
            })
            .ok_or_else(|| HookError::not_found(format!("UE4: UClass {class_name} not found")))?;
        self.code_pointer(
            class + self.struct_size,
            &format!("{class_name} constructor"),
        )
    }

    /// First object named `name` that `accept` approves, walking all of GObjects.
    fn find_object(
        &self,
        name: &str,
        accept: impl Fn(usize, &mut NameCache) -> bool,
    ) -> Option<usize> {
        let objects = mem_read_ptr(self.gobjects_addr + TUOBJECTARRAY_Objects)?;
        let count = read_word::<i32>(self.gobjects_addr + TUOBJECTARRAY_NumElements)?;
        let mut names = NameCache {
            gnames: self.gnames_addr,
            resolved: HashMap::new(),
        };
        (0..count.max(0)).find_map(|index| {
            // SAFETY: `read_object_array_entry` guards every chunk and item read.
            let object = unsafe { read_object_array_entry(objects, index) }?;
            (names.object_name(object).as_deref() == Some(name) && accept(object, &mut names))
                .then_some(object)
        })
    }

    /// The code pointer stored at `slot`, required to lie inside the game image.
    fn code_pointer(&self, slot: usize, label: &str) -> Result<usize, HookError> {
        let target = mem_read_ptr(slot)
            .ok_or_else(|| HookError::memory(format!("UE4: {label} pointer unreadable")))?;
        let module = self.module;
        if (module.base..module.base + module.size).contains(&target) {
            Ok(target)
        } else {
            Err(HookError::not_found(format!(
                "UE4: {label} points outside the game image ({target:#x})"
            )))
        }
    }
}

/// The C++ constructor an `InternalConstructor<T>` forwards to, or `class_constructor`
/// itself when it does not have one of MSVC's two tail-call shapes (the constructor was
/// inlined) — hooking either fires once per construction.
///
/// ```text
/// mov rcx, [rcx]; test rcx, rcx; jnz T::T    48 8B 09 48 85 C9 0F 85 rel32
/// mov rcx, [rcx]; jmp T::T                   48 8B 09 E9 rel32
/// ```
pub fn constructor_body(host: &PluginHost, class_constructor: usize) -> usize {
    const GUARDED: [u8; 8] = [0x48, 0x8B, 0x09, 0x48, 0x85, 0xC9, 0x0F, 0x85];
    const DIRECT: [u8; 4] = [0x48, 0x8B, 0x09, 0xE9];
    let Ok(code) = host.read_bytes(class_constructor, GUARDED.len() + 4) else {
        return class_constructor;
    };
    let jump = |opcode_len: usize| {
        let rel = i32::from_le_bytes(code[opcode_len..opcode_len + 4].try_into().ok()?);
        class_constructor
            .checked_add(opcode_len + 4)?
            .checked_add_signed(rel as isize)
    };
    let target = if code.starts_with(&GUARDED) {
        jump(GUARDED.len())
    } else if code.starts_with(&DIRECT) {
        jump(DIRECT.len())
    } else {
        None
    };
    target.unwrap_or(class_constructor)
}

/// FName strings resolved during one walk, keyed by comparison index.
struct NameCache {
    gnames: usize,
    resolved: HashMap<u32, Option<String>>,
}

impl NameCache {
    fn object_name(&mut self, object: usize) -> Option<String> {
        let index = read_word::<u32>(object + UOBJECT_NamePrivate)?;
        let gnames = self.gnames;
        self.resolved
            .entry(index)
            // SAFETY: `resolve_fname` guards every allocator read.
            .or_insert_with(|| unsafe { resolve_fname(index, gnames) })
            .clone()
    }

    /// Name of the object referenced by the pointer field at `object + field`.
    fn name_of_field(&mut self, object: usize, field: usize) -> Option<String> {
        let referenced = mem_read_ptr(object + field)?;
        self.object_name(referenced)
    }
}

/// A guarded scalar read from this process's memory.
fn read_word<T: Copy>(addr: usize) -> Option<T> {
    // SAFETY: the range was just checked to be committed and readable.
    is_safely_readable_n(addr, size_of::<T>())
        .then(|| unsafe { std::ptr::read_unaligned(addr as *const T) })
}

/// A guarded, plausibility-checked pointer read.
fn mem_read_ptr(addr: usize) -> Option<usize> {
    // SAFETY: the word was just checked to be readable.
    is_safely_readable_n(addr, size_of::<usize>()).then(|| unsafe { mem::read_ptr(addr) })?
}
