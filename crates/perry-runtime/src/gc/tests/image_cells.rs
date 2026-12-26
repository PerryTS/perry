//! WRT step 1: GC-headed objects in the realm image (`perry_realm`,
//! DESIGN §2.3, decision §7.1).
//!
//! A static image in the section holds one function cell and one object cell
//! on the ITERATOR_RESULT layout (`{value, done}`), whose `value` slot names
//! the function cell: the shape of what codegen emits for a realm. The tests
//! drive the real store paths and every collector. Each clause of the
//! contract has a knockout (`gc::image_cells::sabotage`) and a test that shows
//! the failure the clause prevents.
#![cfg(target_pointer_width = "64")]
use super::support::*;
use crate::closure::ClosureHeader;
use crate::codegen_abi::LayoutWord;
use crate::gc::image_cells::sabotage;
use crate::gc::*;
use crate::object::ObjectHeader;

#[repr(C, align(8))]
struct RealmFixture {
    closure_gc: GcHeader,
    closure: ClosureHeader,
    object_gc: GcHeader,
    object: ObjectHeader,
    slots: [u64; 2],
}

const IMAGE_FLAGS: u8 = GC_FLAG_MARKED | GC_FLAG_PINNED;
/// The object cell's kind while no test holds the image: a pointer-free leaf
/// of the same size. Every full trace in this test binary visits every image
/// cell, and a live object cell would keep its layout's keys array alive in
/// tests that never touch the image (the byte-exact pacing tests noticed).
const PARKED: u8 = GC_TYPE_BIGINT;
const ITERATOR_RESULT: u32 = crate::codegen_abi::native_layout_word("ITERATOR_RESULT", 0);
const CLOSURE_CELL: u32 = (GC_HEADER_SIZE + std::mem::size_of::<ClosureHeader>()) as u32;
const OBJECT_CELL: u32 = (GC_HEADER_SIZE + std::mem::size_of::<ObjectHeader>() + 16) as u32;

const fn fixture() -> RealmFixture {
    RealmFixture {
        closure_gc: GcHeader {
            obj_type: GC_TYPE_CLOSURE,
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
        // Parked until a test takes the image (`ImageFixture`): see `PARKED`.
        object_gc: GcHeader {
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
        // `value` is linked to the function cell by `reset_image` (a Rust
        // initializer cannot tag an address); codegen emits it at link time.
        slots: [crate::value::TAG_UNDEFINED, crate::value::TAG_FALSE],
    }
}

#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_realm"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryrealm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows")),
    unsafe(link_section = "perry_realm")
)]
static mut FIXTURE: RealmFixture = fixture();

/// The `{value, done}` key list codegen emits into a program's realm for
/// ITERATOR_RESULT (`emit_image_key_list`: no attributes, key words filled
/// at bind). perry-runtime's own test definition carries no list (DESIGN
/// 3.2 item 10), so these tests hand it this one, as they hand-build the
/// realm cells above.
#[repr(C, align(8))]
struct KeyListFixture {
    gc: GcHeader,
    array: crate::array::ArrayHeader,
    slots: [u64; 2],
}

#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_realm"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryrealm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows")),
    unsafe(link_section = "perry_realm")
)]
static mut KEY_LIST: KeyListFixture = KeyListFixture {
    gc: GcHeader {
        obj_type: GC_TYPE_ARRAY,
        gc_flags: crate::value::addr_class::realm::IMAGE_CELL_FLAGS | GC_FLAG_SHAPE_SHARED,
        _reserved: GC_LAYOUT_SIDE_MASK | GC_LAYOUT_ALL_POINTERS,
        size: (GC_HEADER_SIZE + std::mem::size_of::<crate::array::ArrayHeader>() + 16) as u32,
    },
    array: crate::array::ArrayHeader {
        length: 2,
        capacity: 2,
        named: std::ptr::null_mut(),
        ek_prefix: 0,
        ek_kind: 0,
    },
    slots: [crate::value::TAG_UNDEFINED; 2],
};

/// Point the fixture layout at [`KEY_LIST`] before its first birth.
fn link_fixture_key_list() {
    unsafe {
        let desc = crate::object::runtime_layouts::ITERATOR_RESULT::desc();
        if !(*desc).image_keys.is_null() {
            return;
        }
        let keys = std::slice::from_raw_parts((*desc).keys, (*desc).key_count as usize);
        assert_eq!(keys.len(), 2);
        let list = std::ptr::addr_of_mut!(KEY_LIST);
        for (i, key) in keys.iter().enumerate() {
            assert_eq!((*key.atom).kind, crate::codegen_abi::ATOM_KIND_STRING);
            (*list).slots[i] =
                crate::value::JSValue::string_ptr((*key.atom).string.cast_mut()).bits();
        }
        (*desc).image_keys = std::ptr::addr_of_mut!((*list).array);
    }
}

/// The same bytes in ordinary data: a header bit could not tell them apart.
#[used]
static mut COUNTERFEIT: RealmFixture = fixture();

fn image() -> *mut RealmFixture {
    std::ptr::addr_of_mut!(FIXTURE)
}
fn closure_user() -> usize {
    unsafe { std::ptr::addr_of_mut!((*image()).closure) as usize }
}
fn object_user() -> usize {
    unsafe { std::ptr::addr_of_mut!((*image()).object) as usize }
}
fn object_header() -> *mut GcHeader {
    unsafe { std::ptr::addr_of_mut!((*image()).object_gc) }
}
fn done_slot() -> *mut u64 {
    unsafe { std::ptr::addr_of_mut!((*image()).slots[1]) }
}

fn reset_image() {
    unsafe {
        let f = image();
        (*f).object_gc._reserved = OBJ_FLAG_PLAIN_ORDINARY;
        (*f).closure_gc._reserved = GC_LAYOUT_POINTER_FREE;
        (*f).object.parent_class_id = ITERATOR_RESULT;
        (*f).object.meta = std::ptr::null_mut();
        (*f).slots = [POINTER_TAG | closure_user() as u64, crate::value::TAG_FALSE];
        (*f).closure.props = std::ptr::null_mut();
        (*f).closure.shape_id = LayoutWord(crate::codegen_abi::FUNCTION_LAYOUT_WORD);
    }
}

