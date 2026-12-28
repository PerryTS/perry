//! Owned prototype words survive relocation through each owner's property bag.
//! The owner and prototype movement premises make stale words observable.

use super::super::*;
use super::support::*;

/// Retargeting any array-like latches the process-wide "an array somewhere has
/// a custom `[[Prototype]]`" flag and stands the index fast paths down for the
/// rest of the binary (see `ArrayPrototypeLatchGuard` in `dyn_eval/tests.rs`).
/// Restore what the test found.
struct ArrayPrototypeLatchRestore {
    latch: bool,
    invalidated: u8,
}

impl ArrayPrototypeLatchRestore {
    fn capture() -> Self {
        Self {
            latch: crate::object::prototype_chain::array_static_proto_recorded(),
            invalidated: crate::array::PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED
                .load(std::sync::atomic::Ordering::Relaxed),
        }
    }
}

impl Drop for ArrayPrototypeLatchRestore {
    fn drop(&mut self) {
        crate::object::prototype_chain::test_swap_array_static_proto_recorded(self.latch);
        crate::array::test_swap_array_index_fast_path_invalidated(self.invalidated);
    }
}

/// A small `JSON.parse`-shaped lazy array: small enough that its cluster is
/// born in the nursery (`json_tape::lazy_cluster_is_old`), so a copying minor
/// moves it.
fn nursery_lazy_array(input: &[u8]) -> usize {
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    crate::json_tape::with_built_tape(input, |tape| unsafe {
        crate::json_tape::alloc_lazy_array(
            tape,
            0,
            crate::json_tape::count_array_length(tape, 0),
            text,
        )
    })
    .expect("valid JSON should build a tape") as usize
}

fn obj_type_at(user: usize) -> u8 {
    unsafe { (*header_from_user_ptr(user as *const u8)).obj_type }
}

const MARKER: f64 = 10362.0;

fn marked_prototype() -> usize {
    let proto = crate::object::js_object_alloc(0, 1);
    crate::object::js_object_set_field(proto, 0, crate::value::JSValue::number(MARKER));
    proto as usize
}

/// `CopyingNurseryTestGuard` starts with an empty root scanner registry. But
/// `Object.setPrototypeOf` and `Object.getPrototypeOf` on a builtin owner build
/// intrinsics lazily inside the window, and that mints key strings in the
/// thread's string atom table. Without that table's scanner, a copying minor
/// frees the atoms while the table still names them. The next intrinsic build
/// then takes a freed address as a key, and a key list later reads a garbage
/// length from it, up to the end of the 2 MiB block (#12137).
///
/// Register these tables as `gc_init` does: the atom and intern table holds
/// its strings, and the shape table and canonical keys trie follow moved keys
/// arrays. (The same lazy build also memoizes the intrinsic prototypes as raw
/// addresses; every scoped test window registers that cache's scanner itself,
/// see `ScopedRootScannerRegistryGuard::new`.)
fn register_key_table_scanners() {
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
}

fn custom_proto_bit(user: usize) -> u16 {
    let reserved =
        unsafe { (*crate::gc::header_from_trusted_user_ptr(user as *const u8))._reserved };
    reserved & crate::gc::GC_ARRAY_CUSTOM_PROTO
}

#[test]
fn an_owned_prototype_moves_with_its_array() {
    prototype_edge();
}

fn prototype_edge() {
    let _serialized = crate::array::test_serialize();
    let _feedback = crate::typed_feedback::typed_feedback_test_lock();
    let _latch = ArrayPrototypeLatchRestore::capture();
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_key_table_scanners();
    let owner = crate::array::js_array_alloc(8) as usize;
    js_shadow_slot_set(0, ptr_bits(owner));
    let proto = marked_prototype();
    crate::object::prototype_chain::object_set_static_prototype(owner, ptr_bits(proto));
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    let moved = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(moved, owner),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let bits = crate::object::prototype_chain::object_static_prototype(moved)
        .expect("owner retains prototype");
    assert_ne!((bits & POINTER_MASK) as usize, proto);
    assert_eq!(
        crate::object::js_object_get_field(
            (bits & POINTER_MASK) as *const crate::object::ObjectHeader,
            0
        )
        .bits(),
        MARKER.to_bits()
    );
    let fresh = crate::array::js_array_alloc(8) as usize;
    assert_eq!(
        crate::object::prototype_chain::object_static_prototype(fresh),
        None
    );
}
