mod adaptive_tenuring;
mod all_pointer_elements_7469;
mod constructor_identity;
mod deferred_finalize_7635;
mod fabricated_map_rejection;
mod key_object;
mod latch;
mod malloc_weak_owners;
mod pointer_publish_7154;
mod probe_index_moves;
mod promise_side_tables;
mod regexp_matcher_edge;
mod shift_queue;
mod splice_unshift;
mod survival_and_malloc;
mod verify_malloc_borrow;
mod verify_parent_context;
mod weak_holder_registry;
mod weak_semantics;
mod weakmap_index;
use super::super::*;
use super::support::*;

/// The infos the singleton-cache tests allocate through: one per body, so
/// every allocation of a body shares the cache key.
static TEST_CAPTURED_SINGLETON_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        test_captured_singleton_func as crate::codegen_abi::JsBody0<crate::closure::ClosureHeader>,
    );
static TEST_NO_CAPTURE_SINGLETON_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        test_no_capture_singleton_func
            as crate::codegen_abi::JsBody0<crate::closure::ClosureHeader>,
    );

/// Element/field count whose backing store exceeds the POINTER-BEARING
/// born-tenured threshold, so `arena_alloc_gc` births it in old-gen.
///
/// Derived from the constant the allocator itself consults rather than written
/// out, so a future retune moves these fixtures with it instead of silently
/// turning them into nursery allocations — which is how they would stop
/// covering the old-gen invariant they exist for rather than fail.
/// Large containers are born young now; a fixture that needs the old large
/// parent promotes it with `promote_young_large`.
const OLD_BORN_ELEMENTS: u32 =
    (crate::gc::LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES / 8) as u32 + 64;

fn deactivate_malloc_registry_for_tests() {
    MALLOC_STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.set.clear();
        s.registry_state = MallocRegistryState::Inactive;
    });
}

fn malloc_registry_active_for_tests() -> bool {
    MALLOC_STATE.with(|s| s.borrow().malloc_registry_available())
}

#[derive(Default)]
struct TestFfiMutableRootSlots {
    i64_slots: Vec<i64>,
    usize_slots: Vec<usize>,
    raw_ptr_slots: Vec<*mut u8>,
    nanbox_f64_slots: Vec<f64>,
    nanbox_u64_slots: Vec<u64>,
}

thread_local! {
    static TEST_FFI_MUTABLE_ROOTS: RefCell<TestFfiMutableRootSlots> =
        RefCell::new(TestFfiMutableRootSlots::default());
    static TEST_RUST_MUTABLE_ROOTS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn test_ffi_mutable_root_scanner(visit: PerryFfiMutableRootVisitor, ctx: *mut c_void) {
    TEST_FFI_MUTABLE_ROOTS.with(|roots| {
        let mut roots = roots.borrow_mut();
        for slot in roots.i64_slots.iter_mut() {
            visit(
                PERRY_FFI_ROOT_SLOT_I64,
                slot as *mut i64 as *mut c_void,
                ctx,
            );
        }
        for slot in roots.usize_slots.iter_mut() {
            visit(
                PERRY_FFI_ROOT_SLOT_USIZE,
                slot as *mut usize as *mut c_void,
                ctx,
            );
        }
        for slot in roots.raw_ptr_slots.iter_mut() {
            visit(
                PERRY_FFI_ROOT_SLOT_RAW_MUT_PTR,
                slot as *mut *mut u8 as *mut c_void,
                ctx,
            );
        }
        for slot in roots.nanbox_f64_slots.iter_mut() {
            visit(
                PERRY_FFI_ROOT_SLOT_NANBOX_F64,
                slot as *mut f64 as *mut c_void,
                ctx,
            );
        }
        for slot in roots.nanbox_u64_slots.iter_mut() {
            visit(
                PERRY_FFI_ROOT_SLOT_NANBOX_U64,
                slot as *mut u64 as *mut c_void,
                ctx,
            );
        }
    });
}

struct TemporaryFfiMutableRootScanner {
    previous_len: usize,
    previous_roots: TestFfiMutableRootSlots,
}

impl TemporaryFfiMutableRootScanner {
    fn new(slots: TestFfiMutableRootSlots) -> Self {
        let previous_roots = TEST_FFI_MUTABLE_ROOTS.with(|roots| roots.replace(slots));
        let previous_len = FFI_MUTABLE_ROOT_SCANNERS.with(|scanners| {
            let mut scanners = scanners.borrow_mut();
            let previous_len = scanners.len();
            scanners.push(test_ffi_mutable_root_scanner);
            previous_len
        });
        Self {
            previous_len,
            previous_roots,
        }
    }
}

impl Drop for TemporaryFfiMutableRootScanner {
    fn drop(&mut self) {
        FFI_MUTABLE_ROOT_SCANNERS.with(|scanners| {
            scanners.borrow_mut().truncate(self.previous_len);
        });
        TEST_FFI_MUTABLE_ROOTS.with(|roots| {
            roots.replace(std::mem::take(&mut self.previous_roots));
        });
    }
}

fn test_rust_mutable_root_scanner(visitor: &mut RuntimeRootVisitor<'_>) {
    TEST_RUST_MUTABLE_ROOTS.with(|roots| {
        let mut roots = roots.borrow_mut();
        for slot in roots.iter_mut() {
            visitor.visit_nanbox_u64_slot(slot);
        }
    });
}

struct TemporaryRustMutableRootScanner {
    previous_len: usize,
    previous_roots: Vec<u64>,
}

impl TemporaryRustMutableRootScanner {
    fn new(bits: Vec<u64>) -> Self {
        let previous_roots = TEST_RUST_MUTABLE_ROOTS.with(|roots| roots.replace(bits));
        let previous_len = MUTABLE_ROOT_SCANNERS.with(|scanners| {
            let mut scanners = scanners.borrow_mut();
            let previous_len = scanners.len();
            scanners.push(MutableRootScannerEntry {
                scanner: test_rust_mutable_root_scanner,
                source: MutableRootScannerSource::RuntimeMutableScanner,
                budgeted_scanner: None,
                budgeted_state_factory: None,
                name: "test_rust_mutable_root_scanner",
            });
            previous_len
        });
        Self {
            previous_len,
            previous_roots,
        }
    }
}

impl Drop for TemporaryRustMutableRootScanner {
    fn drop(&mut self) {
        MUTABLE_ROOT_SCANNERS.with(|scanners| {
            scanners.borrow_mut().truncate(self.previous_len);
        });
        TEST_RUST_MUTABLE_ROOTS.with(|roots| {
            roots.replace(std::mem::take(&mut self.previous_roots));
        });
    }
}

#[test]
fn test_old_managed_closure_capture_write_dirties_old_page() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let child = young_leaf();
    let payload = std::mem::size_of::<crate::closure::ClosureHeader>() + std::mem::size_of::<u64>();
    let closure = crate::arena::arena_alloc_gc_old(
        payload,
        std::mem::align_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    ) as *mut crate::closure::ClosureHeader;
    unsafe {
        (*closure).info = &TEST_CAPTURED_SINGLETON_INFO;
        (*closure).capture_count = 1;
        (*closure).shape_id = crate::closure::shape::function_base_shape(
            crate::closure::shape::FunctionProtoKind::Function,
        );
        (*closure).props = std::ptr::null_mut();
        layout_init_pointer_free(closure as *mut u8);
    }
    let slot = unsafe {
        (closure as *mut u8).add(std::mem::size_of::<crate::closure::ClosureHeader>()) as *mut u64
    };
    let page = crate::arena::generation_page_for_addr(slot as usize);
    clear_recorded_slots_on_page(page);
    assert!(!old_page_has_recorded_slot(page));

    crate::closure::js_closure_set_capture_f64(closure, 0, f64::from_bits(ptr_bits(child)));

    assert!(old_page_has_recorded_slot(page));
    assert!(crate::pheap::remset_len() > 0);
}