static IMAGE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// One test's hold on the process-wide image: serialized, and restored before
/// and after, because every test binary's verifiers walk these cells.
struct ImageFixture {
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl ImageFixture {
    fn take() -> Self {
        let lock = IMAGE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::test_support::bootstrap_test_thread();
        reset_image();
        link_fixture_key_list();
        crate::value::addr_class::realm::install_fixture_layout();
        unsafe { (*object_header()).obj_type = GC_TYPE_OBJECT };
        crate::gc::image_cells::hold_image_for_tests(true);
        crate::gc::image_cells::forget_for_tests();
        Self { _lock: lock }
    }
}

impl Drop for ImageFixture {
    fn drop(&mut self) {
        reset_image();
        unsafe { (*object_header()).obj_type = PARKED };
        crate::gc::image_cells::hold_image_for_tests(false);
        crate::gc::image_cells::forget_for_tests();
    }
}

fn key(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}
fn get(name: &str) -> u64 {
    crate::object::js_object_get_field_by_name(object_user() as *const ObjectHeader, key(name))
        .bits()
}
fn set(name: &str, bits: u64) {
    crate::object::js_object_set_field_by_name(
        object_user() as *mut ObjectHeader,
        key(name),
        f64::from_bits(bits),
    );
}
fn call_value() -> f64 {
    let bits = get("value");
    assert_eq!(
        bits & TAG_MASK,
        POINTER_TAG,
        "value must be a function object"
    );
    crate::closure::js_closure_call0(
        (bits & POINTER_MASK) as *const ClosureHeader,
        crate::closure::plain_call_receiver(),
    )
}

/// A young string with known bytes, reachable only through what the test
/// stores (the conservative scan is off in these tests).
fn young_payload(tag: &str) -> u64 {
    string_bits(crate::string::js_string_from_bytes(tag.as_ptr(), tag.len() as u32) as usize)
}

fn names_live_object(bits: u64) -> bool {
    let addr = (bits & POINTER_MASK) as usize;
    heap_objects().contains(&addr)
}

unsafe fn assert_string_slot(bits: u64, expected: &str) {
    assert_eq!(
        bits & TAG_MASK,
        STRING_TAG,
        "slot no longer holds a string: {bits:#x}"
    );
    assert!(
        names_live_object(bits),
        "slot names no live object: {bits:#x}"
    );
    assert_string_bytes(
        (bits & POINTER_MASK) as *const crate::StringHeader,
        expected.as_bytes(),
    );
}

#[derive(Clone, Copy, Debug)]
enum Collector {
    /// The copying nursery: moves every young survivor.
    CopyingMinor,
    /// Forced evacuation with the copying fast path declined: moves young
    /// survivors and repairs references in `rewrite_forwarded_references`.
    EvacuatingMinor,
    /// The idle compaction's minor: old-page defrag armed, copying declined.
    CompactingMinor,
    /// A budgeted (incremental) minor driven to completion step by step.
    BudgetedMinor,
    FullMarkSweep,
    /// A budgeted (incremental) full cycle, the idle reclaimer's path.
    BudgetedFull,
}

const EVERY_COLLECTOR: [Collector; 6] = [
    Collector::CopyingMinor,
    Collector::EvacuatingMinor,
    Collector::CompactingMinor,
    Collector::BudgetedMinor,
    Collector::FullMarkSweep,
    Collector::BudgetedFull,
];

fn collect(collector: Collector) {
    let trigger = || GcTriggerSnapshot::capture(GcTriggerKind::Direct);
    match collector {
        Collector::CopyingMinor => {
            let trace = collect_minor_trace(GcTriggerKind::Direct);
            assert!(trace.copying_nursery.eligible, "the copying minor must run");
        }
        Collector::EvacuatingMinor => {
            let _force = ForcedEvacuationTestGuard::on();
            gc_collect_compacting_minor(trigger());
        }
        Collector::CompactingMinor => {
            gc_collect_compacting_minor(trigger());
        }
        Collector::BudgetedMinor => {
            // Just due (`make_arena_trigger_due`), then suppressed again: the
            // test's `Quiet` guard owns the saved thresholds.
            crate::arena::fill_one_young_block();
            let just_due = crate::arena::arena_total_bytes().saturating_sub(1);
            GC_NEXT_TRIGGER_BYTES.with(|trigger| trigger.set(just_due));
            let mut result = JsGcStepResult::default();
            assert_eq!(
                js_gc_step_work_units(1, &mut result),
                JS_GC_STEP_STATUS_ACTIVE
            );
            assert_eq!(result.collection_kind, GcCollectionKind::Minor.ffi_code());
            complete_budgeted_gc_cycle();
            GC_NEXT_TRIGGER_BYTES.with(|trigger| trigger.set(usize::MAX));
        }
        Collector::FullMarkSweep => {
            gc_collect_full_mark_sweep_with_trigger(trigger());
        }
        Collector::BudgetedFull => {
            // What the idle reclaimer arms (`budgeted_step_api`'s setup).
            let old_in_use = crate::arena::old_gen_in_use_bytes();
            GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(old_in_use));
            GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
            let mut result = JsGcStepResult::default();
            assert_eq!(
                js_gc_step_work_units(1, &mut result),
                JS_GC_STEP_STATUS_ACTIVE
            );
            assert_eq!(result.collection_kind, GcCollectionKind::Full.ffi_code());
            complete_budgeted_gc_cycle();
        }
    }
}

struct Quiet {
    _copying: CopyingNurseryTestGuard,
    _triggers: GcTriggerThresholdTestGuard,
    _scan: ConservativeScanDisabledGuard,
}

fn quiet() -> Quiet {
    let quiet = Quiet {
        _copying: CopyingNurseryTestGuard::new(1),
        _triggers: GcTriggerThresholdTestGuard::suppress_automatic_triggers(),
        _scan: ConservativeScanDisabledGuard::new(),
    };
    register_runtime_handle_root_scanner_for_tests();
    quiet
}

// ---------------------------------------------------------------------------
// Classification
// ---------------------------------------------------------------------------

#[test]
fn image_cells_are_classified_by_range_not_by_header_bits() {
    let _image = ImageFixture::take();
    let realm = crate::value::addr_class::realm::bounds();
    assert!(realm.0 < realm.1, "the perry_realm section must exist");
    assert!(crate::value::addr_class::realm::is_image_object(
        object_user()
    ));
    assert!(crate::value::addr_class::realm::is_image_object(
        closure_user()
    ));
    let mut walked = Vec::new();
    crate::value::addr_class::realm::for_each_cell(&mut |h| walked.push(h as usize));
    let closure_header = closure_user() - GC_HEADER_SIZE;
    let at = walked
        .iter()
        .position(|&h| h == closure_header)
        .expect("the walk finds the function cell");
    assert_eq!(
        walked.get(at + 1),
        Some(&(object_header() as usize)),
        "and the object cell after it"
    );
    unsafe {
        assert!(
            crate::value::addr_class::try_read_tracked_gc_header_of_type(
                object_user(),
                GC_TYPE_OBJECT
            )
            .is_some()
        );
        assert!(
            crate::value::addr_class::try_read_tracked_gc_header_of_type(
                closure_user(),
                GC_TYPE_CLOSURE
            )
            .is_some()
        );
        // The counterfeit carries the same header bytes outside the section.
        let fake = std::ptr::addr_of_mut!((*std::ptr::addr_of_mut!(COUNTERFEIT)).object) as usize;
        assert!(!crate::value::addr_class::realm::is_image_object(fake));
        assert!(crate::value::addr_class::try_read_tracked_gc_header(fake).is_none());
    }
    // A heap object is not an image object.
    let heap = crate::object::js_object_alloc(0, 1) as usize;
    assert!(!crate::value::addr_class::realm::is_image_object(heap));
}

#[test]
fn the_image_object_reads_through_its_function_cell() {
    let _image = ImageFixture::take();
    assert_eq!(call_value(), 42.0);
    assert_eq!(get("done"), crate::value::TAG_FALSE);
}

// ---------------------------------------------------------------------------
// (a) reads through the image across every collector
// ---------------------------------------------------------------------------

#[test]
fn reads_through_the_image_survive_every_collector() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    // A heap object that points INTO the image: the common direction.
    let holder = crate::object::js_object_alloc(0, 1);
    let scope = RuntimeHandleScope::new();
    let holder = scope.root_raw_mut_ptr(holder as *mut u8);
    crate::object::js_object_set_field_by_name(
        holder.get_raw_mut_ptr::<ObjectHeader>(),
        key("realm"),
        f64::from_bits(POINTER_TAG | object_user() as u64),
    );
    for collector in EVERY_COLLECTOR {
        collect(collector);
        unsafe {
            assert_eq!(
                (*object_header()).gc_flags,
                IMAGE_FLAGS,
                "{collector:?} touched the image header"
            );
        }
        assert_eq!(call_value(), 42.0, "after {collector:?}");
        let back = crate::object::js_object_get_field_by_name(
            holder.get_raw_mut_ptr::<ObjectHeader>(),
            key("realm"),
        )
        .bits();
        assert_eq!(
            back,
            POINTER_TAG | object_user() as u64,
            "heap→image edge after {collector:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// (b) a heap object stored into an image slot, across moving collections
// ---------------------------------------------------------------------------

fn store_and_collect_everywhere(store: impl Fn(u64)) {
    for collector in EVERY_COLLECTOR {
        let payload = format!("payload-{collector:?}");
        store(young_payload(&payload));
        assert!(
            crate::gc::image_cells::image_cell_remembered(object_header()),
            "the barrier must remember the image cell"
        );
        // Twice: a young child is copied or promoted by the first, then the
        // edge must survive as an image→old edge through the second.
        collect(collector);
        unsafe { assert_string_slot(get("done"), &payload) };
        collect(collector);
        unsafe { assert_string_slot(get("done"), &payload) };
        collect(Collector::FullMarkSweep);
        unsafe { assert_string_slot(get("done"), &payload) };
    }
}

#[test]
fn a_heap_child_stored_through_the_runtime_path_survives_every_collector() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    store_and_collect_everywhere(|bits| set("done", bits));
}

#[test]
fn a_heap_child_stored_like_generated_code_survives_every_collector() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    store_and_collect_everywhere(|bits| unsafe {
        // What an emitted store does: the slot write, the #7511 gate on the
        // live header (an image header has no ARENA bit, so it is taken),
        // then `js_write_barrier_slot` with the NaN-boxed parent.
        *done_slot() = bits;
        assert!(parent_flags_may_need_remembering(
            (*object_header()).gc_flags
        ));
        js_write_barrier_slot(POINTER_TAG | object_user() as u64, done_slot() as u64, bits);
    });
}

/// Knockouts: without remembering, root marking, the copying root pass or the
/// post-move rewrite, the image's heap child is lost. Detected by asking the
/// heap for the child, never by dereferencing it.
fn lost_without(clause: u8, collector: Collector) {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    set("done", young_payload("doomed"));
    let _knock = sabotage::Guard::arm(clause);
    collect(collector);
    collect(Collector::FullMarkSweep);
    assert!(
        !names_live_object(unsafe { *done_slot() }),
        "with clause {clause:#x} knocked out, {collector:?} should have lost the image's child"
    );
}

#[test]
fn knockout_image_root_marking_loses_the_child_in_a_full_collection() {
    lost_without(sabotage::ROOTS, Collector::FullMarkSweep);
}

