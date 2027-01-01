//! A collection owed inside an object spread runs once the copy is finished.
//!
//! A layout minted for the copy has no carrier until the result is stamped,
//! and a full trace retires a layout that nothing carries.

use super::super::*;
use super::support::*;
use crate::object::{js_object_alloc_plain, js_object_set_field_by_name, shapes};

/// `{ <prefix>0: 0, <prefix>1: 1, ... }`.
unsafe fn object(prefix: &str, keys: u32) -> f64 {
    let object = js_object_alloc_plain(keys);
    for at in 0..keys {
        let name = format!("{prefix}{at}");
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        js_object_set_field_by_name(object, key, f64::from(at));
    }
    crate::value::js_nanbox_pointer(object as i64)
}

/// The nursery budget outside the spread.
const BUDGET: usize = 64 << 20;

/// Spend the nursery budget and the open run of every size class: the next
/// birth, of any size, leaves its run and meets the collection that is owed.
fn spend_nursery() {
    crate::pheap::set_young_budget(0);
    for size in (8..crate::pheap::MAX_SMALL_BYTES).step_by(8) {
        while !crate::arena::arena_alloc_gc_no_collect(size, 8, GC_TYPE_STRING).is_null() {}
    }
}

unsafe fn receiver(value: f64) -> *mut crate::object::ObjectHeader {
    crate::value::js_nanbox_get_pointer(value) as *mut _
}

#[test]
fn a_full_trace_owed_inside_a_spread_keeps_the_layout_of_the_result() {
    let _lock = global_side_table_test_lock();
    initialize_runtime_fixture();
    let _pacing = policy::force_legacy_gc_pacing();
    let scope = RuntimeHandleScope::new();
    unsafe {
        let prefix = scope.root_nanbox_f64(object("owed_before_", 1));
        let source = scope.root_nanbox_f64(object("owed_source_", 60));
        // A minted layout, one that is there already, and a taken step.
        for round in 0..3 {
            spend_nursery();
            GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
            let collections = gc_collection_count();
            let made = crate::object::js_object_spread_fresh(
                prefix.get_nanbox_f64(),
                source.get_nanbox_f64(),
                0,
            );
            assert!(
                gc_collection_count() > collections,
                "SUBJECT-LIVE CHECK: the owed collection ran in round {round}"
            );
            crate::pheap::set_young_budget(BUDGET);
            let made = scope.root_nanbox_f64(made);
            let layout = shapes::object_shape_stamp(receiver(made.get_nanbox_f64()));
            assert!(
                shapes::shape_record_for_word(layout).is_some(),
                "the result carries a retired layout in round {round}"
            );
            for at in 0..60 {
                let name = format!("owed_source_{at}");
                let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                let object = receiver(made.get_nanbox_f64());
                let value = crate::object::js_object_get_field_by_name(object, key);
                assert_eq!(f64::from_bits(value.bits()), f64::from(at));
            }
        }
    }
}
