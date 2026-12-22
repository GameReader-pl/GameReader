//! A synthetic UE4 process image in real committed memory, because the adapter reads
//! its own address space directly.

use std::ffi::c_void;

use windows_sys::Win32::System::Memory::{VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE};

pub(super) const ARENA_SIZE: usize = 0x20_0000;
pub(super) const GNAMES_AT: usize = 0x1000;
pub(super) const NAMES_AT: usize = 0x2000;
pub(super) const GOBJECTS_AT: usize = 0x3000;
pub(super) const CHUNK_TABLE_AT: usize = 0x4000;
pub(super) const CHUNK0_AT: usize = 0x8000;
pub(super) const OBJECTS_AT: usize = 0x30000;
/// Reflected objects, spaced to fit `UClass` / `UFunction` fields past `sizeof(UStruct)`.
const REFLECTED_AT: usize = 0x40000;
const REFLECTED_STRIDE: usize = 0x100;
/// GObjects slots the world fills: ten plain objects, then five reflected ones.
pub(super) const OBJECT_COUNT: usize = 15;
/// `sizeof(UStruct)` the world's ProcessEvent advertises.
pub(super) const STRUCT_SIZE: usize = 0xB0;
/// `InternalConstructor<Helper>` and the C++ constructor it tail-jumps to.
pub(super) const CLASS_CONSTRUCTOR_AT: usize = CODE_AT + 0x100;
pub(super) const CONSTRUCTOR_BODY_AT: usize = CODE_AT + 0x300;
/// Exec thunk of `Helper::Check`.
pub(super) const THUNK_AT: usize = CODE_AT + 0x200;
pub(super) const VTABLE_AT: usize = 0x50000;
pub(super) const CODE_AT: usize = 0x60000;
const OBJECT_STRIDE: usize = 0x40;
const PE_OFFSET: usize = 0x80;

/// Zeroed, committed, read-write memory. Never freed: the adapter caches discovered
/// anchors by address, so an address must not be reused by a differently shaped world.
#[derive(Clone, Copy)]
pub(super) struct Arena(pub usize);

impl Arena {
    pub(super) fn alloc(size: usize) -> Self {
        let ptr = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                size,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        assert!(!ptr.is_null(), "VirtualAlloc failed");
        Self(ptr as usize)
    }

    pub(super) fn u16(self, at: usize, value: u16) {
        unsafe { std::ptr::write_unaligned((self.0 + at) as *mut u16, value) }
    }

    pub(super) fn u32(self, at: usize, value: u32) {
        unsafe { std::ptr::write_unaligned((self.0 + at) as *mut u32, value) }
    }

    pub(super) fn usize(self, at: usize, value: usize) {
        unsafe { std::ptr::write_unaligned((self.0 + at) as *mut usize, value) }
    }

    pub(super) fn bytes(self, at: usize, bytes: &[u8]) {
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), (self.0 + at) as *mut u8, bytes.len())
        }
    }

    pub(super) fn addr(self, at: usize) -> usize {
        self.0 + at
    }
}

/// Handles to what [`world`] built.
pub(super) struct World {
    pub arena: Arena,
    pub class_ci: u32,
    pub func_ci: u32,
    pub wide_ci: u32,
    pub lazy_ci: u32,
    /// `UI_BP_Subtitle_C` / `BPAddSubtitleEvent` UFunction, listed in GObjects.
    pub ufunction: usize,
    /// `UI_BP_Subtitle_C` / `LazyEvent` UFunction, deliberately *not* listed in GObjects.
    pub lazy_function: usize,
    pub process_event: usize,
}

struct Names {
    arena: Arena,
    cursor: usize,
}

impl Names {
    fn narrow(&mut self, name: &str) -> u32 {
        let at = self.cursor;
        self.arena.u16(NAMES_AT + at, (name.len() as u16) << 6);
        self.arena.bytes(NAMES_AT + at + 2, name.as_bytes());
        self.advance(at, 2 + name.len())
    }

    fn wide(&mut self, name: &str) -> u32 {
        let at = self.cursor;
        let units: Vec<u16> = name.encode_utf16().collect();
        self.arena
            .u16(NAMES_AT + at, ((units.len() as u16) << 6) | 1);
        for (i, unit) in units.iter().enumerate() {
            self.arena.u16(NAMES_AT + at + 2 + i * 2, *unit);
        }
        self.advance(at, 2 + units.len() * 2)
    }

    /// Entries are addressed in 2-byte strides, so the comparison index is `at / 2`.
    fn advance(&mut self, at: usize, size: usize) -> u32 {
        self.cursor = (at + size + 1) & !1;
        (at / 2) as u32
    }
}

fn write_object(arena: Arena, at: usize, index: u32, name_ci: u32, outer: usize) {
    arena.usize(at, arena.addr(VTABLE_AT));
    arena.u32(at + 0x0c, index);
    arena.u32(at + 0x18, name_ci);
    arena.usize(at + 0x20, outer);
}