#[test]
fn test_copying_minor_relocates_managed_closure_and_rewrites_capture() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let child = young_leaf();
    let closure = crate::closure::js_closure_alloc(&TEST_CAPTURED_SINGLETON_INFO, 1);
    crate::closure::js_closure_set_capture_f64(closure, 0, f64::from_bits(ptr_bits(child)));
    js_shadow_slot_set(0, ptr_bits(closure as usize));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let closure_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let capture_after_bits = unsafe {
        let slot = (closure_after as *const u8)
            .add(std::mem::size_of::<crate::closure::ClosureHeader>())
            as *const u64;
        *slot
    };
    let capture_after = (capture_after_bits & POINTER_MASK) as usize;

    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(closure_after, closure as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(capture_after, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(closure_after));
    assert!(crate::arena::pointer_in_nursery(capture_after));
}

#[test]
fn test_small_closure_scan_rewrites_capture_and_preserves_numbers() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let child = young_leaf();
    let closure = crate::closure::js_closure_alloc(&TEST_CAPTURED_SINGLETON_INFO, 3);
    crate::closure::js_closure_set_capture_f64(closure, 0, 10.0);
    crate::closure::js_closure_set_capture_f64(closure, 1, f64::from_bits(ptr_bits(child)));
    crate::closure::js_closure_set_capture_f64(closure, 2, 30.0);
    assert_eq!(
        test_layout_pointer_slot_count(closure as usize, 3),
        None,
        "a tiny capture range uses the existing tag scan, without a pointer mask"
    );
    js_shadow_slot_set(0, ptr_bits(closure as usize));
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let slots = unsafe {
        (after as *const u8).add(std::mem::size_of::<crate::closure::ClosureHeader>()) as *const u64
    };
    let moved_child = unsafe { *slots.add(1) & POINTER_MASK } as usize;
    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(after, closure as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(moved_child, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(moved_child));
    assert_eq!(f64::from_bits(unsafe { *slots }), 10.0);
    assert_eq!(f64::from_bits(unsafe { *slots.add(2) }), 30.0);
}

// #6084: bigint Map keys compare by mathematical value (SameValueZero), not
// by allocation identity — two distinct `1n` allocations are the SAME key.
// Pre-fix they were bits-indexed, so this lookup missed entirely.
#[test]
fn test_map_bigint_keys_match_by_content_not_identity() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();

    let map = crate::map::js_map_alloc(8);
    let boxed =
        |v: i64| crate::value::js_nanbox_bigint(crate::bigint::js_bigint_from_i64(v) as i64);
    let a = boxed(1234);
    let b = boxed(1234);
    let other = boxed(9999);
    assert_ne!(
        a.to_bits(),
        b.to_bits(),
        "two 1234n allocations must be distinct pointers"
    );
    // undefined is a NaN payload, so compare BITS — NaN != NaN as an f64.
    let undefined_bits = crate::value::JSValue::undefined().bits();

    crate::map::js_map_set(map, a, 42.0);
    assert_eq!(
        crate::map::js_map_get(map, b),
        42.0,
        "content-equal key hits"
    );
    assert_eq!(crate::map::js_map_has(map, b), 1);
    assert_eq!(
        crate::map::js_map_get(map, other).to_bits(),
        undefined_bits,
        "a different bigint value must not hit"
    );
    // Re-setting via the content-equal allocation overwrites, not appends.
    crate::map::js_map_set(map, b, 43.0);
    assert_eq!(
        unsafe { (*map).size },
        1,
        "content-equal key must not append"
    );
    assert_eq!(crate::map::js_map_get(map, a), 43.0);
}

#[path = "copying/set_index.rs"]
mod set_index;

#[test]
fn test_copying_minor_finalizes_dead_nursery_map_set_side_allocations() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();

    let map = crate::map::js_map_alloc(4);
    crate::map::js_map_set(map, 1.0, 2.0);
    let set = crate::set::js_set_alloc(4);
    crate::set::js_set_add(set, 3.0);
    assert!(crate::map::is_registered_map(map as usize));
    assert!(crate::set::is_registered_set(set as usize));

    let trace = collect_minor_trace(GcTriggerKind::Direct);

    assert_young_collection(&trace);
    assert!(!crate::map::is_registered_map(map as usize));
    assert!(!crate::set::is_registered_set(set as usize));
}