#[test]
fn knockout_image_root_marking_loses_the_child_in_a_budgeted_full() {
    lost_without(sabotage::ROOTS, Collector::BudgetedFull);
}

#[test]
fn knockout_image_root_marking_loses_the_child_in_a_budgeted_minor() {
    lost_without(sabotage::ROOTS, Collector::BudgetedMinor);
}

/// An image object is the only carrier of its transitioned record: without
/// the full trace visit that dynamic record retires and lookup misses.
#[test]
fn knockout_image_root_visits_lose_a_transitioned_shape() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    reprototype_image_object();
    let _knock = sabotage::Guard::arm(sabotage::ROOTS);
    collect(Collector::FullMarkSweep);
    assert_ne!(
        get("value") & TAG_MASK,
        POINTER_TAG,
        "the lookup should miss once the dynamic record retires"
    );
}

#[test]
fn knockout_the_copying_root_pass_loses_the_child_in_a_copying_minor() {
    lost_without(sabotage::COPY, Collector::CopyingMinor);
}

#[test]
fn knockout_the_post_move_rewrite_loses_the_child_in_an_evacuating_minor() {
    lost_without(sabotage::REWRITE, Collector::EvacuatingMinor);
}

#[test]
fn knockout_the_barrier_loses_the_child_in_a_copying_minor() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    let _knock = sabotage::Guard::arm(sabotage::BARRIER);
    // The knockout loses the edge on purpose: its loss is the subject.
    let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
    set("done", young_payload("unremembered"));
    assert!(!crate::gc::image_cells::image_cell_remembered(
        object_header()
    ));
    collect(Collector::CopyingMinor);
    assert!(!names_live_object(unsafe { *done_slot() }));
}

// ---------------------------------------------------------------------------
// Lazy arming (#7187): stores before the first collection
// ---------------------------------------------------------------------------

fn store_before_arming_then_minor(knock: u8) -> bool {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    reset_barrier_arming_for_tests();
    let _knock = sabotage::Guard::arm(knock);
    // The knockout loses the edge on purpose: its loss is the subject.
    let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
    set("done", young_payload("before-arming"));
    assert!(
        !crate::gc::image_cells::image_cell_remembered(object_header()),
        "an unarmed barrier records nothing"
    );
    collect(Collector::CopyingMinor);
    collect(Collector::FullMarkSweep);
    names_live_object(unsafe { *done_slot() })
}

#[test]
fn the_arming_reconstruct_recovers_image_stores_made_before_arming() {
    assert!(store_before_arming_then_minor(0));
}

#[test]
fn knockout_the_arming_reconstruct_loses_a_store_made_before_arming() {
    assert!(!store_before_arming_then_minor(sabotage::RECONSTRUCT));
}

// ---------------------------------------------------------------------------
// (c) adding a key: shape transition and overflow storage on the heap
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Weak references: an immortal cell is never cleared or finalized
// ---------------------------------------------------------------------------

/// A symbol cell of the realm image, as codegen emits a runtime layout's
/// symbol key (`ATOM_KIND_IMAGE_SYMBOL`: node's `kCapture` on
/// `EventEmitter.prototype` is one a program can read).
#[repr(C, align(8))]
struct ImageSymbolCell {
    gc: GcHeader,
    symbol: crate::symbol::SymbolHeader,
}

#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_realm"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryrealm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows")),
    unsafe(link_section = "perry_realm")
)]
static mut WEAK_IMAGE_SYMBOL: ImageSymbolCell = ImageSymbolCell {
    gc: GcHeader {
        obj_type: GC_TYPE_SYMBOL,
        gc_flags: IMAGE_FLAGS,
        _reserved: 0,
        size: (GC_HEADER_SIZE + std::mem::size_of::<crate::symbol::SymbolHeader>()) as u32,
    },
    symbol: crate::symbol::SymbolHeader {
        magic: crate::symbol::SYMBOL_MAGIC,
        registered: 0,
        description: std::ptr::null_mut(),
        id: 0x1A6E,
    },
};

/// The immortal targets a program can hold weakly: an image object, an image
/// symbol and a runtime symbol of the process symbol space.
fn immortal_weak_targets() -> [(&'static str, u64); 3] {
    let image_symbol = unsafe { std::ptr::addr_of!(WEAK_IMAGE_SYMBOL.symbol) } as usize;
    assert!(crate::value::addr_class::realm::is_image_object(
        image_symbol
    ));
    let space_symbol = crate::symbol::persistent_symbol("kImgWeak") as usize;
    assert!(!crate::value::addr_class::realm::is_image_object(
        space_symbol
    ));
    [
        ("image object", POINTER_TAG | object_user() as u64),
        ("image symbol", POINTER_TAG | image_symbol as u64),
        ("space symbol", POINTER_TAG | space_symbol as u64),
    ]
}

extern "C" fn weak_cleanup(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _held: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// What survives of `target` in a program's three weak holders after one
/// `collector` run: (WeakRef still derefs to it, the WeakMap entry keyed by it
/// still holds its young string value, a FinalizationRegistry cleanup job was
/// queued for it).
fn weak_holders_after(target: u64, collector: Collector) -> (bool, bool, bool) {
    let frame = js_shadow_frame_push(3);
    let weak = crate::weakref::js_weakref_new(f64::from_bits(target));
    js_shadow_slot_set(0, ptr_bits(weak as usize));
    let map = crate::weakref::js_weakmap_new();
    js_shadow_slot_set(1, ptr_bits(map as usize));
    crate::weakref::js_weakmap_set(
        f64::from_bits(ptr_bits(map as usize)),
        f64::from_bits(target),
        f64::from_bits(young_payload("held-by-an-immortal-key")),
    );
    let callback = crate::closure::js_closure_alloc(crate::fn_info!(weak_cleanup, 1), 0);
    let registry = crate::weakref::js_finreg_new(f64::from_bits(ptr_bits(callback as usize)));
    js_shadow_slot_set(2, ptr_bits(registry as usize));
    crate::weakref::js_finreg_register(
        f64::from_bits(ptr_bits(registry as usize)),
        f64::from_bits(target),
        f64::from_bits(crate::value::TAG_TRUE),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    let jobs = crate::weakref::pending_finalization_jobs_count();

    collect(collector);

    let weak = f64::from_bits(js_shadow_slot_get(0));
    let map = f64::from_bits(js_shadow_slot_get(1));
    let kept = crate::weakref::js_weakref_deref(weak).to_bits() == target;
    let value = crate::weakref::js_weakmap_get(map, f64::from_bits(target)).to_bits();
    let entry = value & TAG_MASK == STRING_TAG && names_live_object(value);
    if entry {
        unsafe { assert_string_slot(value, "held-by-an-immortal-key") };
    }
    let finalized = crate::weakref::pending_finalization_jobs_count() > jobs;
    js_shadow_frame_pop(frame);
    (kept, entry, finalized)
}

/// An immortal cell is never collected, so every collector keeps it as a
/// WeakRef referent and as a live WeakMap key (whose value it keeps), and none
/// finalizes it: the minor and the full give the same answer.
#[test]
fn an_immortal_weak_target_is_never_cleared_or_finalized_by_any_collector() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    for collector in EVERY_COLLECTOR {
        for (name, target) in immortal_weak_targets() {
            assert_eq!(
                weak_holders_after(target, collector),
                (true, true, false),
                "{collector:?} must keep the {name} in every weak holder and never finalize it"
            );
        }
    }
}

/// The twin: with the old predicate (only a well-known symbol kept) a full
/// collection clears the immortal target, drops its WeakMap value and queues
/// its finalizer, while a copying minor still keeps it.
#[test]
fn knockout_the_weak_rule_clears_an_immortal_target_in_a_full_collection() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    let _knock = sabotage::Guard::arm(sabotage::WEAK);
    for (name, target) in immortal_weak_targets() {
        for collector in [Collector::FullMarkSweep, Collector::BudgetedFull] {
            assert_eq!(
                weak_holders_after(target, collector),
                (false, false, true),
                "with the weak rule knocked out, {collector:?} should clear the {name}"
            );
        }
        assert_eq!(
            weak_holders_after(target, Collector::CopyingMinor),
            (true, true, false),
            "the copying minor keeps the {name} even without the rule"
        );
    }
}

#[test]
fn adding_keys_to_the_image_object_survives_every_collector() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    set("extra", young_payload("extra-0"));
    for i in 1..24 {
        let name = format!("k{i}");
        set(&name, young_payload(&format!("value-{i}")));
    }
    unsafe {
        assert_ne!(
            (*image()).object.parent_class_id,
            ITERATOR_RESULT,
            "the shape transitioned"
        );
    }
    for collector in EVERY_COLLECTOR {
        collect(collector);
        unsafe {
            assert_string_slot(get("extra"), "extra-0");
            for i in 1..24 {
                assert_string_slot(get(&format!("k{i}")), &format!("value-{i}"));
            }
        }
        assert_eq!(call_value(), 42.0, "value after {collector:?}");
    }
}

