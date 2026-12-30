//! A birth writes every inline slot its allocation has, those its shape does not
//! trace yet included. A key add makes such a slot live by a store that logs
//! the word it replaces while a cycle marks: that word is the birth's, never
//! one the memory held before.

use super::super::barrier::satb::{satb_logged_for_tests, satb_marking};
use super::super::*;
use super::support::*;
use crate::object::{ObjectHeader, object_inline_capacity};

fn trace_snapshot() -> GcTriggerSnapshot {
    GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    }
}

unsafe fn fields(obj: *mut ObjectHeader) -> *mut u64 {
    obj.cast::<u8>()
        .add(std::mem::size_of::<ObjectHeader>())
        .cast()
}

const CELLS: usize = 4096;

/// Recycled young memory whose slots name `dead`: births, a store into each
/// slot, no root, one collection. Returns the addresses.
unsafe fn dirty_memory(dead: u64) -> std::collections::HashSet<usize> {
    let mut seen = std::collections::HashSet::new();
    for _ in 0..CELLS {
        let obj = crate::object::js_object_alloc(0, 2);
        for i in 0..object_inline_capacity(obj) as usize {
            fields(obj).add(i).write(dead);
        }
        seen.insert(obj as usize);
    }
    let _no_conservative = ConservativeScanDisabledGuard::new();
    gc_collect_minor();
    seen
}

fn first_store_logs_no_old_word(name: &str, birth: &dyn Fn() -> *mut ObjectHeader) {
    let _guard = GcTestIsolationGuard::new();
    unsafe {
        let (dead, _) = alloc_old_test_object(0);
        let dead_bits = ptr_bits(dead as usize);
        let dirty = dirty_memory(dead_bits);
        let key = crate::string::intern_ascii_literal(b"first");
        let mut state = GcCycleState::new_full(trace_snapshot());
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        for _ in 0..100_000 {
            if satb_marking() {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert!(satb_marking(), "premise: a cycle marks");
        let mut reused = 0;
        for _ in 0..CELLS {
            let obj = birth();
            if !dirty.contains(&(obj as usize)) {
                continue;
            }
            reused += 1;
            for i in 0..object_inline_capacity(obj) as usize {
                assert_ne!(
                    *fields(obj).add(i),
                    dead_bits,
                    "{name}: slot {i} still holds the word of an earlier cell"
                );
            }
            crate::object::js_object_set_field_by_name(obj, key, 1.0);
            assert!(
                !satb_logged_for_tests().contains(&dead_bits),
                "{name}: the first store logged the word of an earlier cell"
            );
        }
        assert!(reused != 0, "{name}: premise: a birth took recycled memory");
        let _ = state.run_to_completion();
    }
}

#[test]
fn the_first_store_of_a_created_object_logs_no_old_word() {
    first_store_logs_no_old_word("Object.create", &|| {
        let proto = crate::object::js_object_alloc(0, 0);
        let made = crate::object::js_object_create(crate::value::js_nanbox_pointer(proto as i64));
        (made.to_bits() & POINTER_MASK) as *mut ObjectHeader
    });
}

#[test]
fn the_first_store_of_a_fast_birth_logs_no_old_word() {
    first_store_logs_no_old_word("fast", &|| crate::object::js_object_alloc_fast(0, 0));
    first_store_logs_no_old_word("fast with parent", &|| {
        crate::object::js_object_alloc_fast_with_parent(0, 0, 0)
    });
}

/// The copy of `{ ...source }` is born with its slots unwritten; the copied
/// values are their first words.
#[test]
fn the_copy_of_a_spread_logs_no_old_word() {
    first_store_logs_no_old_word("spread", &|| unsafe {
        let (child, _) = alloc_old_test_object(0);
        let child = f64::from_bits(ptr_bits(child as usize));
        let source = crate::object::js_object_alloc_plain(2);
        for name in [b"copied_a", b"copied_b"] {
            let key = crate::string::intern_ascii_literal(name);
            crate::object::js_object_set_field_by_name(source, key, child);
        }
        let made = crate::object::js_object_spread_fresh(
            f64::from_bits(crate::value::TAG_UNDEFINED),
            crate::value::js_nanbox_pointer(source as i64),
            0,
        );
        (made.to_bits() & POINTER_MASK) as *mut ObjectHeader
    });
}