#[test]
fn test_copying_minor_preserves_dynamic_object_values_after_numeric_first_growth() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();

    let id_key = crate::string::js_string_from_bytes(b"id".as_ptr(), 2);
    let name_key = crate::string::js_string_from_bytes(b"name".as_ptr(), 4);
    let child_key = crate::string::js_string_from_bytes(b"child".as_ptr(), 5);
    let nested_key = crate::string::js_string_from_bytes(b"nested".as_ptr(), 6);

    let template = crate::object::js_object_alloc(0, 0);
    let template_name = crate::string::js_string_from_bytes(b"template".as_ptr(), 8);
    let template_child = crate::object::js_object_alloc(0, 0);
    crate::object::js_object_set_field_by_name(template, id_key, 1.0);
    crate::object::js_object_set_field_by_name(
        template,
        name_key,
        f64::from_bits(string_bits(template_name as usize)),
    );
    crate::object::js_object_set_field_by_name(
        template,
        child_key,
        f64::from_bits(ptr_bits(template_child as usize)),
    );

    let obj = crate::object::js_object_alloc(0, 0);
    let name_value = crate::string::js_string_from_bytes(b"roundtrip".as_ptr(), 9);
    let child = crate::object::js_object_alloc(0, 0);
    let nested_value = crate::string::js_string_from_bytes(b"retained".as_ptr(), 8);
    crate::object::js_object_set_field_by_name(
        child,
        nested_key,
        f64::from_bits(string_bits(nested_value as usize)),
    );
    crate::object::js_object_set_field_by_name(obj, id_key, 1.0);
    crate::object::js_object_set_field_by_name(
        obj,
        name_key,
        f64::from_bits(string_bits(name_value as usize)),
    );
    crate::object::js_object_set_field_by_name(
        obj,
        child_key,
        f64::from_bits(ptr_bits(child as usize)),
    );
    js_shadow_slot_set(0, ptr_bits(obj as usize));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let obj_after = (js_shadow_slot_get(0) & POINTER_MASK) as *const crate::object::ObjectHeader;

    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(obj_after as usize, obj as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    unsafe {
        let keys = crate::object::object_keys(obj_after).arr();
        assert!(!keys.is_null());
        assert_eq!(crate::array::js_array_length(keys), 3);
        let key0 = crate::array::js_array_get(keys, 0);
        let key1 = crate::array::js_array_get(keys, 1);
        let key2 = crate::array::js_array_get(keys, 2);
        assert!(key0.is_string());
        assert!(key1.is_string());
        assert!(key2.is_string());
        assert_string_bytes(key0.as_string_ptr(), b"id");
        assert_string_bytes(key1.as_string_ptr(), b"name");
        assert_string_bytes(key2.as_string_ptr(), b"child");
    }

    let id_lookup = crate::string::js_string_from_bytes(b"id".as_ptr(), 2);
    let name_lookup = crate::string::js_string_from_bytes(b"name".as_ptr(), 4);
    let child_lookup = crate::string::js_string_from_bytes(b"child".as_ptr(), 5);
    let nested_lookup = crate::string::js_string_from_bytes(b"nested".as_ptr(), 6);
    let id_value = crate::object::js_object_get_field_by_name(obj_after, id_lookup);
    let name_value = crate::object::js_object_get_field_by_name(obj_after, name_lookup);
    let child_value = crate::object::js_object_get_field_by_name(obj_after, child_lookup);

    assert_eq!(f64::from_bits(id_value.bits()), 1.0);
    assert!(name_value.is_string());
    unsafe {
        assert_string_bytes(name_value.as_string_ptr(), b"roundtrip");
    }
    assert!(child_value.is_pointer());
    let child_after = (child_value.bits() & POINTER_MASK) as *const crate::object::ObjectHeader;
    assert!(
        crate::gc::kept_in_place(child_after as usize, child as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let nested_after = crate::object::js_object_get_field_by_name(child_after, nested_lookup);
    assert!(nested_after.is_string());
    unsafe {
        assert_string_bytes(nested_after.as_string_ptr(), b"retained");
    }
}

#[test]
fn test_copying_minor_marks_array_growth_forwarding_target() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let stale_arr = crate::array::js_array_alloc(0);
    let mut current_arr = stale_arr;
    let mut first_closure = 0usize;

    for i in 0..50 {
        let child = young_leaf();
        let closure = crate::closure::js_closure_alloc(&TEST_CAPTURED_SINGLETON_INFO, 1);
        crate::closure::js_closure_set_capture_f64(closure, 0, f64::from_bits(ptr_bits(child)));
        if i == 0 {
            first_closure = closure as usize;
        }
        current_arr = crate::array::js_array_push_f64(
            current_arr,
            f64::from_bits(ptr_bits(closure as usize)),
        );
    }

    assert_ne!(
        stale_arr, current_arr,
        "test setup should grow the array and leave a forwarding stub"
    );
    js_shadow_slot_set(0, ptr_bits(stale_arr as usize));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let arr_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let first_value_bits =
        crate::array::js_array_get_f64(arr_after as *const crate::array::ArrayHeader, 0).to_bits();
    let closure_after = (first_value_bits & POINTER_MASK) as usize;
    let closure_header =
        unsafe { (closure_after as *const u8).sub(GC_HEADER_SIZE) as *const GcHeader };
    let capture_after_bits = unsafe {
        let closure = closure_after as *const crate::closure::ClosureHeader;
        assert!(crate::closure::closure_kind_probe(closure as usize));
        let slot = (closure as *const u8).add(std::mem::size_of::<crate::closure::ClosureHeader>())
            as *const u64;
        *slot
    };
    let capture_after = (capture_after_bits & POINTER_MASK) as usize;

    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(arr_after, stale_arr as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_ne!(arr_after, current_arr as usize);
    assert!(
        crate::gc::kept_in_place(closure_after, first_closure),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(unsafe { (*closure_header).obj_type }, GC_TYPE_CLOSURE);
    assert!(crate::arena::pointer_in_nursery(arr_after));
    assert!(crate::arena::pointer_in_nursery(closure_after));
    assert!(crate::arena::pointer_in_nursery(capture_after));
}

#[test]
fn root_source_native_stack_slot_has_a_distinct_telemetry_bucket() {
    let mut sources = RootSourcesTraceStats::default();
    root_source_for_mutable_slot(&mut sources, MutableRootSlotKind::NativeStack)
        .record_scan(true, true);

    assert_eq!(sources.compiled_native.slots_scanned, 1);
    assert_eq!(sources.compiled_native.pointer_roots, 1);
    assert_eq!(sources.compiled_native.rewritten_slots, 0);
    assert_eq!(sources.compiled_shadow.slots_scanned, 0);
}

#[test]
fn test_ffi_mutable_trampoline_visits_all_slot_kinds() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let i64_root = young_leaf();
    let usize_root = young_leaf();
    let raw_root = young_leaf();
    let f64_root = young_leaf();
    let u64_root = young_leaf();
    let _mutable_root_guard = TemporaryFfiMutableRootScanner::new(TestFfiMutableRootSlots {
        i64_slots: vec![i64_root as i64],
        usize_slots: vec![usize_root],
        raw_ptr_slots: vec![raw_root as *mut u8],
        nanbox_f64_slots: vec![f64::from_bits(ptr_bits(f64_root))],
        nanbox_u64_slots: vec![ptr_bits(u64_root)],
    });

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let (i64_after, usize_after, raw_after, f64_after, u64_after) =
        TEST_FFI_MUTABLE_ROOTS.with(|roots| {
            let roots = roots.borrow();
            (
                roots.i64_slots[0] as usize,
                roots.usize_slots[0],
                roots.raw_ptr_slots[0] as usize,
                (roots.nanbox_f64_slots[0].to_bits() & POINTER_MASK) as usize,
                (roots.nanbox_u64_slots[0] & POINTER_MASK) as usize,
            )
        });

    assert_young_collection(&trace);
    for (before, after) in [
        (i64_root, i64_after),
        (usize_root, usize_after),
        (raw_root, raw_after),
        (f64_root, f64_after),
        (u64_root, u64_after),
    ] {
        assert!(
            crate::gc::kept_in_place(after, before),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert!(crate::arena::pointer_in_nursery(after));
    }
    assert_eq!(trace.legacy_copy_only_scanner_pinned.emitted_roots, 0);
}

#[test]
fn with_pointer_callbacks_receive_the_current_handle_slot_address() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner_with_source(
        scan_runtime_handle_roots_mut,
        MutableRootScannerSource::RuntimeHandles,
    );
    let child = young_leaf();
    let scope = RuntimeHandleScope::new();
    let handle = scope.root_raw_mut_ptr(child as *mut u8);

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let fresh_mut = handle.with_mut_ptr::<u8, _>(|ptr| ptr as usize);
    let fresh_const = handle.with_const_ptr::<u8, _>(|ptr| ptr as usize);

    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(fresh_mut, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(fresh_const, fresh_mut, "mutable/const callbacks disagree");
}

#[test]
fn across_mut_hands_back_the_post_collection_address() {
    // #7341 layer 3: the whole point of `across_mut` is that the pre-call
    // address is never nameable. This asserts it is not decoration -- the
    // pointer it returns must differ from the one read BEFORE the closure ran,
    // because the closure evacuated the object.
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner_with_source(
        scan_runtime_handle_roots_mut,
        MutableRootScannerSource::RuntimeHandles,
    );
    let child = young_leaf();
    let scope = RuntimeHandleScope::new();
    let handle = scope.root_raw_mut_ptr(child as *mut u8);

    let stale = handle.get_raw_mut_ptr::<u8>() as usize;
    assert_eq!(
        stale, child,
        "pre-collection read should be the original address"
    );

    let (trace, fresh) = handle.across_mut::<u8, _>(|| collect_minor_trace(GcTriggerKind::Direct));

    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(fresh as usize, stale),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        fresh as usize,
        handle.get_raw_mut_ptr::<u8>() as usize,
        "across_mut must agree with a fresh read of the same handle"
    );
}

#[test]
fn across_nanbox_hands_back_the_post_collection_value() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner_with_source(
        scan_runtime_handle_roots_mut,
        MutableRootScannerSource::RuntimeHandles,
    );
    let child = young_leaf();
    let scope = RuntimeHandleScope::new();
    let handle = scope.root_nanbox_u64(ptr_bits(child));

    let stale = handle.get_nanbox_u64();
    let (trace, fresh) = handle.across_nanbox(|| collect_minor_trace(GcTriggerKind::Direct));

    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(fresh.to_bits(), stale),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
}

#[test]
fn test_copied_minor_rewrites_old_promise_fixed_value_slot() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let promise = unsafe { alloc_old_test_promise() };

    crate::promise::js_promise_resolve(promise, f64::from_bits(ptr_bits(child)));
    assert!(crate::pheap::remset_len() > 0);

    let trace = collect_minor_trace(GcTriggerKind::Direct);

    assert_young_collection(&trace);
    unsafe {
        let after = ((*promise).value.to_bits() & POINTER_MASK) as usize;
        assert!(
            crate::gc::kept_in_place(after, child),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert!(crate::arena::pointer_in_nursery(after));
        assert_eq!(
            (*header_from_user_ptr(after as *const u8)).obj_type,
            GC_TYPE_OBJECT
        );
    }
}

#[test]
fn test_copied_minor_rewrites_old_error_cause_and_errors_slots() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let cause_child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let errors = crate::array::js_array_alloc(0);
    let original_errors = errors as usize;
    let error = unsafe { alloc_old_test_error() };

    unsafe {
        crate::error::error_set_cause(error, f64::from_bits(ptr_bits(cause_child)));
        crate::error::error_set_errors(error, errors);
    }
    assert!(crate::pheap::remset_len() > 0);

    let trace = collect_minor_trace(GcTriggerKind::Direct);

    assert_young_collection(&trace);
    unsafe {
        let cause_after = ((*error).cause.to_bits() & POINTER_MASK) as usize;
        let errors_after = (*error).errors as usize;
        assert!(
            crate::gc::kept_in_place(cause_after, cause_child),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert!(
            crate::gc::kept_in_place(errors_after, original_errors),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert!(crate::arena::pointer_in_nursery(cause_after));
        assert!(crate::arena::pointer_in_nursery(errors_after));
        assert_eq!(
            (*header_from_user_ptr(cause_after as *const u8)).obj_type,
            GC_TYPE_OBJECT
        );
        assert_eq!(
            (*header_from_user_ptr(errors_after as *const u8)).obj_type,
            GC_TYPE_ARRAY
        );
    }
}

#[test]
fn test_copying_minor_rewrites_shadow_and_global_roots() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let shadow_child = young_leaf();
    let global_child = young_leaf();
    let mut global_slot = ptr_bits(global_child);
    js_shadow_slot_set(0, ptr_bits(shadow_child));
    js_gc_register_global_root(&mut global_slot as *mut u64 as i64);

    let _ = gc_collect_minor();
    let shadow_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let global_after = (global_slot & POINTER_MASK) as usize;

    assert!(
        crate::gc::kept_in_place(shadow_after, shadow_child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(global_after, global_child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(shadow_after));
    assert!(crate::arena::pointer_in_nursery(global_after));
    assert_eq!(
        crate::arena::classify_heap_space(shadow_after),
        crate::arena::active_survivor_space()
    );
}

#[test]
fn test_copying_minor_rewrites_bound_compiled_local_slot() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let child = young_leaf();
    let mut compiled_local_slot = ptr_bits(child);
    js_shadow_slot_bind(0, &mut compiled_local_slot as *mut u64);

    let _ = gc_collect_minor();
    let local_after = (compiled_local_slot & POINTER_MASK) as usize;

    assert!(
        crate::gc::kept_in_place(local_after, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(js_shadow_slot_get(0), compiled_local_slot);
    assert_eq!(
        crate::arena::classify_heap_space(local_after),
        crate::arena::active_survivor_space()
    );
}

#[test]
fn test_copying_minor_ignores_cleared_dead_shadow_slot_but_preserves_live_slot() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let dead = young_leaf();
    let live = young_leaf();
    js_shadow_slot_set(0, ptr_bits(dead));
    js_shadow_slot_set(0, 0);
    js_shadow_slot_set(1, ptr_bits(live));

    let trace = young_collection_trace();
    let live_after = (js_shadow_slot_get(1) & POINTER_MASK) as usize;

    assert!(
        cell_generation(dead).is_none(),
        "the value of the cleared slot must die in the young collection"
    );
    assert_eq!(js_shadow_slot_get(0), 0);
    assert!(
        crate::gc::kept_in_place(live_after, live),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(live_after));
    assert_eq!(trace.shadow_roots.slots_scanned, 1);
    assert_eq!(trace.shadow_roots.nonzero_slots, 1);
    assert_eq!(trace.shadow_roots.pointer_roots, 1);
    assert_eq!(trace.root_sources.compiled_shadow.slots_scanned, 1);
    assert_eq!(trace.root_sources.compiled_shadow.nonzero_slots, 1);
    assert_eq!(trace.root_sources.compiled_shadow.pointer_roots, 1);
}

#[test]
fn large_object_old_born_array_slot_write_keeps_young_child_alive() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let arr = unsafe { age_young_large(crate::array::js_array_alloc(OLD_BORN_ELEMENTS)) };
    let child = young_leaf();

    assert!(crate::arena::pointer_in_old_gen(arr as usize));
    crate::array::js_array_set_f64_extend(arr, 0, f64::from_bits(ptr_bits(child)));
    assert!(
        crate::pheap::remset_len() > 0,
        "large old-born array write should dirty old-page metadata"
    );

    let elements = unsafe {
        crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader) as *mut u64
    };
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let rewritten = unsafe { (*elements & POINTER_MASK) as usize };

    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(rewritten, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(rewritten));
    assert!(
        crate::pheap::remset_len() > 0,
        "old-to-survivor edge must remain remembered after copied minor"
    );
}

#[test]
fn large_object_array_literal_direct_store_keeps_young_child_alive_and_excludes_parent() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let arr = unsafe { age_young_large(crate::array::js_array_alloc_literal(OLD_BORN_ELEMENTS)) };
    let child = young_leaf();
    let child_total = unsafe { (*header_from_user_ptr(child as *const u8)).size as usize };
    let parent_total = unsafe { (*header_from_user_ptr(arr as *const u8)).size as usize };

    assert!(crate::arena::pointer_in_old_gen(arr as usize));
    assert!(is_large_object_total_size_for_type(
        parent_total,
        GC_TYPE_ARRAY
    ));
    let elements = unsafe {
        crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader) as *mut u64
    };
    unsafe {
        *elements = ptr_bits(child);
    }
    layout_note_slot(arr as usize, 0, unsafe { *elements });
    runtime_write_barrier_slot(arr as usize, elements as usize, unsafe { *elements });
    assert!(
        crate::pheap::remset_len() > 0,
        "direct large literal store should dirty old-page metadata"
    );
    js_shadow_slot_set(0, ptr_bits(arr as usize));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let arr_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let rewritten = unsafe { (*elements & POINTER_MASK) as usize };

    assert_young_collection(&trace);
    assert_eq!(arr_after, arr as usize);
    assert!(
        crate::gc::kept_in_place(rewritten, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(rewritten));
}