/// A module image holding a valid GNames allocator, a GObjects array of ten objects whose
/// first vtable has a ProcessEvent-shaped function, and one unlisted UFunction.
pub(super) fn world() -> World {
    let arena = Arena::alloc(ARENA_SIZE);

    // PE header: MZ, e_lfanew, PE signature, PE32+ magic, SizeOfImage.
    arena.u16(0, 0x5a4d);
    arena.u32(0x3c, PE_OFFSET as u32);
    arena.u32(PE_OFFSET, 0x0000_4550);
    arena.u16(PE_OFFSET + 0x18, 0x20b);
    arena.u32(PE_OFFSET + 0x18 + 0x38, ARENA_SIZE as u32);

    // GNames: allocator header pointing at one block of FNameEntry records.
    arena.u32(GNAMES_AT + 0x08, 0);
    arena.u32(GNAMES_AT + 0x0c, 8);
    arena.usize(GNAMES_AT + 0x10, arena.addr(NAMES_AT));
    let mut names = Names { arena, cursor: 0 };
    let none = names.narrow("None");
    assert_eq!(none, 0);
    let class_ci = names.narrow("UI_BP_Subtitle_C");
    let func_ci = names.narrow("BPAddSubtitleEvent");
    let wide_ci = names.wide("Wide");
    let lazy_ci = names.narrow("LazyEvent");
    let class_class_ci = names.narrow("Class");
    let helper_ci = names.narrow("Helper");
    let check_ci = names.narrow("Check");
    let blueprint_ci = names.narrow("BlueprintOnly");
    let outside_ci = names.narrow("Outside");

    // GObjects: TUObjectArray → chunk table → chunk 0 of FUObjectItem records.
    arena.usize(GOBJECTS_AT, arena.addr(CHUNK_TABLE_AT));
    arena.u32(GOBJECTS_AT + 0x10, 0x60000);
    arena.u32(GOBJECTS_AT + 0x14, 0x1000);
    arena.u32(GOBJECTS_AT + 0x18, 6);
    arena.u32(GOBJECTS_AT + 0x1c, 1);
    arena.usize(CHUNK_TABLE_AT, arena.addr(CHUNK0_AT));

    let object = |i: usize| OBJECTS_AT + i * OBJECT_STRIDE;
    for i in 0..10 {
        arena.usize(CHUNK0_AT + i * 0x18, arena.addr(object(i)));
        write_object(arena, object(i), i as u32, 0, 0);
    }
    let class = arena.addr(object(0));
    write_object(arena, object(0), 0, class_ci, 0);
    write_object(arena, object(1), 1, func_ci, class);
    let lazy_at = OBJECTS_AT + 0x1000;
    write_object(arena, lazy_at, 99, lazy_ci, class);

    // Reflection: metaclass, a native class, and three of its UFunctions — native, Blueprint
    // (FUNC_Native clear) and one whose thunk pointer leaves the image.
    let reflected = |i: usize| REFLECTED_AT + i * REFLECTED_STRIDE;
    let objects = [
        (class_class_ci, 0),
        (helper_ci, 0),
        (check_ci, 1),
        (blueprint_ci, 1),
        (outside_ci, 1),
    ];
    for (i, (name_ci, outer)) in objects.into_iter().enumerate() {
        let index = 10 + i;
        let outer = if outer == 0 {
            0
        } else {
            arena.addr(reflected(outer))
        };
        arena.usize(CHUNK0_AT + index * 0x18, arena.addr(reflected(i)));
        write_object(arena, reflected(i), index as u32, name_ci, outer);
        arena.usize(reflected(i) + 0x10, arena.addr(reflected(0)));
    }
    arena.usize(reflected(1) + STRUCT_SIZE, arena.addr(CLASS_CONSTRUCTOR_AT));
    for (i, flags, func) in [
        (2, 0x400, arena.addr(THUNK_AT)),
        (3, 0, arena.addr(THUNK_AT)),
        (4, 0x400, 0x7FFF_0000_0000),
    ] {
        arena.u32(reflected(i) + STRUCT_SIZE, flags);
        arena.usize(reflected(i) + STRUCT_SIZE + 0x28, func);
    }
    let rel = (CONSTRUCTOR_BODY_AT as i64 - (CLASS_CONSTRUCTOR_AT + 12) as i64) as i32;
    arena.bytes(
        CLASS_CONSTRUCTOR_AT,
        &[0x48, 0x8B, 0x09, 0x48, 0x85, 0xC9, 0x0F, 0x85],
    );
    arena.bytes(CLASS_CONSTRUCTOR_AT + 8, &rel.to_le_bytes());

    // ProcessEvent: a vtable slot whose function contains `test edi, 0xB0` + context.
    arena.usize(VTABLE_AT + 60 * 8, arena.addr(CODE_AT));
    arena.bytes(
        CODE_AT + 0x10,
        &[0xf7, 0xff, 0xb0, 0, 0, 0, 0x00, 0x04, 0x00, 0x00],
    );

    World {
        arena,
        class_ci,
        func_ci,
        wide_ci,
        lazy_ci,
        ufunction: arena.addr(object(1)),
        lazy_function: arena.addr(lazy_at),
        process_event: arena.addr(CODE_AT),
    }
}

pub(super) fn null() -> *mut c_void {
    std::ptr::null_mut()
}
