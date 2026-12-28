//! #7154 — publishing a pointer into a GC-traced payload slot must RECORD it.
//!
//! Invariant under test:
//!
//! > Any store that publishes a pointer-bearing value into a slot the collector
//! > traces (an object field, an array element, a closure capture) must go
//! > through the barriered store helper, so the store both records the layout
//! > bit (`layout_note_slot`) and dirties the remembered-set page
//! > (`runtime_write_barrier_slot`). A raw `*slot = bits` breaks it silently.
//!
//! Why a raw store is fatal rather than merely conservative: every heap object
//! is allocated in `GC_LAYOUT_POINTER_FREE` and only leaves that state when a
//! store *records* a pointer. `heap_payload_slot_selection` short-circuits on
//! `POINTER_FREE` and skips the WHOLE payload without consulting any mask, so a
//! raw store leaves the child untraced: the evacuating young-generation minor
//! neither keeps it alive nor rewrites the slot when it moves. The next read of
//! that slot returns a pointer into reclaimed nursery memory — `TypeError:
//! value is not a function` at a call site with no relation to the store, or a
//! SIGSEGV inside the collector on a later cycle.
//!
//! Both cases below were live offenders found with `PERRY_GC_FROMSPACE_SCAN=1`
//! on a Perry-compiled zod workload (294 dangling closure-capture edges per
//! cycle, deterministic SIGSEGV; clean under `PERRY_GC_MOVING_LOOP_POLLS=0`).
//!
//! The first assertion in each test is the *deterministic* one: it interrogates
//! the collector's own child-slot enumerator directly, so it is red on the raw
//! store regardless of GC timing or conservative-stack pinning. The survival
//! assertions that follow are the end-to-end check and are gated on the cycle
//! having actually copied something.

use super::*;

extern "C" fn test_bound_method_body(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    0.0
}

/// Addresses of the slots the collector says it will visit inside `user_ptr`'s
/// payload. A `POINTER_FREE` payload yields an empty list — that is exactly the
/// failure mode this file guards.
unsafe fn enumerated_child_slots(user_ptr: usize) -> Vec<usize> {
    test_heap_child_slots_for_user(user_ptr as *mut u8)
        .into_iter()
        .filter_map(|slot| match slot {
            HeapChildSlot::Child(p, _) => Some(p as usize),
            HeapChildSlot::PointerFreeRange(_) => None,
        })
        .collect()
}

/// Address of the owned entry holding `key`; it has its storage cell's generation.
fn weak_entry_addr_for(map: f64, key: f64) -> usize {
    unsafe {
        let owner = (map.to_bits() & POINTER_MASK) as *const crate::ObjectHeader;
        let table = crate::weakref::storage::owned_storage(owner);
        if table.is_null() {
            return 0;
        }
        (*table)
            .find(key.to_bits())
            .map_or(0, |(_, entry)| entry as usize)
    }
}

/// A freshly allocated closure's capture slots must read as a non-pointer
/// sentinel, not raw recycled arena bytes: anything that decodes payload words
/// (the conservative scan, `PERRY_GC_FROMSPACE_SCAN`, a later whole-range layout
/// rebuild) would otherwise follow garbage as a reference. Mirrors #7138's
/// HOLE-initialisation of unused array capacity.
#[test]
fn test_fresh_closure_capture_slots_are_initialized_7154() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let closure = crate::closure::js_closure_alloc(crate::fn_info!(test_bound_method_body, 0), 3);
    unsafe {
        let slots = crate::closure::closure_capture_slots_mut(closure);
        for i in 0..3 {
            assert_eq!(
                *slots.add(i),
                crate::value::TAG_UNDEFINED,
                "#7154: fresh closure capture slot {i} must be undefined-initialized"
            );
        }
    }
}