#[test]
fn large_object_inline_push_store_keeps_young_child_alive_and_excludes_parent() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let arr = unsafe { age_young_large(crate::array::js_array_alloc(OLD_BORN_ELEMENTS)) };
    let child = young_leaf();
    let child_total = unsafe { (*header_from_user_ptr(child as *const u8)).size as usize };
    let parent_total = unsafe { (*header_from_user_ptr(arr as *const u8)).size as usize };

    assert!(crate::arena::pointer_in_old_gen(arr as usize));
    assert!(is_large_object_total_size_for_type(
        parent_total,
        GC_TYPE_ARRAY
    ));

    let elements = unsafe {
        crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader) as *mut u64
    };
    let slot = unsafe {
        let length = (*arr).length as usize;
        assert!(length < (*arr).capacity as usize);
        let slot = elements.add(length);
        *slot = ptr_bits(child);
        (*arr).length = length as u32 + 1;
        layout_note_slot(arr as usize, length, *slot);
        runtime_write_barrier_slot(arr as usize, slot as usize, *slot);
        slot
    };
    assert!(
        crate::pheap::remset_len() > 0,
        "optimized direct push store should dirty old-page metadata"
    );
    js_shadow_slot_set(0, ptr_bits(arr as usize));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let arr_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let rewritten = unsafe { (*slot & POINTER_MASK) as usize };

    assert_young_collection(&trace);
    assert_eq!(arr_after, arr as usize);
    assert!(
        crate::gc::kept_in_place(rewritten, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(rewritten));
    assert!(
        crate::pheap::remset_len() > 0,
        "old-to-survivor edge must remain remembered after copied minor"
    );
}

