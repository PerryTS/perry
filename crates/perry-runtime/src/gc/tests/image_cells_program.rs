//! IMMORTAL1 step 1: a program cell (CTEVAL's `perry_program` section) is a
//! root of a full collection or a moving rewrite iff it is remembered. Every
//! event that makes one need a visit remembers it where it happens: a
//! collectable child stored (any store path), a shape stamp onto a record that
//! needs a carrier, overflow storage linked in, the image's state at arming.
//! The realm keeps its walk (`gc::image_cells::root_cells`).
//!
//! Every clause of the contract has a twin here: it fails with the clause
//! knocked out and passes without the knockout.
use super::*;
use crate::value::addr_class::program_image;

#[repr(C, align(8))]
struct ProgramObjectFixture {
    gc: GcHeader,
    object: ObjectHeader,
    slots: [u64; 2],
}

/// Parked like the realm object cell (see `PARKED`) until a test takes it.
const fn program_object() -> ProgramObjectFixture {
    ProgramObjectFixture {
        gc: GcHeader {
            obj_type: PARKED,
            gc_flags: IMAGE_FLAGS,
            _reserved: OBJ_FLAG_PLAIN_ORDINARY,
            size: OBJECT_CELL,
        },
        object: ObjectHeader {
            class_id: 0,
            parent_class_id: ITERATOR_RESULT,
            meta: std::ptr::null_mut(),
        },
        slots: [crate::value::TAG_UNDEFINED, crate::value::TAG_FALSE],
    }
}

/// `[1]` with room for three more: pushes and fills stay in the cell.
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
static mut PROGRAM_OBJECT: ProgramObjectFixture = program_object();

#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_program"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryprog$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows")),
    unsafe(link_section = "perry_program")
)]
static mut PROGRAM_ARRAY: ProgramArrayFixture = program_array();

fn prog() -> *mut ProgramObjectFixture {
    std::ptr::addr_of_mut!(PROGRAM_OBJECT)
}
fn prog_user() -> usize {
    unsafe { std::ptr::addr_of_mut!((*prog()).object) as usize }
}
fn prog_header() -> *mut GcHeader {
    unsafe { std::ptr::addr_of_mut!((*prog()).gc) }
}
fn prog_done_slot() -> *mut u64 {
    unsafe { std::ptr::addr_of_mut!((*prog()).slots[1]) }
}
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

fn prog_get(name: &str) -> u64 {
    crate::object::js_object_get_field_by_name(prog_user() as *const ObjectHeader, key(name)).bits()
}
fn prog_set(name: &str, bits: u64) {
    crate::object::js_object_set_field_by_name(
        prog_user() as *mut ObjectHeader,
        key(name),
        f64::from_bits(bits),
    );
}

fn remembered(header: *mut GcHeader) -> bool {
    crate::gc::image_cells::image_cell_remembered(header)
}

fn is_program_header(header: *mut GcHeader) -> bool {
    program_image::contains(header as usize + GC_HEADER_SIZE)
}

/// Program cells a full trace visits as roots.
fn program_full_roots() -> usize {
    crate::gc::image_cells::full_trace_roots()
        .into_iter()
        .filter(|&h| is_program_header(h))
        .count()
}

/// Remembered program cells.
fn program_remembered() -> usize {
    crate::gc::image_cells::image_remembered_headers()
        .into_iter()
        .filter(|&h| is_program_header(h))
        .count()
}

/// The image plus a live program object `{value: 1, done: false}` on the
/// fixture's static image-keyed layout and a live program Array `[1]` of
/// capacity 4. Restored (parked) on drop, before the image forgets its set.
struct ProgramCells {
    _image: ImageFixture,
}

impl ProgramCells {
    fn take() -> Self {
        let image = ImageFixture::take();
        unsafe {
            *prog() = program_object();
            (*prog()).gc.obj_type = GC_TYPE_OBJECT;
            (*prog()).slots = [1.0f64.to_bits(), crate::value::TAG_FALSE];
            *arr() = program_array();
            (*arr()).gc.obj_type = GC_TYPE_ARRAY;
            (*arr()).slots[0] = 1.0f64.to_bits();
        }
        Self { _image: image }
    }
}

impl Drop for ProgramCells {
    fn drop(&mut self) {
        unsafe {
            *prog() = program_object();
            *arr() = program_array();
        }
    }
}

// ---------------------------------------------------------------------------
// The rule and its counter: full visits of program cells = remembered cells
// ---------------------------------------------------------------------------

#[test]
fn a_program_cell_is_a_full_trace_root_iff_it_is_remembered() {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    assert_eq!(program_full_roots(), 0, "an object on a static layout and an Array of numbers");
    crate::array::js_array_set_f64(arr_user(), 0, 2.0);
    prog_set("done", crate::value::TAG_TRUE);
    assert_eq!(program_full_roots(), 0, "number and boolean stores make no visit");
    assert_eq!(program_remembered(), 0);
    crate::array::js_array_set_jsvalue(arr_user(), 0, young_payload("element"));
    assert!(remembered(arr_header()), "a collectable element store remembers the Array");
    assert_eq!(program_full_roots(), 1);
    assert_eq!(program_full_roots(), program_remembered());
    for collector in [Collector::FullMarkSweep, Collector::EvacuatingMinor, Collector::BudgetedFull] {
        collect(collector);
        unsafe { assert_string_slot(arr_slot(0), "element") };
    }
    prog_set("done", young_payload("done"));
    assert_eq!(program_full_roots(), 2);
    assert_eq!(program_full_roots(), program_remembered());
}

