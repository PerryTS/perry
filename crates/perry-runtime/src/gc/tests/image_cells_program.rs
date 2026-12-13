//! A bulk slot rewrite (`fill`, `reverse`, a layout rebuild after raw slot
//! writes) of a program cell (CTEVAL's `perry_program` section) remembers the
//! cell: no collector traces an image cell, so a young child stored by a bulk
//! write is a root only once the barrier replay has remembered its parent.
//!
//! The clause has a twin: with `sabotage::BULK` knocked out (the old
//! old-generation-only gate) the cell is not remembered and the child is lost.
use super::*;

/// `[1]` with room for three more: a fill stays in the cell.
#[repr(C, align(8))]
struct ProgramArrayFixture {
    gc: GcHeader,
    array: crate::array::ArrayHeader,
    slots: [u64; 4],
}

const fn program_array() -> ProgramArrayFixture {
    ProgramArrayFixture {
        gc: GcHeader {
            obj_type: PARKED,
            gc_flags: IMAGE_FLAGS,
            _reserved: GC_LAYOUT_SIDE_MASK | GC_LAYOUT_ALL_POINTERS,
            size: (GC_HEADER_SIZE + std::mem::size_of::<crate::array::ArrayHeader>() + 32) as u32,
        },
        array: crate::array::ArrayHeader {
            length: 1,
            capacity: 4,
            named: std::ptr::null_mut(),
            ek_prefix: 0,
            ek_kind: 0,
        },
        slots: [crate::value::TAG_UNDEFINED; 4],
    }
}

#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_program"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryprog$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows")),
    unsafe(link_section = "perry_program")
)]
static mut PROGRAM_ARRAY: ProgramArrayFixture = program_array();

fn arr() -> *mut ProgramArrayFixture {
    std::ptr::addr_of_mut!(PROGRAM_ARRAY)
}
fn arr_user() -> *mut crate::array::ArrayHeader {
    unsafe { std::ptr::addr_of_mut!((*arr()).array) }
}
fn arr_header() -> *mut GcHeader {
    unsafe { std::ptr::addr_of_mut!((*arr()).gc) }
}
fn arr_slot(i: usize) -> u64 {
    unsafe { (*arr()).slots[i] }
}

fn remembered(header: *mut GcHeader) -> bool {
    crate::gc::image_cells::image_cell_remembered(header)
}

/// The image plus a live program Array `[1]` of capacity 4. Restored (parked)
/// on drop, before the image forgets its set.
struct ProgramArray {
    _image: ImageFixture,
}

impl ProgramArray {
    fn take() -> Self {
        let image = ImageFixture::take();
        unsafe {
            *arr() = program_array();
            (*arr()).gc.obj_type = GC_TYPE_ARRAY;
            (*arr()).slots[0] = 1.0f64.to_bits();
        }
        Self { _image: image }
    }
}

impl Drop for ProgramArray {
    fn drop(&mut self) {
        unsafe { *arr() = program_array() };
    }
}

/// Run `op` (a bulk write of a young string into the program Array) and
/// report whether the cell was remembered and the child survived every
/// collector.
fn bulk_write_keeps_child(op: impl FnOnce(u64), index: usize, expect_remembered: bool) -> bool {
    let _cells = ProgramArray::take();
    let _quiet = quiet();
    let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
    op(young_payload("bulk-path"));
    let is_remembered = remembered(arr_header());
    assert_eq!(is_remembered, expect_remembered, "remembered after the bulk write");
    assert_eq!(
        unsafe { (*arr_header()).gc_flags } & GC_FLAG_FORWARDED,
        0,
        "the write stayed in the cell"
    );
    if !is_remembered {
        return false;
    }
    for collector in [
        Collector::CopyingMinor,
        Collector::EvacuatingMinor,
        Collector::FullMarkSweep,
        Collector::BudgetedFull,
    ] {
        collect(collector);
        unsafe { assert_string_slot(arr_slot(index), "bulk-path") };
    }
    true
}

fn fill_program_array(bits: u64) {
    crate::array::js_array_fill(arr_user(), f64::from_bits(bits));
}

#[test]
fn a_fill_of_a_program_array_is_remembered() {
    assert!(bulk_write_keeps_child(fill_program_array, 0, true));
}

#[test]
fn knockout_the_bulk_gate_loses_the_child_of_a_fill() {
    let _knock = sabotage::BulkGuard::arm();
    assert!(!bulk_write_keeps_child(fill_program_array, 0, false));
}