#[test]
fn a_key_added_with_a_primitive_keeps_the_image_shape_through_full_collections() {
    // No heap child at all: the cell is not remembered, only its shape is new.
    let _image = ImageFixture::take();
    let _quiet = quiet();
    set("n", 7.0f64.to_bits());
    for collector in [
        Collector::FullMarkSweep,
        Collector::BudgetedFull,
        Collector::FullMarkSweep,
    ] {
        collect(collector);
        assert_eq!(get("n"), 7.0f64.to_bits(), "after {collector:?}");
        assert_eq!(call_value(), 42.0);
    }
}

/// WRT step 2 (a): an image object on a static shape whose keys are image
/// data is visited by no full trace, and its keys resolve afterwards.
#[test]
fn an_image_object_on_a_seeded_shape_needs_no_visit_to_survive_full_collections() {
    // The seed first, as in a program (`js_shape_run_static_seed` precedes
    // every birth): the fixture layout's `{value, done}` then reaches the
    // seed's image cell as its canonical list instead of publishing a heap
    // list the seed would have to share.
    crate::test_support::bootstrap_test_thread();
    crate::gc::initialize_runtime_fixture();
    let word = super::image_seeds::install_value_done_seed(0x305);
    let _image = ImageFixture::take();
    let _quiet = quiet();
    unsafe { (*(object_user() as *mut ObjectHeader)).parent_class_id = word.0 };
    assert!(
        !crate::gc::image_cells::full_trace_roots().contains(&object_header()),
        "a cell on a static image-keyed shape is not a full-trace root"
    );
    for collector in [
        Collector::FullMarkSweep,
        Collector::BudgetedFull,
        Collector::FullMarkSweep,
    ] {
        collect(collector);
        assert_eq!(call_value(), 42.0, "after {collector:?}");
        assert_eq!(get("done"), crate::value::TAG_FALSE, "after {collector:?}");
    }
}

unsafe extern "C" {
    fn js_object_set_prototype_of(obj: f64, proto: f64) -> f64;
}

/// A transition that stores no heap child into the cell: a prototype change
/// keeps the keys and the inline slots and gives the object a new, dynamic
/// shape (the prototype identity lives on the shape record), so only the
/// full trace's shape selection keeps that record alive.
fn reprototype_image_object() {
    let proto = crate::object::js_object_alloc(0, 1) as u64;
    unsafe {
        js_object_set_prototype_of(
            f64::from_bits(POINTER_TAG | object_user() as u64),
            f64::from_bits(POINTER_TAG | proto),
        )
    };
    assert!(
        !crate::gc::image_cells::image_cell_remembered(object_header()),
        "a prototype change stores no heap child into the cell"
    );
}

/// WRT step 2 (b): an image object transitioned to a dynamic shape is a
/// full-trace root for its shape's sake; without that selection its shape
/// dies.
#[test]
fn an_image_object_on_a_dynamic_shape_is_a_full_trace_root() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    reprototype_image_object();
    assert!(
        crate::gc::image_cells::full_trace_roots().contains(&object_header()),
        "a cell on a dynamic shape is visited by every full trace"
    );
    for collector in [
        Collector::FullMarkSweep,
        Collector::BudgetedFull,
        Collector::FullMarkSweep,
    ] {
        collect(collector);
        assert_eq!(call_value(), 42.0, "after {collector:?}");
    }
}

#[test]
fn knockout_dynamic_shape_selection_loses_the_image_shape_keys() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    reprototype_image_object();
    let _knock = sabotage::Guard::arm(sabotage::DYNAMIC);
    collect(Collector::FullMarkSweep);
    assert_ne!(
        get("value") & TAG_MASK,
        POINTER_TAG,
        "with the shape selection knocked out, the dynamic shape should have died"
    );
}

// ---------------------------------------------------------------------------
// (d) the sabotage: a store that bypasses the barrier is caught by the gate
// ---------------------------------------------------------------------------

fn gate_missing_for_image() -> (usize, Option<usize>) {
    let stats = verify_old_to_young_edges_collect();
    (stats.missing_edges, stats.first_missing.map(|m| m.parent))
}

#[test]
fn a_barriered_store_satisfies_the_verify_gate() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    set("done", young_payload("barriered"));
    let (missing, _) = gate_missing_for_image();
    assert_eq!(missing, 0);
}

#[test]
fn a_store_that_bypasses_the_barrier_is_caught_by_the_verify_gate() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    unsafe { *done_slot() = young_payload("smuggled") };
    let (missing, parent) = gate_missing_for_image();
    assert_eq!(missing, 1, "the gate must see the unremembered image edge");
    assert_eq!(parent, Some(object_header() as usize));
}

#[test]
#[should_panic(expected = "old-young-edge-verifier failed")]
fn a_store_that_bypasses_the_barrier_aborts_the_verified_collection() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    unsafe { *done_slot() = young_payload("smuggled") };
    collect(Collector::CopyingMinor);
}

// ---------------------------------------------------------------------------
// (e) evacuation: the worker-realm mechanism
// ---------------------------------------------------------------------------

#[test]
fn evacuating_the_image_forwards_every_pointer_into_the_copy() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    let evacuation = crate::gc::image_evacuate::evacuate_realm_image();
    assert!(evacuation.cell_count() >= 2);
    let leftovers = crate::gc::image_evacuate::words_pointing_into_image(&evacuation);
    assert!(
        leftovers.is_empty(),
        "words still naming the image: {leftovers:x?}"
    );
    let copy = evacuation
        .forward(object_user())
        .expect("the object cell was copied");
    let closure_copy = evacuation
        .forward(closure_user())
        .expect("the function cell was copied");
    assert!(!crate::value::addr_class::realm::is_image_object(copy));
    assert!(
        heap_objects().contains(&copy),
        "the copy is an ordinary heap cell"
    );
    let scope = RuntimeHandleScope::new();
    let rooted = scope.root_raw_mut_ptr(copy as *mut u8);
    let read = |name: &str| {
        crate::object::js_object_get_field_by_name(
            rooted.get_raw_mut_ptr::<ObjectHeader>(),
            key(name),
        )
        .bits()
    };
    assert_eq!(
        read("value"),
        POINTER_TAG | closure_copy as u64,
        "the copy names the copied function"
    );
    // A patch on the copy is invisible to the image, and vice versa.
    crate::object::js_object_set_field_by_name(
        rooted.get_raw_mut_ptr::<ObjectHeader>(),
        key("done"),
        7.0,
    );
    assert_eq!(get("done"), crate::value::TAG_FALSE);
    set("done", crate::value::TAG_TRUE);
    assert_eq!(read("done"), 7.0f64.to_bits());
    // The copy is traced and movable like any heap cell.
    for collector in EVERY_COLLECTOR {
        collect(collector);
        let value = read("value");
        let call = crate::closure::js_closure_call0(
            (value & POINTER_MASK) as *const ClosureHeader,
            crate::closure::plain_call_receiver(),
        );
        assert_eq!(call, 42.0, "the copied function after {collector:?}");
        assert!(!crate::value::addr_class::realm::is_image_object(
            (value & POINTER_MASK) as usize
        ));
    }
}

#[test]
fn knockout_forwarding_leaves_words_naming_the_image() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    let _knock = sabotage::Guard::arm(sabotage::FORWARD);
    let evacuation = crate::gc::image_evacuate::evacuate_realm_image();
    let leftovers = crate::gc::image_evacuate::words_pointing_into_image(&evacuation);
    let copy = evacuation.forward(object_user()).unwrap();
    assert!(
        leftovers
            .iter()
            .any(|&(at, _)| at > copy && at < copy + OBJECT_CELL as usize),
        "the object copy's `value` slot must still name the image: {leftovers:x?}"
    );
}

#[test]
fn image_birth_facts_match_heap_births_and_integrity_changes_pass_the_audit() {
    for change in [
        crate::object::js_object_freeze,
        crate::object::js_object_seal,
        crate::object::js_object_prevent_extensions,
    ] {
        let _image = ImageFixture::take();
        let _quiet = quiet();
        unsafe {
            let heap = crate::object::layout_desc::perry_alloc_layout(
                crate::object::runtime_layouts::ITERATOR_RESULT::desc(),
            );
            let heap_header = crate::gc::header_from_trusted_user_ptr(heap.cast());
            assert_eq!((*heap_header)._reserved, (*object_header())._reserved);
            assert_eq!((*heap).meta, (*(object_user() as *const ObjectHeader)).meta);
            let closure = crate::closure::js_closure_alloc(
                &crate::value::addr_class::realm::perry_realm_fixture_info,
                0,
            );
            let heap_header = crate::gc::header_from_trusted_user_ptr(closure.cast());
            assert_eq!((*heap_header)._reserved, (*image()).closure_gc._reserved);
            assert_eq!((*closure).props, (*image()).closure.props);
            let object = object_user() as *mut ObjectHeader;
            assert!(crate::object::shapes::store_kind::store_facts_agree(object));
            change(f64::from_bits(POINTER_TAG | object_user() as u64));
            crate::object::shapes::store_kind::check_store_facts(object);
            assert_eq!(call_value(), 42.0);
        }
    }
}