#[test]
fn a_heap_child_in_a_program_cell_survives_every_collector() {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    for collector in EVERY_COLLECTOR {
        let payload = format!("program-{collector:?}");
        prog_set("done", young_payload(&payload));
        assert!(remembered(prog_header()));
        collect(collector);
        unsafe { assert_string_slot(prog_get("done"), &payload) };
        collect(collector);
        collect(Collector::FullMarkSweep);
        unsafe { assert_string_slot(prog_get("done"), &payload) };
        assert_eq!(prog_get("value"), 1.0f64.to_bits());
    }
}

// ---------------------------------------------------------------------------
// Twins: each clause fails with its knockout and passes without it
// ---------------------------------------------------------------------------

/// Store a young child into the program object with `clause` knocked out,
/// collect, and report whether the child is still a live object (asked of
/// the heap, never dereferenced).
fn program_child_survives(clause: u8, collector: Collector) -> bool {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    // A knockout loses the edge on purpose: its loss is the subject.
    let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
    let _knock = sabotage::Guard::arm(clause);
    prog_set("done", young_payload("program-child"));
    collect(collector);
    collect(Collector::FullMarkSweep);
    names_live_object(unsafe { *prog_done_slot() })
}

fn twin(clause: u8, collector: Collector) {
    assert!(
        !program_child_survives(clause, collector),
        "with clause {clause:#x} knocked out, {collector:?} should lose the program cell's child"
    );
    assert!(
        program_child_survives(0, collector),
        "without a knockout, {collector:?} keeps the program cell's child"
    );
}

#[test]
fn program_twin_barrier() {
    twin(sabotage::BARRIER, Collector::CopyingMinor);
    twin(sabotage::BARRIER, Collector::FullMarkSweep);
}

#[test]
fn program_twin_roots() {
    twin(sabotage::ROOTS, Collector::FullMarkSweep);
    twin(sabotage::ROOTS, Collector::BudgetedFull);
    twin(sabotage::ROOTS, Collector::BudgetedMinor);
}

#[test]
fn program_twin_copy() {
    twin(sabotage::COPY, Collector::CopyingMinor);
}

#[test]
fn program_twin_rewrite() {
    twin(sabotage::REWRITE, Collector::EvacuatingMinor);
}

/// A store made before lazy arming (#7187) records nothing; the arming
/// reconstruct finds the program cell.
fn program_store_before_arming_survives(knock: u8) -> bool {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    reset_barrier_arming_for_tests();
    let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
    let _knock = sabotage::Guard::arm(knock);
    prog_set("done", young_payload("before-arming"));
    assert!(!remembered(prog_header()), "an unarmed barrier records nothing");
    collect(Collector::CopyingMinor);
    collect(Collector::FullMarkSweep);
    names_live_object(unsafe { *prog_done_slot() })
}

#[test]
fn program_twin_reconstruct() {
    assert!(!program_store_before_arming_survives(sabotage::RECONSTRUCT));
    assert!(program_store_before_arming_survives(0));
}

unsafe extern "C" {
    fn js_object_set_prototype_of(obj: f64, proto: f64) -> f64;
}

/// A [[Prototype]] change: a new, dynamic record and no heap child stored
/// into the cell. Only the stamp's remember makes the full trace visit it.
fn reprototype_program_object() {
    let proto = crate::object::js_object_alloc(0, 1) as u64;
    unsafe {
        js_object_set_prototype_of(
            f64::from_bits(POINTER_TAG | prog_user() as u64),
            f64::from_bits(POINTER_TAG | proto),
        )
    };
    assert!(unsafe { (*prog()).object.meta.is_null() }, "no meta record: no child stored");
}

fn program_shape_survives(knock: u8) -> bool {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    let _knock = sabotage::Guard::arm(knock);
    reprototype_program_object();
    assert_eq!(remembered(prog_header()), knock == 0, "the stamp remembers the cell");
    collect(Collector::FullMarkSweep);
    collect(Collector::BudgetedFull);
    prog_get("value") == 1.0f64.to_bits()
}

#[test]
fn program_twin_dynamic_shape() {
    assert!(
        !program_shape_survives(sabotage::DYNAMIC),
        "with the shape selection knocked out, the program object's record should die"
    );
    assert!(program_shape_survives(0));
}

/// The image may hold a program cell on a dynamic record before arming (a
/// stamp made then is in the same state): the arming reconstruct remembers it.
fn program_shape_before_arming_survives(knock: u8) -> bool {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    reprototype_program_object();
    crate::gc::image_cells::forget_for_tests();
    reset_barrier_arming_for_tests();
    let _knock = sabotage::Guard::arm(knock);
    collect(Collector::CopyingMinor);
    assert_eq!(remembered(prog_header()), knock == 0, "the reconstruct remembers the cell");
    collect(Collector::FullMarkSweep);
    collect(Collector::FullMarkSweep);
    prog_get("value") == 1.0f64.to_bits()
}