#[test]
fn large_object_clone_direct_copy_keeps_young_child_alive_and_is_promoted_in_place() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let child = young_leaf();
    let child_total = unsafe { (*header_from_user_ptr(child as *const u8)).size as usize };
    let src = crate::object::js_object_alloc(0, 1);
    crate::object::js_object_set_field(src, 0, crate::value::JSValue::from_bits(ptr_bits(child)));

    let clone = unsafe {
        crate::object::js_object_clone_with_extra(
            f64::from_bits(ptr_bits(src as usize)),
            OLD_BORN_ELEMENTS,
            std::ptr::null(),
            0,
        )
    };
    let parent_total = unsafe { (*header_from_user_ptr(clone as *const u8)).size as usize };
    let fields = unsafe {
        (clone as *mut u8).add(std::mem::size_of::<crate::object::ObjectHeader>()) as *mut u64
    };

    assert!(crate::arena::pointer_in_nursery(clone as usize));
    assert!(
        crate::arena::is_large_storage(clone as usize),
        "a large clone is young large storage"
    );
    assert!(is_large_object_total_size_for_type(
        parent_total,
        GC_TYPE_ARRAY
    ));
    js_shadow_slot_set(0, ptr_bits(clone as usize));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let clone_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let rewritten = unsafe { (*fields & POINTER_MASK) as usize };

    assert_young_collection(&trace);
    assert_eq!(clone_after, clone as usize, "traced in place, never moved");
    // A cell is old after two young collections. A child written between them
    // is one collection younger than the clone, so it stays young.
    assert!(
        crate::gc::kept_in_place(rewritten, child),
        "the collection must have reached the child through the copied field"
    );
    let child = young_leaf();
    crate::object::js_object_set_field(clone, 0, crate::value::JSValue::from_bits(ptr_bits(child)));
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    let rewritten = unsafe { (*fields & POINTER_MASK) as usize };
    assert_eq!(
        cell_generation(clone as usize),
        Some(crate::pheap::Gen::Old),
        "promoted at its address"
    );
    assert!(
        crate::arena::pointer_in_old_gen(clone as usize),
        "promoted at its address"
    );
    assert!(
        crate::gc::kept_in_place(rewritten, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(rewritten));
    assert!(
        crate::pheap::remset_len() > 0,
        "the promoted clone remembers its still-young child"
    );
}

