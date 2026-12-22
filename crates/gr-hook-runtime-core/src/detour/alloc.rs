//! Executable-page allocation for detour trampolines and relays.
//!
//! The hook site is patched with a 5-byte `E9 rel32` jump, so **whatever that jump lands on
//! must sit within ±2GB of the hook site**. That is the scarce resource: in a large game the
//! address space around the main module can be almost entirely reserved by the engine's own
//! allocator, and Hogwarts Legacy has been observed with *no* free region at all across the
//! whole ±2GB window.
//!
//! So this module searches the **full rel32 reach** rather than a conservative fraction of it,
//! and reports enough on failure to tell "the window really is full" apart from "the walk gave
//! up early". When it does come back empty, [`super::cave`] takes over.
//!
//! Only the small relay has to be near. The trampoline body holds relocated instructions and
//! jumps back through an absolute stub, so it is position-independent and falls back to
//! [`alloc_anywhere`] instead of competing for scarce nearby pages.

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::Memory::{
    VirtualAlloc, VirtualFree, VirtualProtect, VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT,
    MEM_FREE, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
    PAGE_PROTECTION_FLAGS,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};

/// Headroom kept under the rel32 limit so a jump displacement never sits on the boundary.
const REL32_SAFETY_MARGIN: usize = 1024 * 1024;

/// Candidate slots taken from each free region: the one nearest the target, plus the region's
/// two ends. Enough to survive a racing allocation without enumerating a 2GB region slot by slot.
const SLOTS_PER_REGION: usize = 3;

/// What the near search saw, in enough detail to act on without another round-trip to the user.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NearSearchReport {
    /// The window actually searched, after clamping to this process's valid address range.
    pub min_addr: usize,
    pub max_addr: usize,
    /// Regions the walk visited. **Zero here means the walk itself failed** — `VirtualQuery`
    /// refused the very first address — which is a different problem from a full address space.
    pub regions_visited: usize,
    /// Free regions among them, and the largest one seen.
    pub free_regions: usize,
    pub largest_free: usize,
    /// `GetLastError()` from the last `VirtualAlloc` that failed; 0 if none was attempted.
    /// `ERROR_DYNAMIC_CODE_BLOCKED` (1655) means the process forbids executable allocation
    /// outright, which no amount of searching can work around.
    pub last_alloc_error: u32,
}

impl std::fmt::Display for NearSearchReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "searched {:#x}..{:#x}, visited {} region(s), {} free, largest {} KiB, \
             last VirtualAlloc error {}",
            self.min_addr,
            self.max_addr,
            self.regions_visited,
            self.free_regions,
            self.largest_free / 1024,
            self.last_alloc_error
        )
    }
}

/// An owned RWX (later RX) allocation. Dropping it releases the reservation, which is why an
/// installed hook has to keep its trampoline alive for as long as the patch is in place.
pub(crate) struct Trampoline {
    ptr: *mut u8,
    size: usize,
}

impl Trampoline {
    pub fn ptr(&self) -> *mut u8 {
        self.ptr
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// Drop the write permission once the code has been written.
    pub fn make_rx(&self) -> bool {
        let mut old: PAGE_PROTECTION_FLAGS = 0;
        unsafe { VirtualProtect(self.ptr as _, self.size, PAGE_EXECUTE_READ, &mut old) != 0 }
    }
}

impl Drop for Trampoline {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // Size must be 0 for MEM_RELEASE — it frees the whole reservation.
            unsafe { VirtualFree(self.ptr as _, 0, MEM_RELEASE) };
        }
    }
}

impl std::fmt::Debug for Trampoline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trampoline")
            .field("ptr", &self.ptr)
            .field("size", &self.size)
            .finish()
    }
}

fn round_down(addr: usize, align: usize) -> usize {
    addr & !(align - 1)
}

fn round_up(addr: usize, align: usize) -> Option<usize> {
    addr.checked_add(align - 1).map(|a| round_down(a, align))
}

/// The window a rel32 jump from `target` can reach, clamped to the addresses this process may
/// actually use.
fn search_window(target: usize, size: usize, si: &SYSTEM_INFO) -> (usize, usize) {
    let reach = (i32::MAX as usize).saturating_sub(REL32_SAFETY_MARGIN.saturating_add(size));

    // Clamping to lpMinimumApplicationAddress matters: a saturating subtraction can otherwise
    // yield 0, and `VirtualAlloc(0, ..)` means "anywhere the OS likes" — which would silently
    // hand back a page outside rel32 range and defeat the whole search.
    let floor = si.lpMinimumApplicationAddress as usize;
    let ceiling = si.lpMaximumApplicationAddress as usize;

    let min_addr = target.saturating_sub(reach).max(floor);
    let max_addr = target
        .saturating_add(reach)
        .min(ceiling)
        .saturating_sub(size);

    (min_addr, max_addr.max(min_addr))
}

