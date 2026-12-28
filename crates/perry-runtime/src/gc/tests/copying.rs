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
fn root_source_native_stack_slot_has_a_distinct_telemetry_bucket() {
    let mut sources = RootSourcesTraceStats::default();
    root_source_for_mutable_slot(&mut sources, MutableRootSlotKind::NativeStack)
        .record_scan(true, true);

    assert_eq!(sources.compiled_native.slots_scanned, 1);
    assert_eq!(sources.compiled_native.pointer_roots, 1);
    assert_eq!(sources.compiled_native.rewritten_slots, 0);
    assert_eq!(sources.compiled_shadow.slots_scanned, 0);
}