#[test]
fn malloc_backed_large_closure_capture_in_old_container_survives_copied_minor() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let child = young_leaf();
    let child_total = unsafe { (*header_from_user_ptr(child as *const u8)).size as usize };
    let max_managed_captures = (LARGE_OBJECT_THRESHOLD_BYTES
        - GC_HEADER_SIZE
        - std::mem::size_of::<crate::closure::ClosureHeader>())
        / std::mem::size_of::<u64>();
    let closure = crate::closure::js_closure_alloc(
        &TEST_CAPTURED_SINGLETON_INFO,
        (max_managed_captures + 1) as u32,
    );
    let closure_header = unsafe { header_from_user_ptr(closure as *const u8) };
    unsafe {
        assert_eq!((*closure_header).obj_type, GC_TYPE_CLOSURE);
        assert_eq!((*closure_header).gc_flags & GC_FLAG_ARENA, 0);
        assert!(is_large_object_total_size((*closure_header).size as usize));
    }
    assert!(malloc_user_ptr_tracked(closure as *mut u8));

    crate::closure::js_closure_set_capture_f64(closure, 0, f64::from_bits(ptr_bits(child)));
    let capture_slot = unsafe {
        (closure as *mut u8).add(std::mem::size_of::<crate::closure::ClosureHeader>()) as *mut u64
    };
    let (old_arr, elements) = unsafe { alloc_old_test_array(1) };
    unsafe {
        *elements = ptr_bits(closure as usize);
        layout_note_slot(old_arr as usize, 0, *elements);
        runtime_write_barrier_slot(old_arr as usize, elements as usize, *elements);
    }
    js_shadow_slot_set(0, ptr_bits(old_arr as usize));
    assert!(
        crate::pheap::remset_len() > 0,
        "malloc-backed closure capture write should dirty external slot metadata"
    );

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let captured_after = unsafe { (*capture_slot & POINTER_MASK) as usize };

    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(captured_after, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(captured_after));
    // Two remembered entries since the old→malloc fix: the external
    // capture-page entry (closure→young child) AND the old array's element
    // page (old→malloc edge). The latter is what keeps this malloc-backed
    // closure alive across minor malloc sweeps when the old container is
    // its only referrer.
    // The old array element is a recorded slot now; only the capture page
    // is an owner entry.
    assert_eq!(trace.remembered_set.dirty_pages_before, 1);
    assert_eq!(trace.remembered_set.dirty_pages_scanned, 1);
    // B1: the capture-page owner entry is the one object scanned; the old
    // element is a recorded slot, visited alone.
    assert_eq!(trace.remembered_set.dirty_objects_scanned, 1);
    assert!(
        (1..=1024).contains(&trace.remembered_set.dirty_slots_scanned),
        "two dirty pages (capture page + old element page) should bound copied-minor scanning"
    );
    assert!(
        crate::pheap::remset_len() > 0,
        "old-to-survivor closure capture edge should remain remembered"
    );

    for _ in 0..3 {
        let _ = gc_collect_minor();
    }
    let promoted = unsafe { (*capture_slot & POINTER_MASK) as usize };
    assert!(crate::arena::pointer_in_old_gen(promoted));
    // The capture's external entry clears once the capture points old, but
    // the old array's element page stays remembered: its old→malloc edge
    // must keep protecting the closure from minor malloc sweeps.
    assert!(
        malloc_user_ptr_tracked(closure as *mut u8),
        "malloc-backed closure must remain tracked while its old container lives"
    );
    assert_eq!(
        remembered_set_size(),
        1,
        "only the old→malloc element page should remain remembered once the \
         capture no longer points to young gen"
    );
}