#[test]
fn knockout_missing_image_birth_facts_fails_the_store_audit() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    unsafe {
        (*object_header())._reserved &= !OBJ_FLAG_PLAIN_ORDINARY;
        let object = object_user() as *mut ObjectHeader;
        assert!(!crate::object::shapes::store_kind::store_facts_agree(
            object
        ));
        let result = crate::test_support::child_unwind(|| {
            crate::object::shapes::store_kind::audit_store_facts_for_test(object);
        });
        (*object_header())._reserved |= OBJ_FLAG_PLAIN_ORDINARY;
        assert!(
            result.is_err(),
            "the explicit test audit must reject the invalid birth mark in every build"
        );
    }
}

#[test]
fn runtime_layout_image_keys_need_no_full_trace_visit() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    let record = crate::object::shapes::shape_record_for_word(LayoutWord(ITERATOR_RESULT)).unwrap();
    assert!(record.is_static_record());
    assert!(crate::value::addr_class::realm::is_image_object(
        record.keys() as usize
    ));
    assert!(!crate::gc::image_cells::full_trace_roots().contains(&object_header()));
    // Knock out the shape-selection visit too: the descriptor's image keys
    // must survive without the object acting as a carrier.
    let _knock = sabotage::Guard::arm(sabotage::DYNAMIC);
    for _ in 0..3 {
        collect(Collector::FullMarkSweep);
        assert_eq!(get("done"), crate::value::TAG_FALSE);
        assert_eq!(call_value(), 42.0);
    }
}

#[test]
fn evacuation_shares_lists_and_copies_realm_objects_and_functions() {
    let _image = ImageFixture::take();
    let _quiet = quiet();
    let record = crate::object::shapes::shape_record_for_word(LayoutWord(ITERATOR_RESULT)).unwrap();
    let keys = record.keys() as usize;
    assert!(crate::value::addr_class::realm::is_image_object(keys));
    set("done", POINTER_TAG | keys as u64);
    let evacuation = crate::gc::image_evacuate::evacuate_realm_image();
    assert!(evacuation.cell_count() >= 2);
    assert_eq!(
        evacuation.forward(keys),
        None,
        "a shared list never forwards"
    );
    let copy = evacuation.forward(object_user()).expect("object copied");
    let function = evacuation.forward(closure_user()).expect("function copied");
    unsafe {
        let slots = (copy as *const u8)
            .add(std::mem::size_of::<ObjectHeader>())
            .cast::<u64>();
        assert_eq!(*slots, POINTER_TAG | function as u64);
        assert_eq!(*slots.add(1), POINTER_TAG | keys as u64);
    }
    assert!(
        crate::gc::image_evacuate::words_pointing_into_image(&evacuation).is_empty(),
        "every remaining image pointer must name a shared list cell"
    );
}

/// A realm-image cell is admitted by its section whether or not a host heap
/// owns the allocator: the host owns no image address, so attribution falls
/// through to the section. Without that, every keys-list cell of a static
/// seed was refused under a host heap and `{...rest} = literal` came out empty.
#[cfg(feature = "external-gc")]
mod under_a_host_heap {
    use super::*;
    use crate::gc::external::HostGC;
    use std::cell::RefCell;
    use std::collections::HashSet;

    thread_local! {
        static OWNED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    }
    unsafe extern "C" fn allocate(size: usize, align: usize, _kind: u8) -> *mut u8 {
        let align = align.max(GC_HEADER_SIZE).max(16);
        let layout = std::alloc::Layout::from_size_align(size + align, align).unwrap();
        let base = std::alloc::alloc_zeroed(layout);
        assert!(!base.is_null());
        let payload = base.add(align);
        OWNED.with(|owned| owned.borrow_mut().insert(payload as usize));
        payload
    }
    unsafe extern "C" fn reallocate(_: *mut u8, _: usize) -> *mut u8 {
        unreachable!("no relocation in this test")
    }
    unsafe extern "C" fn collect() -> u64 {
        0
    }
    unsafe extern "C" fn owns(addr: usize) -> u32 {
        OWNED.with(|owned| u32::from(owned.borrow().contains(&addr)))
    }

    fn install_host() {
        let _ = crate::object::js_object_alloc(0, 0);
        let _ = crate::object::js_get_global_this_builtin_value(b"Object".as_ptr(), 6);
        install_host_only();
    }

    /// The real host order: the host heap goes onto an agent whose builtin
    /// prototypes are not populated; nothing is published.
    fn install_host_only() {
        crate::string::reset_native_program_atom_directory();
        unsafe { std::env::set_var("PERRY_EXPERIMENTAL_EXTERNAL_GC_FOUNDATION", "1") };
        let table = HostGC {
            version: 2,
            size: std::mem::size_of::<HostGC>() as u32,
            allocate,
            reallocate,
            collect,
            owns_payload: owns,
        };
        assert_eq!(unsafe { crate::gc::external::perry_gc_set_host(&table) }, 1);
    }

    #[test]
    fn image_cells_are_admitted_with_a_host_heap_installed() {
        let _image = ImageFixture::take();
        install_host();
        assert!(crate::gc::host_active());
        unsafe {
            assert!(
                crate::value::addr_class::try_read_tracked_gc_header_of_type(
                    object_user(),
                    GC_TYPE_OBJECT
                )
                .is_some()
            );
            assert!(
                crate::value::addr_class::try_read_tracked_gc_header_of_type(
                    closure_user(),
                    GC_TYPE_CLOSURE
                )
                .is_some()
            );
        }
    }

    /// `JSON.parse` of a top-level array used to birth a `GC_TYPE_LAZY_ARRAY`
    /// cell, which the host foundation refuses ("unsupported allocation kind 9").
    #[test]
    fn json_parse_of_a_top_level_array_is_an_ordinary_array_under_a_host_heap() {
        // The shared test host also publishes the Array-growth capability a
        // materialized 2000-element array needs.
        crate::gc::install_test_host();
        assert!(crate::gc::host_active());
        // Past the 1 KB floor under which JSON.parse skips the tape path.
        let json = format!(
            "[{}]",
            (0..2000)
                .map(|i| (i * 10).to_string())
                .collect::<Vec<_>>()
                .join(",")
        );
        let text = crate::string::js_string_from_bytes(json.as_ptr(), json.len() as u32);
        let value = unsafe { crate::json::js_json_parse(text) };
        let user = value.as_pointer::<u8>() as usize;
        let kind = unsafe { (*((user - GC_HEADER_SIZE) as *const GcHeader)).obj_type };
        assert_eq!(kind, GC_TYPE_ARRAY);
        assert!(crate::gc::host_owns_payload(user));
        let arr = user as *const crate::array::ArrayHeader;
        assert_eq!(unsafe { (*arr).length }, 2000);
        assert_eq!(crate::array::js_array_get_f64(arr, 1), 10.0);
    }

    #[test]
    fn rest_of_an_image_object_keeps_its_keys_with_a_host_heap_installed() {
        let _image = ImageFixture::take();
        install_host();
        let obj = object_user() as *const ObjectHeader;
        let exclude = crate::array::js_array_alloc(1);
        let exclude = crate::array::js_array_push_f64(
            exclude,
            f64::from_bits(crate::value::STRING_TAG | key("done") as u64),
        );
        let rest =
            crate::object::js_object_rest(crate::value::js_nanbox_pointer(obj as i64), exclude);
        let keys = unsafe { crate::object::object_keys(rest) };
        assert_eq!(keys.count(), 1, "the rest keeps `value` and drops `done`");
        let name = unsafe { keys.get(0) };
        let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let bytes = unsafe { crate::string::js_string_key_bytes(name, &mut buf) };
        assert_eq!(bytes, Some(&b"value"[..]));
    }
    fn in_bits(obj: f64, name: &str) -> u64 {
        let k = f64::from_bits(crate::value::STRING_TAG | key(name) as u64);
        crate::object::js_in_operator(obj, k).to_bits()
    }
    fn image_obj() -> f64 {
        f64::from_bits(POINTER_TAG | object_user() as u64)
    }

