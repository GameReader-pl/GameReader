//! [`MonoClass`] lookups: the native entry of a managed method and field locations.

use core::ffi::c_void;

use gr_hook_abi::HookError;

use super::api::{FieldStaticGetValue, MonoApi};
use super::object::MonoObject;
use super::runtime::{c_string, MonoRuntime};

/// `METHOD_ATTRIBUTE_STATIC` from ECMA-335 II.23.1.10.
const METHOD_ATTRIBUTE_STATIC: u32 = 0x0010;
/// `FIELD_ATTRIBUTE_STATIC` from ECMA-335 II.23.1.5.
const FIELD_ATTRIBUTE_STATIC: u32 = 0x0010;

/// A resolved, initialized managed class.
pub struct MonoClass<'rt> {
    runtime: &'rt MonoRuntime,
    class: usize,
    name: String,
}

impl<'rt> MonoClass<'rt> {
    pub(crate) fn new(runtime: &'rt MonoRuntime, class: usize, name: String) -> Self {
        Self {
            runtime,
            class,
            name,
        }
    }

    fn api(&self) -> &MonoApi {
        &self.runtime.api
    }

    /// JIT-compile the **instance** method `name` taking `params` parameters (searched in this
    /// class and its parents) and return its native entry address — the detour target.
    ///
    /// A static method is refused: the detour signature puts `this` first, and a static
    /// target would shift every argument by one slot.
    pub fn instance_method_code(&self, name: &str, params: i32) -> Result<usize, HookError> {
        let method_name = c_string(name)?;
        // SAFETY: live class and NUL-terminated method name.
        let method = unsafe {
            (self.api().class_get_method_from_name)(self.class_ptr(), method_name.as_ptr(), params)
        };
        if method.is_null() {
            return Err(HookError::not_found(format!(
                "method {}.{name}/{params} not found",
                self.name
            )));
        }
        let mut impl_flags = 0u32;
        // SAFETY: live method; `impl_flags` is a valid out-pointer.
        let flags = unsafe { (self.api().method_get_flags)(method, &mut impl_flags) };
        if flags & METHOD_ATTRIBUTE_STATIC != 0 {
            return Err(HookError::other(format!(
                "{}.{name} is static; expected an instance method",
                self.name
            )));
        }
        // SAFETY: live method; the calling thread is attached (see `MonoRuntime`).
        let code = unsafe { (self.api().compile_method)(method) };
        if code.is_null() {
            return Err(HookError::install(format!(
                "mono_compile_method returned null for {}.{name}",
                self.name
            )));
        }
        Ok(code as usize)
    }

    /// Byte offset of instance field `name` from the start of an object (the Mono object
    /// header included), for [`MonoObject::field_object`] / [`MonoObject::field_string`].
    pub fn field_offset(&self, name: &str) -> Result<usize, HookError> {
        let field = self.field(name)?;
        // SAFETY: live field.
        if unsafe { (self.api().field_get_flags)(field) } & FIELD_ATTRIBUTE_STATIC != 0 {
            return Err(HookError::other(format!(
                "{}.{name} is static; expected an instance field",
                self.name
            )));
        }
        // SAFETY: live field of an initialized class.
        Ok(unsafe { (self.api().field_get_offset)(field) } as usize)
    }

    /// A reader for the static reference field `name`, for use from detours.
    pub fn static_field(&self, name: &str) -> Result<MonoStaticField, HookError> {
        let field = self.field(name)?;
        // SAFETY: live field.
        if unsafe { (self.api().field_get_flags)(field) } & FIELD_ATTRIBUTE_STATIC == 0 {
            return Err(HookError::other(format!(
                "{}.{name} is not static",
                self.name
            )));
        }
        // SAFETY: live domain and class. Creating the vtable does not run the static
        // constructor; that happens on the first read, on the game thread doing it.
        let vtable = unsafe {
            (self.api().class_vtable)(self.runtime.domain as *mut c_void, self.class_ptr())
        };
        if vtable.is_null() {
            return Err(HookError::other(format!(
                "no vtable for {} in the root domain",
                self.name
            )));
        }
        Ok(MonoStaticField {
            get_value: self.api().field_static_get_value,
            vtable: vtable as usize,
            field: field as usize,
        })
    }

    fn field(&self, name: &str) -> Result<*mut c_void, HookError> {
        let field_name = c_string(name)?;
        // SAFETY: live class and NUL-terminated field name.
        let field = unsafe {
            (self.api().class_get_field_from_name)(self.class_ptr(), field_name.as_ptr())
        };
        if field.is_null() {
            return Err(HookError::not_found(format!(
                "field {}.{name} not found",
                self.name
            )));
        }
        Ok(field)
    }

    fn class_ptr(&self) -> *mut c_void {
        self.class as *mut c_void
    }
}

/// A static reference field, readable from any attached (game) thread. `Copy` and free of
/// borrows so it can live in a plugin `static` for its detours.
#[derive(Clone, Copy)]
pub struct MonoStaticField {
    get_value: FieldStaticGetValue,
    vtable: usize,
    field: usize,
}

impl MonoStaticField {
    /// The object the field currently references, if any.
    ///
    /// # Safety
    ///
    /// Call only from a thread attached to Mono (a game thread inside a detour), and only
    /// for a reference-typed field.
    pub unsafe fn read_object(&self) -> Option<MonoObject> {
        let mut value: usize = 0;
        // SAFETY: vtable/field came from the same class; `value` holds one reference.
        unsafe {
            (self.get_value)(
                self.vtable as *mut c_void,
                self.field as *mut c_void,
                &mut value as *mut usize as *mut c_void,
            )
        };
        MonoObject::from_address(value)
    }
}