#[test]
fn copied_minor_rewrites_dirty_set_external_element_and_reindexes() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();

    let (child_obj, _child_fields) = unsafe { alloc_nursery_test_object(0) };
    let child = child_obj as usize;
    let child_bits = ptr_bits(child);
    let set = crate::set::js_set_alloc(4);
    crate::set::js_set_add(set, f64::from_bits(child_bits));
    assert_eq!(
        remembered_set_size(),
        0,
        "a young Set store traces its young element itself; nothing is remembered"
    );

    js_shadow_slot_set(0, ptr_bits(set as usize));
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let set_after = (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::set::SetHeader;
    let rewritten_bits = crate::set::js_set_value_at(set_after, 0).to_bits();
    let rewritten = (rewritten_bits & POINTER_MASK) as usize;

    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(set_after as usize, set as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(rewritten, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(rewritten));
    assert_eq!(
        crate::set::js_set_has(set_after, f64::from_bits(child_bits)),
        0
    );
    assert_eq!(
        crate::set::js_set_has(set_after, f64::from_bits(rewritten_bits)),
        1,
        "Set lookup index should be rebuilt after copied-minor rewrites"
    );
}

#[test]
fn test_copying_minor_rewrites_dirty_old_slot_and_keeps_sticky_page() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let child = young_leaf();
    let (old_arr, elements) = unsafe { alloc_old_test_array(1) };
    unsafe {
        *elements = ptr_bits(child);
    }
    js_write_barrier_slot(ptr_bits(old_arr as usize), elements as u64, ptr_bits(child));
    assert!(crate::pheap::remset_len() > 0);

    let _ = gc_collect_minor();
    let rewritten = unsafe { (*elements & POINTER_MASK) as usize };

    assert!(
        crate::gc::kept_in_place(rewritten, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(rewritten));
    assert!(
        crate::pheap::remset_len() > 0,
        "old-to-survivor edge must stay dirty for the next minor"
    );
}

#[test]
fn test_copying_minor_copies_transitive_young_graph() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let arr = crate::array::js_array_alloc(1);
    let child = young_leaf();
    unsafe {
        (*arr).length = 1;
        let elements =
            crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader) as *mut u64;
        *elements = ptr_bits(child);
        layout_note_slot(arr as usize, 0, *elements);
    }
    js_shadow_slot_set(0, ptr_bits(arr as usize));

    let _ = gc_collect_minor();
    let arr_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let child_after = unsafe {
        let elements =
            crate::array::array_elements_ptr(arr_after as *const crate::array::ArrayHeader)
                as *mut u64;
        (*elements & POINTER_MASK) as usize
    };

    assert!(
        crate::gc::kept_in_place(arr_after, arr as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(child_after, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(arr_after));
    assert!(crate::arena::pointer_in_nursery(child_after));
}

#[test]
fn test_copying_minor_moves_layout_masked_transitive_object() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let arr = crate::array::js_array_alloc(1);
    let (child, _child_fields) = unsafe { alloc_nursery_test_object(0) };
    unsafe {
        (*arr).length = 1;
        let elements =
            crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader) as *mut u64;
        *elements = ptr_bits(child as usize);
        layout_note_slot(arr as usize, 0, *elements);
    }
    js_shadow_slot_set(0, ptr_bits(arr as usize));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let arr_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let child_after = unsafe {
        let elements =
            crate::array::array_elements_ptr(arr_after as *const crate::array::ArrayHeader)
                as *mut u64;
        (*elements & POINTER_MASK) as usize
    };

    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(arr_after, arr as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(child_after, child as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(arr_after));
    assert!(crate::arena::pointer_in_nursery(child_after));
}