    #[test]
    fn in_operator_on_an_image_object_with_a_host_heap_installed() {
        let _image = ImageFixture::take();
        install_host();
        assert_eq!(in_bits(image_obj(), "value"), crate::value::TAG_TRUE);
        assert_eq!(in_bits(image_obj(), "done"), crate::value::TAG_TRUE);
        assert_eq!(in_bits(image_obj(), "k"), crate::value::TAG_FALSE);
        assert_eq!(
            in_bits(image_obj(), "ontouchstart"),
            crate::value::TAG_FALSE
        );
    }

    #[test]
    fn missing_numeric_read_of_an_image_object_is_undefined_with_a_host_heap_installed() {
        let _image = ImageFixture::take();
        install_host();
        assert_eq!(get("n"), crate::value::TAG_UNDEFINED);
        let n = f64::from_bits(get("n"));
        let zero = crate::value::JSValue::from_bits(0f64.to_bits());
        let gt =
            crate::builtins::arithmetic::js_gt(crate::value::JSValue::from_bits(n.to_bits()), zero);
        assert_eq!(gt.bits(), crate::value::TAG_FALSE);
    }

    #[test]
    fn namespace_assignments_then_call_with_a_host_heap_installed() {
        let _image = ImageFixture::take();
        install_host();
        let ns = crate::object::js_object_alloc(0, 0);
        let f = key("runAndSubscribe");
        let fval = f64::from_bits(POINTER_TAG | closure_user() as u64);
        crate::object::js_object_set_field_by_name(ns, f, fval);
        let got = crate::object::js_object_get_field_by_name(ns, f).bits();
        assert_eq!(got, fval.to_bits());
        let nsv = f64::from_bits(POINTER_TAG | ns as u64);
        assert_eq!(in_bits(nsv, "runAndSubscribe"), crate::value::TAG_TRUE);
        assert_eq!(in_bits(nsv, "ontouchstart"), crate::value::TAG_FALSE);
        let key2 = key("runAndSubscribe");
        assert_eq!(
            crate::object::js_object_get_field_by_name(ns, key2).bits(),
            fval.to_bits()
        );
    }
    #[test]
    fn has_own_property_is_selected_and_called_with_a_host_heap_installed() {
        let _image = ImageFixture::take();
        install_host();
        let plain = crate::object::js_object_alloc(0, 0);
        let k = f64::from_bits(STRING_TAG | key("a") as u64);
        crate::object::js_object_set_field_by_name(plain, key("a"), 1.0);
        let plain = f64::from_bits(POINTER_TAG | plain as u64);
        let call = |recv: f64, k: f64| unsafe {
            crate::object::builtin_proto::complete_call(recv, b"hasOwnProperty", &[k]).to_bits()
        };
        assert_eq!(call(plain, k), crate::value::TAG_TRUE);
        let missing = f64::from_bits(STRING_TAG | key("zz") as u64);
        assert_eq!(call(plain, missing), crate::value::TAG_FALSE);
        let done = f64::from_bits(STRING_TAG | key("done") as u64);
        assert_eq!(call(image_obj(), done), crate::value::TAG_TRUE);
        assert_eq!(call(image_obj(), missing), crate::value::TAG_FALSE);
    }
    #[test]
    fn function_value_inherits_has_own_property_on_a_fresh_host_agent() {
        let _image = ImageFixture::take();
        install_host_only();
        let f = f64::from_bits(POINTER_TAG | closure_user() as u64);
        let x = f64::from_bits(STRING_TAG | key("x") as u64);
        let r = unsafe {
            crate::object::builtin_proto::complete_call(f, b"hasOwnProperty", &[x]).to_bits()
        };
        assert_eq!(r, crate::value::TAG_FALSE);
        let plain = crate::object::js_object_alloc(0, 0);
        let plain = f64::from_bits(POINTER_TAG | plain as u64);
        let r = unsafe {
            crate::object::builtin_proto::complete_call(plain, b"hasOwnProperty", &[x]).to_bits()
        };
        assert_eq!(r, crate::value::TAG_FALSE);
    }
    #[test]
    fn class_value_inherits_has_own_property_on_a_fresh_host_agent() {
        let _image = ImageFixture::take();
        install_host_only();
        let class = crate::object::class_value::js_class_value(4242);
        let k = f64::from_bits(STRING_TAG | key("k") as u64);
        let r = unsafe {
            crate::object::builtin_proto::complete_call(class, b"hasOwnProperty", &[k]).to_bits()
        };
        assert_eq!(r, crate::value::TAG_FALSE);
    }
    // The realm a native host builds: its own %Function.prototype% (family 1)
    // and %Object.prototype% (family 0), answered by the default-prototype
    // provider for any owner. Process-wide provider, so only a child process
    // installs it.
    #[cfg(feature = "native-host-objects")]
    thread_local! {
        static REALM: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
    }
    #[cfg(feature = "native-host-objects")]
    extern "C" fn realm_provider(
        _owner: u64,
        kind: u32,
    ) -> crate::object::host_objects::HostObjectResult {
        let (object, function) = REALM.with(|r| r.get());
        let bits = match kind {
            0 => object,
            1 => function,
            _ => crate::value::TAG_UNDEFINED,
        };
        crate::object::host_objects::HostObjectResult {
            status: 0,
            reserved: 0,
            bits,
        }
    }

    #[cfg(feature = "native-host-objects")]
    #[test]
    fn base_class_value_inherits_the_host_realm_function_prototype() {
        const CHILD: &str = "PERRY_R4_BASE_CLASS_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "gc::tests::image_cells::under_a_host_heap::base_class_value_inherits_the_host_realm_function_prototype",
                    "--test-threads=1",
                ])
                .env(CHILD, "1")
                .status()
                .unwrap();
            assert!(status.success(), "child test failed");
            return;
        }
        let _image = ImageFixture::take();
        install_host_only();
        assert!(crate::object::global_this::host_core_intrinsics::perry_host_default_prototype_install_v1(
            realm_provider
        ));
        let object = crate::object::js_object_alloc(0, 0);
        let function = crate::object::js_object_alloc(0, 0);
        let object = crate::value::js_nanbox_pointer(object as i64).to_bits();
        let function = crate::value::js_nanbox_pointer(function as i64).to_bits();
        REALM.with(|r| r.set((object, function)));
        let base = crate::object::class_value::js_class_value(4250);
        let proto = crate::object::js_object_get_prototype_of(base);
        assert_eq!(
            proto.to_bits(),
            function,
            "a base class inherits the realm's Function.prototype"
        );
    }

    /// Run `body` in a child process whose native host realm names a fresh
    /// object as %Function.prototype%; `body` gets that object.
    #[cfg(feature = "native-host-objects")]
    fn in_host_realm(test: &str, body: fn(f64)) {
        const CHILD: &str = "PERRY_FNPROTO_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    &format!("gc::tests::image_cells::under_a_host_heap::{test}"),
                    "--test-threads=1",
                ])
                .env(CHILD, "1")
                .status()
                .unwrap();
            assert!(status.success(), "child test failed");
            return;
        }
        let _image = ImageFixture::take();
        install_host_only();
        assert!(crate::object::global_this::host_core_intrinsics::perry_host_default_prototype_install_v1(
            realm_provider
        ));
        let object = crate::object::js_object_alloc(0, 0);
        let function = crate::object::js_object_alloc(0, 0);
        let object = crate::value::js_nanbox_pointer(object as i64);
        let function = crate::value::js_nanbox_pointer(function as i64);
        REALM.with(|r| r.set((object.to_bits(), function.to_bits())));
        body(function);
    }
    #[cfg(feature = "native-host-objects")]
    fn function_proto_set(function: f64, name: &str, value: f64) {
        crate::object::js_object_set_field_by_name(
            crate::value::js_nanbox_get_pointer(function) as *mut ObjectHeader,
            key(name),
            value,
        );
    }
    #[cfg(feature = "native-host-objects")]
    fn plain_function() -> (usize, f64) {
        extern "C" fn body(_: *const ClosureHeader, _: crate::closure::JsThis, value: f64) -> f64 {
            value
        }
        let closure = crate::closure::js_closure_alloc(crate::fn_info!(body, 1), 0) as usize;
        (closure, crate::value::js_nanbox_pointer(closure as i64))
    }

    #[cfg(feature = "native-host-objects")]
    #[test]
    fn deleted_name_read_continues_on_the_host_function_prototype() {
        in_host_realm(
            "deleted_name_read_continues_on_the_host_function_prototype",
            |function| {
                function_proto_set(function, "name", 7.0);
                let (closure, _) = plain_function();
                crate::closure::closure_mark_key_deleted(closure, "name");
                assert_eq!(
                    crate::closure::closure_get_dynamic_prop(closure, "name"),
                    7.0
                );
            },
        );
    }

    #[cfg(feature = "native-host-objects")]
    #[test]
    fn expando_on_the_host_function_prototype_is_read_through_a_function() {
        in_host_realm(
            "expando_on_the_host_function_prototype_is_read_through_a_function",
            |function| {
                function_proto_set(function, "helper", 5.0);
                let (closure, _) = plain_function();
                assert_eq!(
                    crate::closure::closure_get_dynamic_prop(closure, "helper"),
                    5.0
                );
            },
        );
    }

    #[cfg(feature = "native-host-objects")]
    #[test]
    fn symbol_read_through_a_function_reaches_the_host_function_prototype() {
        in_host_realm(
            "symbol_read_through_a_function_reaches_the_host_function_prototype",
            |function| unsafe {
                let sym = crate::symbol::js_symbol_new(f64::from_bits(crate::value::TAG_UNDEFINED));
                crate::symbol::js_object_set_symbol_property(function, sym, 9.0);
                let (_, closure) = plain_function();
                assert_eq!(
                    crate::symbol::js_object_get_symbol_property(closure, sym),
                    9.0
                );
            },
        );
    }

    #[cfg(feature = "native-host-objects")]
    #[test]
    fn the_host_function_prototype_is_the_function_prototype_object() {
        in_host_realm(
            "the_host_function_prototype_is_the_function_prototype_object",
            |function| {
                assert!(
                    crate::object::is_function_prototype_object_value(function),
                    "a host realm's Function.prototype is not the agent's slot"
                );
                let object = f64::from_bits(REALM.with(|r| r.get()).0);
                assert!(!crate::object::is_function_prototype_object_value(object));
                let (_, closure) = plain_function();
                assert!(!crate::object::is_function_prototype_object_value(closure));
            },
        );
    }

    #[cfg(feature = "native-host-objects")]
    #[test]
    fn bound_function_keeps_the_host_function_prototype_as_its_default() {
        in_host_realm(
            "bound_function_keeps_the_host_function_prototype_as_its_default",
            |function| unsafe {
                let (_, target) = plain_function();
                let this = f64::from_bits(crate::value::TAG_UNDEFINED);
                let bound = crate::closure::js_function_bind(target, &this, 1);
                let bound_ptr = crate::value::js_nanbox_get_pointer(bound) as usize;
                assert_eq!(
                    crate::object::js_object_get_prototype_of(bound).to_bits(),
                    function.to_bits()
                );
                assert_eq!(
                    crate::closure::closure_static_prototype(bound_ptr),
                    None,
                    "the host realm's Function.prototype is the default, not a recorded link"
                );
            },
        );
    }
}