/// Granularity-aligned addresses inside one free region that could hold `size` bytes, nearest to
/// `target` first. At most [`SLOTS_PER_REGION`].
fn slots_in_region(
    region_start: usize,
    region_end: usize,
    target: usize,
    size: usize,
    granularity: usize,
    min_addr: usize,
    max_addr: usize,
) -> Vec<usize> {
    let Some(lowest) = round_up(region_start.max(min_addr), granularity) else {
        return Vec::new();
    };
    let highest_usable = region_end.saturating_sub(size).min(max_addr);
    if highest_usable < lowest {
        return Vec::new();
    }
    let highest = round_down(highest_usable, granularity);
    if highest < lowest {
        return Vec::new();
    }

    let nearest = round_down(target.clamp(lowest, highest), granularity).max(lowest);
    let mut slots = vec![nearest, lowest, highest];
    slots.sort_unstable();
    slots.dedup();
    slots.sort_by_key(|s| s.abs_diff(target));
    slots.truncate(SLOTS_PER_REGION);
    slots
}

fn commit_rwx(addr: usize, size: usize) -> Option<*mut u8> {
    let p = unsafe {
        VirtualAlloc(
            addr as _,
            size,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_EXECUTE_READWRITE,
        )
    };
    if p.is_null() {
        None
    } else {
        Some(p as *mut u8)
    }
}

