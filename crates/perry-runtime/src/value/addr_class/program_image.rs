//! The program image (CTEVAL): the cells a module init left when the compiler
//! ran it at build time, in their own writable linker section,
//! `perry_program`. A cell is a program cell exactly when its header lies in
//! that section; there is no header bit and no table.
//!
//! Program cells are immortal and never move, like realm cells, but they are
//! not static: they are the primary agent's module values, written by the
//! program after the image (a store, a key add, an Array that grows past its
//! capacity into a forwarding stub, `gc::image_cells::install_image_forwarding`).
//! So they are NOT realm cells: [`super::realm::is_image_object`] and
//! [`super::realm::for_each_cell`] keep meaning "static, immutable, shared by
//! every agent", and nothing that consumes that meaning (a worker's realm copy,
//! canonical key lists, seeds) ever sees a program cell. A worker agent never
//! reaches a program cell: CTEVAL images no program that may start an agent
//! (the driver's gate), and a worker evaluates its modules itself.
//!
//! The collector treats them as image cells (`gc::image_cells` walks both
//! sections; the barrier's image arm and header admission test both).
//! Bounds come from the linker, under the same schemes as `perry_realm`.
use super::*;

// Always create the section (see `realm.rs`): one zero word, stepped over by
// the walk like the linker's padding between cells.
#[cfg(any(target_vendor = "apple", target_os = "windows", target_family = "wasm"))]
#[used(linker)]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__DATA,__perry_program")
)]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryprog$m"))]
#[cfg_attr(target_family = "wasm", unsafe(link_section = "perry_program"))]
static mut PROGRAM_SECTION_SENTINEL: [u64; 1] = [0];

// ELF: the image unit ties each program cell to its module's attach flag
// (SHF_LINK_ORDER), so the sentinel is tied too, to its owner, for the same
// GNU ld < 2.36 reason `realm.rs` gives.
#[cfg(not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")))]
std::arch::global_asm!(
    ".pushsection .rodata.perry_program_section_owner,\"aR\",%progbits",
    ".globl perry_program_section_owner",
    ".hidden perry_program_section_owner",
    "perry_program_section_owner:",
    ".byte 0",
    ".popsection",
    ".pushsection perry_program,\"awo\",%progbits,perry_program_section_owner",
    ".p2align 3",
    ".zero 8",
    ".popsection",
);

#[cfg(not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")))]
unsafe extern "C" {
    /// The sentinel's owner (the assembly above).
    static perry_program_section_owner: u8;
}

#[cfg(target_os = "windows")]
#[used(linker)]
#[unsafe(link_section = ".perryprog$a")]
static mut PROGRAM_START: [u64; 1] = [0];
#[cfg(target_os = "windows")]
#[used(linker)]
#[unsafe(link_section = ".perryprog$z")]
static mut PROGRAM_END: [u64; 1] = [0];

/// `[start, end)` of the program section: every program cell's header lies in it.
#[inline]
pub(crate) fn bounds() -> (usize, usize) {
    #[cfg(any(target_vendor = "apple", target_os = "windows", target_family = "wasm"))]
    std::hint::black_box(std::ptr::addr_of!(PROGRAM_SECTION_SENTINEL));
    #[cfg(not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")))]
    std::hint::black_box(std::ptr::addr_of!(perry_program_section_owner));
    #[cfg(target_vendor = "apple")]
    {
        unsafe extern "C" {
            #[link_name = "\u{1}section$start$__DATA$__perry_program"]
            static START: u8;
            #[link_name = "\u{1}section$end$__DATA$__perry_program"]
            static END: u8;
        }
        (
            std::ptr::addr_of!(START) as usize,
            std::ptr::addr_of!(END) as usize,
        )
    }
    #[cfg(target_os = "windows")]
    {
        (
            std::ptr::addr_of!(PROGRAM_START) as usize + 8,
            std::ptr::addr_of!(PROGRAM_END) as usize,
        )
    }
    #[cfg(not(any(target_vendor = "apple", target_os = "windows")))]
    {
        unsafe extern "C" {
            static __start_perry_program: u8;
            static __stop_perry_program: u8;
        }
        (
            std::ptr::addr_of!(__start_perry_program) as usize,
            std::ptr::addr_of!(__stop_perry_program) as usize,
        )
    }
}

/// Is `addr` (a user address, `header + GC_HEADER_SIZE`) inside the program
/// image? A range test on the header address: no load, no header bit.
#[inline]
pub(crate) fn contains(addr: usize) -> bool {
    let (start, end) = bounds();
    let header = addr.wrapping_sub(GC_HEADER_SIZE);
    header >= start && header < end
}

/// A well-formed program cell header at `header_addr`: a known GC type, the
/// image flags and no allocator flag, a size that is a multiple of eight and
/// ends inside the section. A plain Array cell may also be forwarded: it grew
/// past its capacity and is now an immortal stub naming its live head. Its
/// size and type stay, so the walk steps over it like any cell.
#[inline]
unsafe fn cell_header_is_well_formed(header_addr: usize, end: usize) -> bool {
    use super::realm::IMAGE_CELL_FLAGS;
    let gc = &*(header_addr as *const GcHeader);
    let size = gc.size as usize;
    let flags =
        gc.gc_flags & (IMAGE_CELL_FLAGS | crate::gc::GC_FLAG_ARENA | crate::gc::GC_FLAG_FORWARDED);
    crate::gc::gc_type_is_known(gc.obj_type)
        && (flags == IMAGE_CELL_FLAGS
            || (flags == IMAGE_CELL_FLAGS | crate::gc::GC_FLAG_FORWARDED
                && crate::gc_type_is_array!(gc.obj_type)))
        && size >= GC_HEADER_SIZE
        && size % 8 == 0
        && header_addr
            .checked_add(size)
            .is_some_and(|cell_end| cell_end <= end)
}

/// The header of the program cell whose user address is `addr`, or `None`.
/// The same structural proof as [`super::realm::header`].
#[cold]
#[inline(never)]
pub(crate) unsafe fn header(addr: usize) -> Option<std::ptr::NonNull<GcHeader>> {
    let (start, end) = bounds();
    let header_addr = addr.checked_sub(GC_HEADER_SIZE)?;
    if header_addr < start || header_addr >= end || addr % 8 != 0 {
        return None;
    }
    if !cell_header_is_well_formed(header_addr, end) {
        return None;
    }
    std::ptr::NonNull::new(header_addr as *mut GcHeader)
}

/// Visit every program cell in address order, forwarded stubs included (the
/// collector's image walk needs their forwarding words). Laid out like the
/// realm section; a malformed header is a producer bug and stops the walk.
#[inline(never)]
pub(crate) fn for_each_cell(visit: &mut dyn FnMut(*mut GcHeader)) {
    let (start, end) = bounds();
    let mut at = (start + 7) & !7;
    while at + GC_HEADER_SIZE <= end {
        // SAFETY: `at` is 8-aligned and inside the mapped section.
        let word = unsafe { std::ptr::read(at as *const u64) };
        if word == 0 {
            at += 8;
            continue;
        }
        if !unsafe { cell_header_is_well_formed(at, end) } {
            debug_assert!(false, "malformed program image cell at {at:#x}: {word:#x}");
            return;
        }
        let size = unsafe { (*(at as *const GcHeader)).size as usize };
        visit(at as *mut GcHeader);
        at += size;
    }
}