// ---------------------------------------------------------------------------
// (e) an image Array grown past its capacity: an immortal forwarding stub
// whose forwarding word is a root of every collection (CTEVAL: a module's
// imaged `point` takes `point.push(3)`)
// ---------------------------------------------------------------------------

#[repr(C, align(8))]
struct ArrayCellFixture {
    gc: GcHeader,
    array: crate::array::ArrayHeader,
    slots: [u64; 2],
}

const ARRAY_CELL: u32 =
    (GC_HEADER_SIZE + std::mem::size_of::<crate::array::ArrayHeader>() + 16) as u32;

/// Parked like the object cell (see `PARKED`) until a test takes it.
const fn array_cell() -> ArrayCellFixture {
    ArrayCellFixture {
        gc: GcHeader {
            obj_type: PARKED,
            gc_flags: IMAGE_FLAGS,
            _reserved: GC_LAYOUT_SIDE_MASK | GC_LAYOUT_ALL_POINTERS,
            size: ARRAY_CELL,
        },
        array: crate::array::ArrayHeader {
            length: 2,
            capacity: 2,
            named: std::ptr::null_mut(),
            ek_prefix: 0,
            ek_kind: 0,
        },
        slots: [crate::value::TAG_UNDEFINED; 2],
    }
}

/// A CTEVAL program cell: only those grow (a realm cell is static).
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
static mut GROW_CELL: ArrayCellFixture = array_cell();

fn grow_cell() -> *mut ArrayCellFixture {
    std::ptr::addr_of_mut!(GROW_CELL)
}
fn grow_header() -> *mut GcHeader {
    unsafe { std::ptr::addr_of_mut!((*grow_cell()).gc) }
}
fn grow_user() -> *mut crate::array::ArrayHeader {
    unsafe { std::ptr::addr_of_mut!((*grow_cell()).array) }
}

/// The image plus a live `[1, 2]` Array cell at capacity; restored (parked,
/// unforwarded) on drop, before the image fixture forgets its set.
struct GrowCell {
    _image: ImageFixture,
}

impl GrowCell {
    fn take() -> Self {
        let image = ImageFixture::take();
        unsafe {
            *grow_cell() = array_cell();
            (*grow_cell()).gc.obj_type = GC_TYPE_ARRAY;
            (*grow_cell()).slots = [1.0f64.to_bits(), 2.0f64.to_bits()];
        }
        Self { _image: image }
    }
}

impl Drop for GrowCell {
    fn drop(&mut self) {
        unsafe { *grow_cell() = array_cell() };
    }
}

fn forwarding_word() -> usize {
    unsafe {
        assert_ne!((*grow_header()).gc_flags & GC_FLAG_FORWARDED, 0);
        forwarding_address(grow_header()) as usize
    }
}

/// `point.push("third-…")` on the image cell: the growth retires the cell
/// into a stub and returns the young head.
fn grow_image_array(third: &str) -> usize {
    let head = crate::array::js_array_push_jsvalue(grow_user(), young_payload(third)) as usize;
    assert_ne!(head, grow_user() as usize, "the push must reallocate");
    assert!(
        matches!(
            crate::arena::classify_heap_generation(head),
            crate::arena::HeapGeneration::Nursery
        ),
        "an image source may forward into the nursery"
    );
    assert_eq!(forwarding_word(), head);
    head
}

/// The stub still resolves to a live `[1, 2, third]` head at its forwarding
/// word. Asks the heap first, never dereferencing a lost head.
fn assert_head_live(third: &str) -> usize {
    let head = forwarding_word();
    assert!(
        names_live_object(POINTER_TAG | head as u64),
        "the forwarding word names no live object: {head:#x}"
    );
    assert_eq!(crate::array::clean_arr_ptr(grow_user()) as usize, head);
    unsafe {
        let arr = head as *const crate::array::ArrayHeader;
        assert_eq!((*arr).length, 3);
        let elements = crate::array::array_elements_ptr(arr) as *const u64;
        assert_eq!(*elements, 1.0f64.to_bits());
        assert_eq!(*elements.add(1), 2.0f64.to_bits());
        assert_string_slot(*elements.add(2), third);
    }
    head
}

#[test]
fn growing_an_image_array_installs_a_remembered_immortal_stub() {
    let _cell = GrowCell::take();
    let _quiet = quiet();
    grow_image_array("third");
    assert!(
        crate::gc::image_cells::image_cell_remembered(grow_header()),
        "the stub store is barriered: the cell is remembered"
    );
    // The program walk and the tracked-header admission accept the stub; the
    // realm walk (static cells, a worker's realm copy) never sees it.
    let mut walked = false;
    crate::value::addr_class::program_image::for_each_cell(&mut |h| walked |= h == grow_header());
    assert!(walked, "the program walk steps over a forwarded cell");
    let mut in_realm = false;
    crate::value::addr_class::realm::for_each_cell(&mut |h| in_realm |= h == grow_header());
    assert!(!in_realm, "a program cell is not a realm cell");
    assert!(!crate::value::addr_class::realm::is_image_object(
        grow_user() as usize
    ));
    assert!(unsafe { crate::value::addr_class::realm::header(grow_user() as usize) }.is_none());
    assert!(unsafe {
        crate::value::addr_class::try_read_tracked_gc_header(grow_user() as usize).is_some()
    });
    assert_head_live("third");
}

/// The young head is moved by two collections in a row (copied twice, or
/// evacuated then promoted); the forwarding word follows it each time, and a
/// full collection then keeps it as an image→old edge.
fn young_head_moves_twice(collector: Collector) {
    let _cell = GrowCell::take();
    let _quiet = quiet();
    let _verify = VerifyEvacuationTestGuard::on();
    let third = format!("third-{collector:?}");
    let born = grow_image_array(&third);
    collect(collector);
    let first = assert_head_live(&third);
    assert_ne!(first, born, "{collector:?} must move the young head");
    collect(collector);
    let second = assert_head_live(&third);
    collect(Collector::FullMarkSweep);
    assert_head_live(&third);
    let _ = second;
}

#[test]
fn a_young_grown_head_moved_twice_by_the_copying_minor_stays_reachable() {
    young_head_moves_twice(Collector::CopyingMinor);
}

#[test]
fn a_young_grown_head_evacuated_twice_stays_reachable() {
    young_head_moves_twice(Collector::EvacuatingMinor);
}