#[test]
fn program_twin_reconstruct_dynamic_shape() {
    assert!(!program_shape_before_arming_survives(sabotage::RECONSTRUCT));
    assert!(program_shape_before_arming_survives(0));
}

// ---------------------------------------------------------------------------
// Key add, overflow link, Array store paths
// ---------------------------------------------------------------------------

#[test]
fn a_key_add_on_a_program_object_survives_forced_evacuation_and_full() {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    prog_set("n", 7.0f64.to_bits());
    assert!(
        remembered(prog_header()),
        "a primitive key add stamps a record that needs a carrier"
    );
    prog_set("extra", young_payload("extra"));
    for collector in [
        Collector::EvacuatingMinor,
        Collector::FullMarkSweep,
        Collector::EvacuatingMinor,
        Collector::BudgetedFull,
        Collector::CopyingMinor,
    ] {
        collect(collector);
        assert_eq!(prog_get("n"), 7.0f64.to_bits(), "after {collector:?}");
        unsafe { assert_string_slot(prog_get("extra"), "extra") };
        assert_eq!(prog_get("value"), 1.0f64.to_bits());
    }
}

/// Enough keys to link overflow storage into the cell (through its meta
/// record), with numbers only: no child is stored into the cell's own slots.
#[test]
fn overflow_storage_linked_into_a_program_object_survives_every_collector() {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    for i in 0..24 {
        prog_set(&format!("k{i}"), (i as f64).to_bits());
    }
    prog_set("s", young_payload("overflow-string"));
    assert!(
        unsafe { !(*prog()).object.meta.is_null() },
        "24 keys link a meta record and its overflow table"
    );
    assert!(remembered(prog_header()));
    for collector in EVERY_COLLECTOR {
        collect(collector);
        for i in 0..24 {
            assert_eq!(prog_get(&format!("k{i}")), (i as f64).to_bits(), "k{i} after {collector:?}");
        }
        unsafe { assert_string_slot(prog_get("s"), "overflow-string") };
        assert_eq!(prog_get("value"), 1.0f64.to_bits());
    }
}

fn array_path_keeps_child(op: impl FnOnce(u64), index: usize) {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    op(young_payload("array-path"));
    assert!(remembered(arr_header()), "the store path remembers the program Array");
    assert_eq!(
        unsafe { (*arr_header()).gc_flags } & GC_FLAG_FORWARDED,
        0,
        "the store stayed in the cell"
    );
    for collector in [
        Collector::CopyingMinor,
        Collector::EvacuatingMinor,
        Collector::FullMarkSweep,
        Collector::BudgetedFull,
    ] {
        collect(collector);
        unsafe { assert_string_slot(arr_slot(index), "array-path") };
    }
}

#[test]
fn a_push_within_capacity_into_a_program_array_is_remembered() {
    array_path_keeps_child(
        |bits| {
            let head = crate::array::js_array_push_jsvalue(arr_user(), bits);
            assert_eq!(head, arr_user(), "within capacity: no growth");
        },
        1,
    );
}

#[test]
fn an_element_store_into_a_program_array_is_remembered() {
    array_path_keeps_child(|bits| crate::array::js_array_set_jsvalue(arr_user(), 0, bits), 0);
}


/// Run `op` (a bulk write of a young string into the program Array) and
/// report whether the cell was remembered and the child survived every
/// collector.
fn bulk_write_keeps_child(op: impl FnOnce(u64), index: usize, expect_remembered: bool) -> bool {
    let _cells = ProgramCells::take();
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

// ---------------------------------------------------------------------------
// Image→image stores: extents first, no malloc-registry probe
// ---------------------------------------------------------------------------

#[test]
fn an_image_to_image_store_makes_no_malloc_probe_and_remembers_nothing() {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    let _ = crate::gc::image_cells::take_malloc_probes_for_tests();
    // A program cell naming another program cell, then a realm cell.
    crate::array::js_array_set_jsvalue(arr_user(), 0, POINTER_TAG | prog_user() as u64);
    crate::array::js_array_set_jsvalue(arr_user(), 0, POINTER_TAG | closure_user() as u64);
    prog_set("done", POINTER_TAG | arr_user() as u64);
    assert_eq!(crate::gc::image_cells::take_malloc_probes_for_tests(), 0);
    assert!(!remembered(arr_header()) && !remembered(prog_header()));
    // The twin: an ordinary data address outside every extent and arena is
    // what still pays the probe (and is no collectable child either).
    let counterfeit = unsafe { std::ptr::addr_of_mut!(COUNTERFEIT.object) } as u64;
    crate::array::js_array_set_jsvalue(arr_user(), 0, POINTER_TAG | counterfeit);
    assert_eq!(crate::gc::image_cells::take_malloc_probes_for_tests(), 1);
    assert!(!remembered(arr_header()));
    unsafe { (*arr()).slots[0] = 1.0f64.to_bits() };
}
