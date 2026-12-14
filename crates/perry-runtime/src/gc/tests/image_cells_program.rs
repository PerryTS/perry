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
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__DATA,__perry_program")
)]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryprog$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows")),
    unsafe(link_section = "perry_program")
)]
static mut PROGRAM_OBJECT: ProgramObjectFixture = program_object();

#[used]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__DATA,__perry_program")
)]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryprog$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows")),
    unsafe(link_section = "perry_program")
)]
static mut PROGRAM_ARRAY: ProgramArrayFixture = program_array();

/// A program function cell like the realm's: CTEVAL images closures too.
#[repr(C, align(8))]
struct ProgramClosureFixture {
    gc: GcHeader,
    closure: ClosureHeader,
}

const fn program_closure() -> ProgramClosureFixture {
    ProgramClosureFixture {
        gc: GcHeader {
            obj_type: PARKED,
            gc_flags: IMAGE_FLAGS,
            _reserved: GC_LAYOUT_POINTER_FREE,
            size: CLOSURE_CELL,
        },
        closure: ClosureHeader {
            capture_count: 0,
            shape_id: LayoutWord(crate::codegen_abi::FUNCTION_LAYOUT_WORD),
            info: &crate::value::addr_class::realm::perry_realm_fixture_info,
            props: std::ptr::null_mut(),
        },
    }
}

#[used]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__DATA,__perry_program")
)]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryprog$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows")),
    unsafe(link_section = "perry_program")
)]
static mut PROGRAM_CLOSURE: ProgramClosureFixture = program_closure();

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
fn fn_cell() -> *mut ProgramClosureFixture {
    std::ptr::addr_of_mut!(PROGRAM_CLOSURE)
}
fn fn_user() -> usize {
    unsafe { std::ptr::addr_of_mut!((*fn_cell()).closure) as usize }
}
fn fn_header() -> *mut GcHeader {
    unsafe { std::ptr::addr_of_mut!((*fn_cell()).gc) }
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
            *fn_cell() = program_closure();
            (*fn_cell()).gc.obj_type = GC_TYPE_CLOSURE;
        }
        Self { _image: image }
    }
}

