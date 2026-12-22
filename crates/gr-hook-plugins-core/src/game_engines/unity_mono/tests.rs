//! The adapter driven through a fake Mono export table.
//!
//! Handles are small integers: image `0x10` (`Game`), classes `0x20` (`Ns.View`) and
//! `0x30` (`Ns.Data`), methods `0x4x`, fields `0x6x`.

use core::ffi::{c_char, c_void, CStr};
use core::sync::atomic::{AtomicUsize, Ordering};

use gr_hook_abi::HookError;

use super::MonoRuntime;

type Ptr = *mut c_void;

fn s(p: *const c_char) -> &'static str {
    unsafe { CStr::from_ptr(p) }.to_str().unwrap()
}
fn handle(value: usize) -> Ptr {
    value as Ptr
}

extern "C" fn root_domain() -> Ptr {
    handle(0x1000)
}
extern "C" fn no_root_domain() -> Ptr {
    handle(0)
}
extern "C" fn thread_attach(_: Ptr) -> Ptr {
    handle(0x2000)
}
/// Detaches of the attached thread (`0x2000`) seen so far, across all tests.
static DETACHED: AtomicUsize = AtomicUsize::new(0);
extern "C" fn thread_detach(thread: Ptr) {
    assert_eq!(thread as usize, 0x2000);
    DETACHED.fetch_add(1, Ordering::SeqCst);
}
extern "C" fn image_loaded(name: *const c_char) -> Ptr {
    handle(if s(name) == "Game" { 0x10 } else { 0 })
}
extern "C" fn class_from_name(image: Ptr, ns: *const c_char, name: *const c_char) -> Ptr {
    handle(match (image as usize, s(ns), s(name)) {
        (0x10, "Ns", "View") => 0x20,
        (0x10, "Ns", "Data") => 0x30,
        (0x10, "", "Global") => 0x31,
        _ => 0,
    })
}
extern "C" fn class_init(_: Ptr) -> i32 {
    1
}
extern "C" fn method_from_name(class: Ptr, name: *const c_char, params: i32) -> Ptr {
    handle(match (class as usize, s(name), params) {
        (0x20, "Show", 2) => 0x40,
        (0x20, "Make", 0) => 0x41,
        (0x20, "Broken", 0) => 0x42,
        _ => 0,
    })
}
extern "C" fn method_get_flags(method: Ptr, _: *mut u32) -> u32 {
    if method as usize == 0x41 {
        0x0016
    } else {
        0x0086
    }
}
extern "C" fn compile_method(method: Ptr) -> Ptr {
    handle(if method as usize == 0x40 { 0x5000 } else { 0 })
}
extern "C" fn field_from_name(class: Ptr, name: *const c_char) -> Ptr {
    handle(match (class as usize, s(name)) {
        (0x30, "Text") => 0x60,
        (0x30, "Current") => 0x61,
        _ => 0,
    })
}
extern "C" fn field_get_flags(field: Ptr) -> u32 {
    if field as usize == 0x61 {
        0x0016
    } else {
        0x0001
    }
}
extern "C" fn field_get_offset(_: Ptr) -> u32 {
    12
}
extern "C" fn class_vtable(domain: Ptr, class: Ptr) -> Ptr {
    assert_eq!(domain as usize, 0x1000);
    handle(if class as usize == 0x30 { 0x700 } else { 0 })
}
extern "C" fn field_static_get_value(vtable: Ptr, field: Ptr, out: *mut c_void) {
    assert_eq!((vtable as usize, field as usize), (0x700, 0x61));
    unsafe { (out as *mut usize).write(0x8888) };
}