/// Allocate `size` bytes of RWX memory within rel32 reach of `target`, nearest-first.
///
/// One straightforward linear pass over the window collects every usable slot; they are then
/// tried in order of distance from the target. Deliberately simple — a cleverer bidirectional
/// walk is harder to be sure of, and being sure is exactly what the failure report is for.
pub(crate) fn alloc_nearby(target: usize, size: usize) -> Result<Trampoline, NearSearchReport> {
    let mut si: SYSTEM_INFO = unsafe { std::mem::zeroed() };
    unsafe { GetSystemInfo(&mut si) };
    let granularity = (si.dwAllocationGranularity as usize).max(1);

    let (min_addr, max_addr) = search_window(target, size, &si);
    let mut report = NearSearchReport {
        min_addr,
        max_addr,
        ..Default::default()
    };

    if size == 0 {
        return Err(report);
    }

    let mut candidates: Vec<usize> = Vec::new();
    let mut addr = min_addr;

    while addr <= max_addr {
        let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let queried = unsafe {
            VirtualQuery(
                addr as _,
                &mut mbi,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if queried == 0 {
            break;
        }
        report.regions_visited += 1;

        let region_start = mbi.BaseAddress as usize;
        let region_end = region_start.saturating_add(mbi.RegionSize);

        if mbi.State == MEM_FREE {
            report.free_regions += 1;
            report.largest_free = report.largest_free.max(mbi.RegionSize);
            candidates.extend(slots_in_region(
                region_start,
                region_end,
                target,
                size,
                granularity,
                min_addr,
                max_addr,
            ));
        }

        // Always move strictly forward, whatever the region reported.
        let next = region_end.max(addr.saturating_add(granularity));
        if next <= addr {
            break;
        }
        addr = next;
    }

    candidates.sort_by_key(|slot| slot.abs_diff(target));
    candidates.dedup();

    for slot in candidates {
        match commit_rwx(slot, size) {
            Some(ptr) if (ptr as usize) == slot => return Ok(Trampoline { ptr, size }),
            Some(ptr) => {
                // Should not happen with an explicit base address, but never hand back a page
                // the rel32 jump cannot reach.
                unsafe { VirtualFree(ptr as _, 0, MEM_RELEASE) };
            }
            None => report.last_alloc_error = unsafe { GetLastError() },
        }
    }

    Err(report)
}

/// Allocate `size` bytes of RWX memory anywhere the OS likes.
///
/// Only sound for the trampoline body, whose jumps are all absolute — never for the relay the
/// hook site's rel32 jump points at.
pub(crate) fn alloc_anywhere(size: usize) -> Option<Trampoline> {
    if size == 0 {
        return None;
    }
    commit_rwx(0, size).map(|ptr| Trampoline { ptr, size })
}

/// Allocate the trampoline body: near the target if convenient, anywhere otherwise.
pub(crate) fn alloc_trampoline(target: usize, size: usize) -> Option<Trampoline> {
    alloc_nearby(target, size)
        .ok()
        .or_else(|| alloc_anywhere(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_system_info(min: usize, max: usize) -> SYSTEM_INFO {
        let mut si: SYSTEM_INFO = unsafe { std::mem::zeroed() };
        si.dwAllocationGranularity = 0x10000;
        si.lpMinimumApplicationAddress = min as _;
        si.lpMaximumApplicationAddress = max as _;
        si
    }

    fn probe_target() -> usize {
        (probe_target as fn() -> usize) as usize
    }

    #[test]
    fn window_spans_nearly_the_full_rel32_reach() {
        let si = fake_system_info(0x10000, 0x7fff_ffff_ffff);
        let target = 0x1_4000_0000usize;
        let (min, max) = search_window(target, 12, &si);

        assert!(target - min > 0x7000_0000, "min was {min:#x}");
        assert!(max - target > 0x7000_0000, "max was {max:#x}");
        assert!(target - min < 0x8000_0000);
        assert!(max - target < 0x8000_0000);
    }

    #[test]
    fn window_never_underflows_to_zero_for_a_low_target() {
        // A saturating subtraction would give 0 here, and VirtualAlloc(0, ..) means "anywhere".
        let si = fake_system_info(0x10000, 0x7fff_ffff_ffff);
        let (min, max) = search_window(0x20000, 12, &si);
        assert_eq!(min, 0x10000);
        assert!(max > min);
    }

    #[test]
    fn window_is_clamped_to_the_maximum_application_address() {
        let ceiling = 0x8000_0000usize;
        let si = fake_system_info(0x10000, ceiling);
        let (_, max) = search_window(0x7000_0000, 64, &si);
        assert!(max <= ceiling);
    }

    #[test]
    fn rounding_helpers_agree_on_granularity() {
        assert_eq!(round_down(0x1_2345, 0x10000), 0x1_0000);
        assert_eq!(round_up(0x1_2345, 0x10000), Some(0x2_0000));
        assert_eq!(round_up(0x2_0000, 0x10000), Some(0x2_0000));
        assert_eq!(round_up(usize::MAX, 0x10000), None);
    }

    #[test]
    fn region_slots_are_aligned_in_range_and_nearest_first() {
        let gran = 0x10000;
        let slots = slots_in_region(
            0x1_0000_0000,
            0x1_0100_0000,
            0x1_0080_0000,
            64,
            gran,
            0,
            usize::MAX,
        );
        assert!(!slots.is_empty());
        assert!(slots.len() <= SLOTS_PER_REGION);
        for &s in &slots {
            assert_eq!(s % gran, 0, "{s:#x} not granular");
            assert!(
                s >= 0x1_0000_0000 && s + 64 <= 0x1_0100_0000,
                "{s:#x} out of region"
            );
        }
        assert_eq!(slots[0], 0x1_0080_0000, "nearest to the target comes first");
    }

    #[test]
    fn region_too_small_for_the_request_yields_nothing() {
        // A 16-byte free region cannot host a 4096-byte allocation.
        let slots = slots_in_region(
            0x1_0000_0000,
            0x1_0000_0010,
            0x1_0000_0000,
            4096,
            0x10000,
            0,
            usize::MAX,
        );
        assert!(slots.is_empty());
    }

    #[test]
    fn region_outside_the_window_yields_nothing() {
        let slots = slots_in_region(
            0x2_0000_0000,
            0x2_0100_0000,
            0x1_0000_0000,
            64,
            0x10000,
            0,
            0x1_0000_0000,
        );
        assert!(slots.is_empty());
    }

    #[test]
    fn the_walk_actually_visits_regions() {
        // Guards the exact ambiguity the game logs raised: "0 free regions" only means the
        // address space is full if the walk ran at all. A zero visit count means a broken walk.
        let report =
            alloc_nearby(probe_target(), 1 << 40).expect_err("a 1TiB request cannot be satisfied");
        assert!(
            report.regions_visited > 0,
            "the walk visited nothing: {report}"
        );
    }

    #[test]
    fn allocates_near_its_own_code() {
        let target = probe_target();
        let tramp = alloc_nearby(target, 64).expect("no page within rel32 reach of our own code");
        let distance = (tramp.ptr() as usize).abs_diff(target);
        assert!(distance < i32::MAX as usize, "distance {distance:#x}");
        assert!(tramp.make_rx());
    }

    #[test]
    fn anywhere_allocation_is_writable_then_executable() {
        let tramp = alloc_anywhere(4096).expect("allocate anywhere");
        unsafe { std::ptr::write(tramp.ptr(), 0xC3) };
        assert!(tramp.make_rx());
        assert_eq!(tramp.size(), 4096);
    }

    #[test]
    fn zero_sized_requests_are_rejected() {
        assert!(alloc_anywhere(0).is_none());
        assert!(alloc_nearby(probe_target(), 0).is_err());
    }
}