impl Drop for ProgramCells {
    fn drop(&mut self) {
        unsafe {
            *prog() = program_object();
            *arr() = program_array();
            *fn_cell() = program_closure();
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
    assert_eq!(
        program_full_roots(),
        0,
        "an object on a static layout and an Array of numbers"
    );
    crate::array::js_array_set_f64(arr_user(), 0, 2.0);
    prog_set("done", crate::value::TAG_TRUE);
    assert_eq!(
        program_full_roots(),
        0,
        "number and boolean stores make no visit"
    );
    assert_eq!(program_remembered(), 0);
    crate::array::js_array_set_jsvalue(arr_user(), 0, young_payload("element"));
    assert!(
        remembered(arr_header()),
        "a collectable element store remembers the Array"
    );
    assert_eq!(program_full_roots(), 1);
    assert_eq!(program_full_roots(), program_remembered());
    for collector in [
        Collector::FullMarkSweep,
        Collector::EvacuatingMinor,
        Collector::BudgetedFull,
    ] {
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
    assert!(
        !remembered(prog_header()),
        "an unarmed barrier records nothing"
    );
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
    assert!(
        unsafe { (*prog()).object.meta.is_null() },
        "no meta record: no child stored"
    );
}

fn program_shape_survives(knock: u8) -> bool {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    let _knock = sabotage::Guard::arm(knock);
    reprototype_program_object();
    assert_eq!(
        remembered(prog_header()),
        knock == 0,
        "the stamp remembers the cell"
    );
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
    assert_eq!(
        remembered(prog_header()),
        knock == 0,
        "the reconstruct remembers the cell"
    );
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
            assert_eq!(
                prog_get(&format!("k{i}")),
                (i as f64).to_bits(),
                "k{i} after {collector:?}"
            );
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
    assert!(
        remembered(arr_header()),
        "the store path remembers the program Array"
    );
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
    array_path_keeps_child(
        |bits| crate::array::js_array_set_jsvalue(arr_user(), 0, bits),
        0,
    );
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
    assert_eq!(
        is_remembered, expect_remembered,
        "remembered after the bulk write"
    );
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

// ---------------------------------------------------------------------------
// Closures: a full trace never reaches a closure's shape keys through it
// ---------------------------------------------------------------------------

/// A program closure gains own properties after the image: a young object
/// under a new key, then a number under another. The predicate admits only
/// objects (`program_cell_shape_needs_visit`): the closure needs no shape
/// visit, because its keyed Function shape is an external carrier the shape
/// table roots and its values and keys live in its bag, whose barriered
/// install remembers the cell.
#[test]
fn an_own_property_on_a_program_closure_survives_forced_evacuation_and_full() {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    let f = fn_user();
    assert!(
        crate::closure::is_closure_ptr(f),
        "premise: the program cell is a function"
    );
    let extra = crate::object::js_object_alloc(0, 1);
    assert!(
        crate::arena::pointer_in_nursery(extra as usize),
        "premise: the value is young"
    );
    crate::object::js_object_set_field_by_name(
        extra,
        key("tag"),
        f64::from_bits(young_payload("fn-extra")),
    );
    crate::closure::closure_set_dynamic_prop(
        f,
        "extra",
        f64::from_bits(POINTER_TAG | extra as u64),
    );
    crate::closure::closure_set_dynamic_prop(f, "n", 7.0);
    assert!(
        remembered(fn_header()),
        "the bag install remembers the closure"
    );
    let check = |when: &str| unsafe {
        assert_eq!(
            crate::closure::props::bag_own_key_names(f),
            ["length", "name", "extra", "n"],
            "own keys {when}"
        );
        let id = (*(f as *const ClosureHeader)).shape_id;
        let record =
            crate::object::shapes::shape_record_of_receiver(id.0).expect("a keyed Function shape");
        assert!(
            record.is_static_record(),
            "the keyed Function shape is an external carrier {when}"
        );
        let bag = crate::closure::props::shape_record(f).expect("the bag has a record");
        assert_eq!(
            record.keys(),
            bag.keys(),
            "the closure's keys are its bag's {when}"
        );
        let keys = record.keys() as usize;
        assert!(
            heap_objects().contains(&keys)
                || crate::value::addr_class::realm::is_image_object(keys),
            "the key list is live {when}"
        );
        assert_eq!(
            crate::closure::closure_get_dynamic_prop(f, "n").to_bits(),
            7.0f64.to_bits(),
            "{when}"
        );
        let value = crate::closure::closure_get_dynamic_prop(f, "extra").to_bits();
        assert_eq!(value & TAG_MASK, POINTER_TAG, "fn.extra {when}");
        let tag = crate::object::js_object_get_field_by_name(
            (value & POINTER_MASK) as *const ObjectHeader,
            key("tag"),
        );
        assert_string_slot(tag.bits(), "fn-extra");
    };
    check("before any collection");
    for collector in [
        Collector::EvacuatingMinor,
        Collector::FullMarkSweep,
        Collector::EvacuatingMinor,
        Collector::BudgetedFull,
        Collector::CopyingMinor,
        Collector::FullMarkSweep,
    ] {
        collect(collector);
        check(&format!("after {collector:?}"));
    }
}

// ---------------------------------------------------------------------------
// A restamp inside an open sliced full, after the root cells were taken
// ---------------------------------------------------------------------------

/// What the twins drop around the stamp.
#[derive(Clone, Copy, Default)]
struct RestampKnock {
    /// `note_shape_carrier_candidate` (the young-keys carrier log).
    carrier_candidate: bool,
    /// The stamp funnel's SATB pre-store of the record's keys word.
    satb: bool,
    /// The restamp remember (`note_program_cell_restamped`), knocked through
    /// the shape selection it asks (`sabotage::DYNAMIC`).
    remember: bool,
}

struct Restamp {
    remembered: bool,
    marked_at_sweep_entry: bool,
    keys_live_after: bool,
}

fn is_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

fn budgeted_phase() -> u32 {
    let mut out = JsGcStepResult::default();
    js_gc_step_status(&mut out);
    out.phase
}

fn budgeted_step() {
    let mut out = JsGcStepResult::default();
    js_gc_step_work_units(1, &mut out);
}

/// An old two-key keys array nothing but the caller names.
unsafe fn old_unreferenced_keys_array() -> *mut crate::array::ArrayHeader {
    let arr = crate::array::js_array_alloc(2);
    let elements =
        crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader) as *mut u64;
    for (i, name) in ["imm_restamp_a", "imm_restamp_b"].into_iter().enumerate() {
        elements.add(i).write(young_payload(name));
    }
    (*arr).length = 2;
    let root = Box::into_raw(Box::new(ptr_bits(arr as usize)));
    js_gc_register_global_root(root as i64);
    promote_young_space_for_tests();
    let arr = (*root & POINTER_MASK) as *mut crate::array::ArrayHeader;
    *root = 1.0f64.to_bits();
    assert!(
        !crate::arena::pointer_in_nursery(arr as usize),
        "premise: the keys array is old"
    );
    arr
}

/// An open budgeted full takes its root cells (the program Array, remembered
/// for an old sentinel; the program object is not remembered). While the
/// full still marks, the program object moves onto a record whose keys are
/// an old heap array nothing else names. The verdict is the keys array's
/// mark at sweep entry, then its liveness after the cycle.
fn restamp_in_open_full(knock: RestampKnock) -> Restamp {
    let _cells = ProgramCells::take();
    let _quiet = quiet();
    let _roots = ShadowAndGlobalRootResetGuard;
    reset_global_roots();
    let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
    unsafe {
        let keys = old_unreferenced_keys_array();
        let (sentinel, _) = alloc_old_test_object(0);
        crate::array::js_array_set_jsvalue(arr_user(), 0, ptr_bits(sentinel as usize));
        assert!(
            remembered(arr_header()),
            "premise: the program Array is a root cell"
        );
        assert!(
            !remembered(prog_header()),
            "premise: the program object is not"
        );
        // A long old chain keeps the cycle marking while the stamp lands.
        let mut next = 1.0f64.to_bits();
        let mut tail = 0usize;
        for i in 0..256 {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
            if i == 0 {
                tail = c as usize;
            }
        }
        let chain_root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(chain_root as i64);

        let old_in_use = crate::arena::old_gen_in_use_bytes();
        GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(old_in_use));
        GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
        let mut out = JsGcStepResult::default();
        assert_eq!(js_gc_step_work_units(1, &mut out), JS_GC_STEP_STATUS_ACTIVE);
        assert_eq!(out.collection_kind, GcCollectionKind::Full.ffi_code());
        for _ in 0..100_000 {
            if satb_marking() && is_marked(sentinel as usize) {
                break;
            }
            budgeted_step();
        }
        assert!(
            satb_marking() && is_marked(sentinel as usize) && !is_marked(tail),
            "premise: the root cells were taken and the full still marks"
        );
        assert!(
            !is_marked(keys as usize),
            "premise: nothing marked names the keys array"
        );

        {
            let _candidate = knock
                .carrier_candidate
                .then(crate::object::shapes::TestShapeYoungLogSuppression::new);
            let _remember = knock
                .remember
                .then(|| sabotage::Guard::arm(sabotage::DYNAMIC));
            crate::gc::barrier::satb::SATB_LOG_SABOTAGED.with(|s| s.set(knock.satb));
            crate::object::shapes::stamp_object_shape(prog_user() as *mut ObjectHeader, keys, 2, 2);
            crate::gc::barrier::satb::SATB_LOG_SABOTAGED.with(|s| s.set(false));
        }
        let stamped =
            crate::object::shapes::object_shape_descriptor(prog_user() as *mut ObjectHeader)
                .expect("the stamp published a descriptor");
        assert_eq!(
            stamped.keys, keys as u64,
            "premise: the program object carries the keys"
        );
        let is_remembered = remembered(prog_header());

        let sweep = GcCyclePhase::Sweep.ffi_code();
        for _ in 0..1_000_000 {
            if budgeted_phase() == sweep || !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        assert_eq!(
            budgeted_phase(),
            sweep,
            "premise: the full reached its sweep"
        );
        let marked_at_sweep_entry = is_marked(keys as usize);
        complete_budgeted_gc_cycle();
        let keys_live_after = heap_objects().contains(&(keys as usize));
        drop(Box::from_raw(chain_root));
        Restamp {
            remembered: is_remembered,
            marked_at_sweep_entry,
            keys_live_after,
        }
    }
}

#[test]
fn a_restamp_in_an_open_full_keeps_the_new_keys_through_the_sweep() {
    let r = restamp_in_open_full(RestampKnock::default());
    assert!(r.remembered, "the stamp remembers the program object");
    assert!(
        r.marked_at_sweep_entry,
        "the new keys are marked at sweep entry"
    );
    assert!(r.keys_live_after);
}

/// The twins. Two clauses each keep the new keys through this full: the
/// stamp's SATB pre-store, and its remember (the remark's root cells include
/// the cell, whose visit emits the keys edge). The young-keys carrier log is
/// a minor's clause, and the old-carrier note the stamp still makes does not
/// cover this cycle: with both clauses dropped the sweep frees the keys, so
/// the fixture bites.
/// The SATB pre-store and the remember each keep the keys alone (deliberate
/// redundancy); only dropping both loses them.
#[test]
fn restamp_twins() {
    let kept = |r: &Restamp| r.marked_at_sweep_entry && r.keys_live_after;
    let r = restamp_in_open_full(RestampKnock {
        carrier_candidate: true,
        ..Default::default()
    });
    assert!(
        r.remembered && kept(&r),
        "the carrier candidate log dropped"
    );
    let r = restamp_in_open_full(RestampKnock {
        satb: true,
        ..Default::default()
    });
    assert!(
        r.remembered && kept(&r),
        "the remember alone keeps the keys"
    );
    let r = restamp_in_open_full(RestampKnock {
        remember: true,
        ..Default::default()
    });
    assert!(
        !r.remembered && kept(&r),
        "the SATB pre-store alone keeps the keys"
    );
    let r = restamp_in_open_full(RestampKnock {
        satb: true,
        remember: true,
        ..Default::default()
    });
    assert!(!r.remembered, "premise: the remember is knocked out");
    assert!(
        !r.marked_at_sweep_entry && !r.keys_live_after,
        "with the SATB pre-store and the remember dropped the sweep should free the keys"
    );
}