#[test]
fn test_copying_minor_rewrites_singleton_closure_caches() {
    struct SingletonClosureCacheGuard;

    impl Drop for SingletonClosureCacheGuard {
        fn drop(&mut self) {
            crate::closure::test_clear_singleton_closure_caches();
        }
    }

    let _guard = CopyingNurseryTestGuard::new(1);
    let _cache_guard = SingletonClosureCacheGuard;
    crate::closure::test_clear_singleton_closure_caches();
    gc_register_mutable_root_scanner(crate::closure::scan_singleton_closure_roots_mut);

    let no_capture_func: *const crate::closure::JsFunctionInfo = &TEST_NO_CAPTURE_SINGLETON_INFO;
    let no_capture = crate::closure::js_closure_alloc_singleton(no_capture_func);
    assert_eq!(
        crate::closure::test_singleton_closure_cache_entry(no_capture_func),
        Some(no_capture)
    );

    let captured_value = young_leaf();
    let capture_bits = ptr_bits(captured_value);
    js_shadow_slot_set(0, capture_bits);

    let captured_func: *const crate::closure::JsFunctionInfo = &TEST_CAPTURED_SINGLETON_INFO;
    let captures = [capture_bits];
    let captured = crate::closure::js_closure_alloc_with_captures_singleton(
        captured_func,
        1,
        captures.as_ptr(),
    );
    assert_eq!(
        crate::closure::js_closure_alloc_with_captures_singleton(
            captured_func,
            1,
            captures.as_ptr(),
        ),
        captured,
        "captured singleton cache should hit before GC"
    );

    let before_entries =
        crate::closure::test_captured_singleton_closure_cache_entries(captured_func);
    assert_eq!(before_entries.len(), 1);
    assert_eq!(before_entries[0].0, vec![capture_bits]);
    assert_eq!(before_entries[0].1, captured);

    let capture_slot = unsafe {
        (captured as *mut u8).add(std::mem::size_of::<crate::closure::ClosureHeader>()) as *mut u64
    };
    assert_eq!(unsafe { *capture_slot }, capture_bits);

    activate_malloc_registry_for_tests();
    js_shadow_slot_set(0, 0);
    let _ = gc_collect_minor();

    let no_capture_after = crate::closure::test_singleton_closure_cache_entry(no_capture_func)
        .expect("no-capture singleton cache should remain populated");
    assert!(
        crate::gc::kept_in_place(no_capture_after, no_capture),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        crate::closure::js_closure_alloc_singleton(no_capture_func),
        no_capture_after,
        "no-capture singleton should remain a cache hit across copied-minor"
    );

    let after_entries =
        crate::closure::test_captured_singleton_closure_cache_entries(captured_func);
    assert_eq!(after_entries.len(), 1);
    let captured_after = after_entries[0].1;
    assert_eq!(
        crate::arena::classify_heap_space(captured_after as usize),
        crate::arena::active_survivor_space()
    );
    assert!(
        crate::gc::kept_in_place(captured_after, captured),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );

    let capture_after_slot = unsafe {
        (captured_after as *mut u8).add(std::mem::size_of::<crate::closure::ClosureHeader>())
            as *mut u64
    };
    let capture_after_bits = unsafe { *capture_after_slot };
    let capture_after = (capture_after_bits & POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(capture_after, captured_value),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        crate::arena::classify_heap_space(capture_after),
        crate::arena::active_survivor_space()
    );

    assert_eq!(after_entries[0].1, captured_after);
    assert_eq!(
        after_entries[0].0,
        vec![capture_after_bits],
        "captured-cache key should be rewritten to the moved capture"
    );

    let rewritten_captures = [capture_after_bits];
    assert_eq!(
        crate::closure::js_closure_alloc_with_captures_singleton(
            captured_func,
            1,
            rewritten_captures.as_ptr(),
        ),
        captured_after,
        "future cache lookups should hit with the rewritten capture key"
    );
}

/// Rows of the old copy-only fallback tests: a child that only a copy-only
/// scanner reports is kept, and a malformed word is ignored. Red control: skip
/// `ROOT_SCANNERS` or `FFI_ROOT_SCANNERS` in the root scan.
#[test]
fn copy_only_scanners_keep_their_children_and_a_malformed_word_is_ignored() {
    for ffi in [false, true] {
        let _guard = CopyingNurseryTestGuard::new(0);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        activate_malloc_registry_for_tests();
        let (young, dead) = (young_leaf(), young_leaf());
        let malloc = gc_malloc(
            std::mem::size_of::<crate::closure::ClosureHeader>(),
            GC_TYPE_CLOSURE,
        );
        unsafe { init_test_closure(malloc) };
        let bits = [
            ptr_bits(young),
            0x7FFD_0000_0000_1000,
            ptr_bits(malloc as usize),
        ];
        let _scanner = if ffi {
            TemporaryCopyOnlyRootScanner::ffi_bits(&bits)
        } else {
            TemporaryCopyOnlyRootScanner::rust_bits(&bits)
        };
        let _ = gc_collect_minor();
        assert!(
            cell_generation(young).is_some(),
            "young collection, ffi={ffi}"
        );
        assert!(
            cell_generation(dead).is_none(),
            "premise: it collected, ffi={ffi}"
        );
        full_collection_precise();
        assert!(
            cell_generation(young).is_some(),
            "full collection, ffi={ffi}"
        );
        assert!(malloc_user_ptr_tracked(malloc), "malloc child, ffi={ffi}");
    }
}

/// Red control: count FFI scanners as runtime scanners in the attribution.
#[test]
fn root_sources_count_runtime_ffi_and_handle_roots_separately() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner_with_source(
        scan_runtime_handle_roots_mut,
        MutableRootScannerSource::RuntimeHandles,
    );
    let roots = |rust: usize, ffi: usize, handles: usize| {
        let words = |n: usize| (0..n).map(|_| ptr_bits(young_leaf())).collect::<Vec<_>>();
        let _rust = TemporaryRustMutableRootScanner::new(words(rust));
        let _ffi = TemporaryFfiMutableRootScanner::new(TestFfiMutableRootSlots {
            nanbox_u64_slots: words(ffi),
            ..TestFfiMutableRootSlots::default()
        });
        let scope = RuntimeHandleScope::new();
        let _held: Vec<_> = (0..handles)
            .map(|_| scope.root_raw_mut_ptr(young_leaf() as *mut u8))
            .collect();
        let s = collect_minor_trace(GcTriggerKind::Direct).root_sources;
        [
            s.runtime_mutable_scanners.pointer_roots,
            s.ffi_mutable_scanners.pointer_roots,
            s.runtime_handles.pointer_roots,
        ]
    };
    let base = roots(1, 1, 1);
    let more = roots(3, 5, 8);
    assert_eq!(
        [more[0] - base[0], more[1] - base[1], more[2] - base[2]],
        [2, 4, 7]
    );
}
