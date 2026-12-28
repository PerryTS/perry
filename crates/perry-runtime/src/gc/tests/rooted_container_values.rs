//! #7949 — JS values retained in ordinary Rust containers across allocating
//! calls.
//!
//! ## What these tests have to prove
//!
//! Not "the program didn't crash". A rooting fix is only proven by a value that
//! **survived a collection that actually moved it**: every assertion here runs
//! under a `CopyingNurseryTestGuard`, forces a copying minor with
//! `collect_minor_trace`, and asserts `copied_objects > 0` before believing the
//! survival assertions. A cycle that moved nothing would satisfy the survival
//! assertions vacuously — that is the shape CLAUDE.md calls a presence check
//! rather than a proof.
//!
//! `plain_vec_of_values_is_not_a_root` is the sabotage arm, and it is what makes
//! the rest non-vacuous: the *same* objects, held in a bare `Vec<f64>` instead
//! of a `RootedValues`, keep naming their pre-collection addresses. If the
//! instrument could not tell the two apart, that test would fail.

use super::super::*;
use super::support::*;

use crate::gc::{RootedValues, RuntimeHandleScope};

/// Allocate a young string whose bytes identify it, so a survival assertion can
/// check the value is still the *same object* rather than merely a plausible
/// address.
fn young_named_string(name: &str) -> usize {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32) as usize
}

fn string_value(name: &str) -> f64 {
    f64::from_bits(string_bits(young_named_string(name)))
}

unsafe fn string_ptr_of(value: f64) -> *const crate::StringHeader {
    (value.to_bits() & POINTER_MASK) as *const crate::StringHeader
}

fn register_handle_scanner() {
    gc_register_mutable_root_scanner_with_source(
        scan_runtime_handle_roots_mut,
        MutableRootScannerSource::RuntimeHandles,
    );
}

// ---------------------------------------------------------------------------
// End-to-end: `Object.groupBy` / `Map.groupBy` with a collection inside the
// user callback -- the exact window #7949 names.
// ---------------------------------------------------------------------------

thread_local! {
    static GROUP_BY_COPIED_OBJECTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Stands in for a user callback that allocates enough to trigger a GC: it
/// forces a copying minor on every element, which is where a `Vec<f64>` of
/// already-collected `(key, item)` pairs goes stale.
extern "C" fn group_by_moving_callback(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _item: f64,
    index: f64,
) -> f64 {
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    GROUP_BY_COPIED_OBJECTS.with(|c| c.set(c.get() + trace.copying_nursery.copied_objects));
    // A freshly allocated key string per call, so the key path allocates too.
    if (index as u64) % 2 == 0 {
        string_value("even")
    } else {
        string_value("odd")
    }
}

const GROUP_BY_ELEMENTS: usize = 6;

/// Build `["gb_0", ..., "gb_5"]` rooted in `scope`, plus the callback closure.
fn group_by_inputs(scope: &RuntimeHandleScope) -> (f64, f64) {
    let items = crate::array::js_array_alloc(GROUP_BY_ELEMENTS as u32);
    let items_handle = scope.root_nanbox_f64(f64::from_bits(ptr_bits(items as usize)));
    for i in 0..GROUP_BY_ELEMENTS {
        // Allocate the element FIRST, then re-read the array out of its root:
        // `js_string_from_bytes` can move the array, and `js_array_push` can
        // move it again by growing it.
        let element = crate::value::JSValue::from_bits(string_value(&format!("gb_{i}")).to_bits());
        let arr = (items_handle.get_nanbox_f64().to_bits() & POINTER_MASK)
            as *mut crate::array::ArrayHeader;
        let grown = crate::array::js_array_push(arr, element);
        items_handle.set_nanbox_f64(f64::from_bits(ptr_bits(grown as usize)));
    }
    let closure = crate::closure::js_closure_alloc(crate::fn_info!(group_by_moving_callback, 2), 0);
    let callback_handle = scope.root_nanbox_f64(f64::from_bits(ptr_bits(closure as usize)));
    (
        items_handle.get_nanbox_f64(),
        callback_handle.get_nanbox_f64(),
    )
}

unsafe fn assert_group_contents(group_value: f64, expected: &[usize]) {
    let arr = (group_value.to_bits() & POINTER_MASK) as *const crate::array::ArrayHeader;
    assert!(!arr.is_null(), "group is not an array");
    assert_eq!(
        crate::array::js_array_length(arr) as usize,
        expected.len(),
        "group length"
    );
    for (slot, original_index) in expected.iter().enumerate() {
        let element = crate::array::js_array_get_f64(arr, slot as u32);
        assert_string_bytes(
            string_ptr_of(element),
            format!("gb_{original_index}").as_bytes(),
        );
    }
}