fn exports(name: &str) -> Option<usize> {
    Some(match name {
        "mono_get_root_domain" => root_domain as *const () as usize,
        "mono_thread_attach" => thread_attach as *const () as usize,
        "mono_thread_detach" => thread_detach as *const () as usize,
        "mono_image_loaded" => image_loaded as *const () as usize,
        "mono_class_from_name" => class_from_name as *const () as usize,
        "mono_class_init" => class_init as *const () as usize,
        "mono_class_get_method_from_name" => method_from_name as *const () as usize,
        "mono_method_get_flags" => method_get_flags as *const () as usize,
        "mono_compile_method" => compile_method as *const () as usize,
        "mono_class_get_field_from_name" => field_from_name as *const () as usize,
        "mono_field_get_flags" => field_get_flags as *const () as usize,
        "mono_field_get_offset" => field_get_offset as *const () as usize,
        "mono_class_vtable" => class_vtable as *const () as usize,
        "mono_field_static_get_value" => field_static_get_value as *const () as usize,
        _ => return None,
    })
}

fn runtime() -> MonoRuntime {
    MonoRuntime::attach_with(exports, "mono.dll").unwrap()
}

fn message<T>(result: Result<T, HookError>) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn a_missing_export_is_named() {
    let without_vtable = |name: &str| {
        (name != "mono_class_vtable")
            .then(|| exports(name))
            .flatten()
    };
    let error = message(MonoRuntime::attach_with(without_vtable, "mono.dll"));
    assert!(error.contains("mono_class_vtable"), "{error}");
}

#[test]
fn no_root_domain_yet_is_retryable() {
    let lookup = |name: &str| match name {
        "mono_get_root_domain" => Some(no_root_domain as *const () as usize),
        other => exports(other),
    };
    let error = MonoRuntime::attach_with(lookup, "mono-2.0-bdwgc.dll")
        .err()
        .unwrap();
    assert!(matches!(error, HookError::NotFound(_)));
    assert!(error.to_string().contains("mono-2.0-bdwgc.dll"));
}

#[test]
fn compiles_an_instance_method() {
    let runtime = runtime();
    assert_eq!(runtime.module(), "mono.dll");
    let view = runtime.class("Game", "Ns", "View").unwrap();
    assert_eq!(view.instance_method_code("Show", 2).unwrap(), 0x5000);
}

#[test]
fn method_lookup_failures() {
    let runtime = runtime();
    let view = runtime.class("Game", "Ns", "View").unwrap();
    assert!(message(view.instance_method_code("Show", 3)).contains("Ns.View.Show/3"));
    assert!(message(view.instance_method_code("Make", 0)).contains("is static"));
    assert!(message(view.instance_method_code("Broken", 0)).contains("mono_compile_method"));
}

#[test]
fn class_lookup_failures() {
    let runtime = runtime();
    assert!(message(runtime.class("Other", "Ns", "View")).contains("assembly Other not loaded"));
    assert!(message(runtime.class("Game", "Ns", "Missing")).contains("Ns.Missing not found"));
    assert!(message(runtime.class("Game", "", "Nope")).contains("class Nope not found"));
    assert!(message(runtime.class("Ga\0me", "", "X")).contains("NUL"));
    assert!(runtime.class("Game", "", "Global").is_ok());
}

#[test]
fn instance_and_static_fields() {
    let runtime = runtime();
    let data = runtime.class("Game", "Ns", "Data").unwrap();
    assert_eq!(data.field_offset("Text").unwrap(), 12);
    assert!(message(data.field_offset("Current")).contains("is static"));
    assert!(message(data.field_offset("Gone")).contains("Ns.Data.Gone not found"));

    let current = data.static_field("Current").unwrap();
    let object = unsafe { current.read_object() }.unwrap();
    assert_eq!(object.address(), 0x8888);
    assert!(message(data.static_field("Text")).contains("not static"));

    let global = runtime.class("Game", "", "Global").unwrap();
    assert!(message(global.static_field("Current")).contains("not found"));
}

#[test]
fn dropping_the_runtime_detaches_the_install_thread() {
    let before = DETACHED.load(Ordering::SeqCst);
    let runtime = runtime();
    drop(runtime);
    // Other tests drop runtimes concurrently, so only a lower bound holds.
    assert!(DETACHED.load(Ordering::SeqCst) > before);
}
