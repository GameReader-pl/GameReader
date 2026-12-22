// UE4 memory layout constants, ported verbatim from the vuxify reference
// (`vuxhook-dll-core/src/engines/unreal4/constants.rs`).
// Names follow UE4 source naming conventions (PascalCase), not Rust's SCREAMING_SNAKE_CASE.
#![allow(non_upper_case_globals)]

// TUObjectArray (GObjects)
pub(super) const FUOBJECTITEM_STRIDE: usize = 0x18;
pub(super) const CHUNK_SIZE: usize = 65536;
pub(super) const TUOBJECTARRAY_Objects: usize = 0x00;
pub(super) const TUOBJECTARRAY_NumElements: usize = 0x14;
pub(super) const UOBJECT_InternalIndex: usize = 0x0c;
pub(super) const UOBJECT_NamePrivate: usize = 0x18;
pub(super) const UOBJECT_OuterPrivate: usize = 0x20;

// FNameEntryAllocator (GNames)
pub(super) const FNAME_BLOCKS_OFFSET: usize = 0x10;
pub(super) const FNAME_BLOCK_SHIFT: u32 = 16;
pub(super) const FNAME_OFFSET_MASK: u32 = 0xffff;
pub(super) const FNAME_STRIDE_SHIFT: u32 = 1;

// FNameEntry header
pub(super) const FNAME_HEADER_WIDE_FLAG: u16 = 1;
pub(super) const FNAME_HEADER_LEN_MASK: u16 = 0x3ff;

// ProcessEvent vtable scan
pub(super) const PROCESS_EVENT_VTABLE_START: usize = 50;
pub(super) const PROCESS_EVENT_VTABLE_END: usize = 120;
pub(super) const PROCESS_EVENT_FN_FLAGS_OFFSET: u32 = 0xb0;

// Minimum valid pointer (Windows user space)
pub(super) const VALID_PTR_MIN: usize = 0x10000;

// Reflection. `UFunction` and `UClass` both extend `UStruct` directly, so their first own
// field (`FunctionFlags` / `ClassConstructor`) sits at sizeof(UStruct) — the FunctionFlags
// offset the ProcessEvent scan identifies. `Func` follows the 0x28 bytes of `NumParms`
// ..`EventGraphCallOffset` (UE 4.22–4.27).
// Verified in Dispatch's 4.27 shipping build: the UClass constructor stores
// `InClassConstructor` at +0xB0, and `UFunction::Bind` tests FUNC_Native at +0xB0 then writes
// `Func` at +0xD8 (`ProcessInternal` for non-native functions).
pub(super) const UOBJECT_ClassPrivate: usize = 0x10;
pub(super) const UFUNCTION_Func_AfterFlags: usize = 0x28;
pub(super) const FUNC_Native: u32 = 0x400;