#[test]
fn a_young_grown_head_survives_every_collector() {
    for collector in EVERY_COLLECTOR {
        let _cell = GrowCell::take();
        let _quiet = quiet();
        let _verify = VerifyEvacuationTestGuard::on();
        let third = format!("every-{collector:?}");
        grow_image_array(&third);
        collect(collector);
        assert_head_live(&third);
        collect(collector);
        assert_head_live(&third);
        collect(Collector::FullMarkSweep);
        assert_head_live(&third);
    }
}

/// The sabotage twins: knock out one clause, grow, collect; the head is lost.
fn grown_head_lost_without(clause: u8, collector: Collector) {
    let _cell = GrowCell::take();
    let _quiet = quiet();
    // The knockout loses the head on purpose: its loss is the subject.
    let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
    let _knock = sabotage::Guard::arm(clause);
    grow_image_array("doomed-head");
    collect(collector);
    collect(Collector::FullMarkSweep);
    let head = forwarding_word();
    assert!(
        !names_live_object(POINTER_TAG | head as u64),
        "with clause {clause:#x} knocked out, {collector:?} should have lost the grown head"
    );
}

#[test]
fn knockout_the_stub_barrier_loses_the_grown_head_in_a_copying_minor() {
    grown_head_lost_without(sabotage::BARRIER, Collector::CopyingMinor);
}

#[test]
fn knockout_the_copying_root_pass_loses_the_grown_head() {
    grown_head_lost_without(sabotage::COPY, Collector::CopyingMinor);
}

#[test]
fn knockout_the_post_move_rewrite_loses_the_grown_head_in_an_evacuating_minor() {
    grown_head_lost_without(sabotage::REWRITE, Collector::EvacuatingMinor);
}

// ---------------------------------------------------------------------------
// R-HEAL-HOLDER into an image holder slot (perry-codegen `expr/heal_holder.rs`)
// ---------------------------------------------------------------------------

/// The image object's `done` slot holds the program Array (what the image or
/// a module init left there); the Array grows into a stub; then the generated
/// heal runs on that holder: read the stub word, resolve the live head with
/// `js_array_forwarded_head` (`clean_owned_arr_ptr`), and, while the holder
/// still holds the stub, store the head with the field store's barrier (the
/// slot write, the #7511 gate, `js_write_barrier_slot`). `knock` disables one
/// clause for the heal store only. Returns the healed head.
fn heal_image_holder(third: &str, knock: Option<u8>) -> usize {
    let stub_bits = POINTER_TAG | grow_user() as u64;
    // Image to image: nothing collectable, so the holder is not remembered.
    unsafe {
        *done_slot() = stub_bits;
        js_write_barrier_slot(
            POINTER_TAG | object_user() as u64,
            done_slot() as u64,
            stub_bits,
        );
    }
    assert!(!crate::gc::image_cells::image_cell_remembered(
        object_header()
    ));
    grow_image_array(third);
    unsafe {
        let read = *done_slot();
        assert_eq!(read, stub_bits);
        assert_ne!(
            (*grow_header()).gc_flags & GC_FLAG_FORWARDED,
            0,
            "the holder names a stub"
        );
        let head = crate::array::js_array_forwarded_head((read & POINTER_MASK) as i64) as usize;
        assert_eq!(
            head,
            forwarding_word(),
            "the resolver returns the live head"
        );
        let _knock = knock.map(sabotage::Guard::arm);
        if *done_slot() == read {
            let healed = POINTER_TAG | head as u64;
            *done_slot() = healed;
            assert!(parent_flags_may_need_remembering(
                (*object_header()).gc_flags
            ));
            js_write_barrier_slot(
                POINTER_TAG | object_user() as u64,
                done_slot() as u64,
                healed,
            );
        }
        head
    }
}

/// The healed holder names the live head the stub forwards to.
fn holder_names_the_head() -> bool {
    let word = unsafe { *done_slot() };
    word == POINTER_TAG | forwarding_word() as u64 && names_live_object(word)
}

#[test]
fn a_heal_into_an_image_holder_survives_every_collector() {
    for collector in EVERY_COLLECTOR {
        let _cell = GrowCell::take();
        let _quiet = quiet();
        let _verify = VerifyEvacuationTestGuard::on();
        let third = format!("healed-{collector:?}");
        heal_image_holder(&third, None);
        assert!(
            crate::gc::image_cells::image_cell_remembered(object_header()),
            "the heal store is barriered: the holder is remembered"
        );
        for _ in 0..2 {
            collect(collector);
            assert!(
                holder_names_the_head(),
                "{collector:?}: the holder lost the head"
            );
            assert_head_live(&third);
        }
        collect(Collector::FullMarkSweep);
        assert!(
            holder_names_the_head(),
            "{collector:?}: the holder lost the head in a full"
        );
    }
}

/// The twin: without the barrier on the heal store, the holder is not
/// remembered, so a copying minor moves the head (the stub's forwarding word,
/// a root, follows it) and leaves the holder naming the old address.
#[test]
fn knockout_the_heal_barrier_leaves_the_image_holder_stale() {
    let _cell = GrowCell::take();
    let _quiet = quiet();
    // The stale holder is the subject; the verifier would abort on it.
    let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
    let healed = heal_image_holder("stale-holder", Some(sabotage::BARRIER));
    assert!(!crate::gc::image_cells::image_cell_remembered(
        object_header()
    ));
    collect(Collector::CopyingMinor);
    assert_ne!(
        forwarding_word(),
        healed,
        "the copying minor moved the head"
    );
    assert!(
        !holder_names_the_head(),
        "with the heal barrier knocked out the holder should still name the moved-from head"
    );
}

// ---------------------------------------------------------------------------
// A worker never reaches a program cell
// ---------------------------------------------------------------------------

/// Does `bits` (a tagged pointer or a raw word) name a program cell address?
fn names_program_image(bits: u64) -> bool {
    let addr = if bits >> 48 == 0 {
        bits
    } else {
        bits & POINTER_MASK
    } as usize;
    let (start, end) = crate::value::addr_class::program_image::bounds();
    addr >= start && addr < end
}

/// CTEVAL forced on beside a worker: the primary agent grows and writes its
/// program cell (an imaged module value), then a worker's realm is born by
/// the evacuation. The copy is of the static realm alone: no program cell is
/// a source, no copied word names one, so the worker sees none of the
/// primary's pushes or writes; it evaluates its modules itself (its module
/// values are its own births). The primary's cell keeps its own grown head.
#[test]
fn a_worker_realm_never_sees_the_primary_program_cells() {
    let _cell = GrowCell::take();
    let _quiet = quiet();
    let head = grow_image_array("primary-push");
    let mut realm_cells = 0usize;
    crate::value::addr_class::realm::for_each_cell(&mut |_| realm_cells += 1);
    let evacuation = crate::gc::image_evacuate::evacuate_realm_image();
    assert!(
        evacuation.cell_count() <= realm_cells,
        "the copy sources realm cells only"
    );
    assert_eq!(
        evacuation.forward(grow_user() as usize),
        None,
        "no copy of the program cell"
    );
    assert_eq!(evacuation.forward(head), None);
    for copy in evacuation.copies() {
        let size = unsafe { (*copy).size } as usize;
        let mut at = copy as usize + GC_HEADER_SIZE;
        while at + 8 <= copy as usize + size {
            let bits = unsafe { std::ptr::read(at as *const u64) };
            assert!(
                !names_program_image(bits),
                "a worker copy names a program cell: {bits:#x}"
            );
            assert_ne!(
                bits & POINTER_MASK,
                head as u64,
                "a worker copy names the primary's head"
            );
            at += 8;
        }
    }
    assert!(
        crate::gc::image_evacuate::words_pointing_into_image(&evacuation).is_empty(),
        "every realm word was forwarded into the worker's copies"
    );
    // The worker's own module value: a fresh birth in its heap, `[1, 2]`.
    let fresh = crate::array::js_array_alloc(2);
    unsafe {
        let fresh = crate::array::js_array_push_jsvalue(fresh, 1.0f64.to_bits());
        let fresh = crate::array::js_array_push_jsvalue(fresh, 2.0f64.to_bits());
        assert_eq!(
            (*fresh).length,
            2,
            "the worker's value is not the primary's grown one"
        );
        assert!(!crate::value::addr_class::program_image::contains(
            fresh as usize
        ));
    }
    // The primary still sees its own grown value.
    assert_head_live("primary-push");
}

/// A realm cell the primary wrote to name a program cell would carry that
/// edge into a worker's copy: the evacuation refuses it (a primary-written
/// cell is never a source).
#[test]
#[should_panic(expected = "primary-written")]
fn a_worker_realm_copy_refuses_a_primary_written_program_edge() {
    let _cell = GrowCell::take();
    let _quiet = quiet();
    let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
    unsafe { *done_slot() = POINTER_TAG | grow_user() as u64 };
    let _ = crate::gc::image_evacuate::evacuate_realm_image();
}

#[path = "image_cells_program.rs"]
mod program_cells;
