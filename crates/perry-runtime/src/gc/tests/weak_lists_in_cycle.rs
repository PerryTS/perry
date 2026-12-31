//! A copying minor inside an open budgeted full leaves the full its weak
//! tables and weak holders, where they are after the minor.

use super::super::minor_in_cycle::WEAK_HOLD_SABOTAGED;
use super::super::*;
use super::support::*;
use super::trigfull::{
    CHAIN, budgeted_step, is_marked, minors_in_cycle, open_budgeted_full_past_snapshot,
};
use crate::weakref::storage::{WeakStorage, owned_storage};
use crate::weakref::{js_weakmap_get, js_weakmap_new, js_weakmap_set};

const NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0

unsafe fn rooted(bits: u64) -> *mut u64 {
    let root = Box::into_raw(Box::new(bits));
    js_gc_register_global_root(root as i64);
    root
}

/// A rooted chain of old objects: the full still marks long after its roots.
unsafe fn root_old_chain() {
    let mut next = NUMBER;
    for _ in 0..CHAIN {
        let (link, fields) = alloc_old_test_object(1);
        fields.write(next);
        next = ptr_bits(link as usize);
    }
    rooted(next);
}

fn in_a_cycle<R: Send + 'static>(sabotaged: bool, f: unsafe fn() -> R) -> R {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        crate::weakref::test_support::clear_weak_holders();
        WEAK_HOLD_SABOTAGED.with(|s| s.set(sabotaged));
        let result = f();
        WEAK_HOLD_SABOTAGED.with(|s| s.set(false));
        crate::weakref::test_support::clear_weak_holders();
        result
    })
    .join()
    .expect("fixture thread must not panic")
}

fn minor_inside_the_full() {
    let before = minors_in_cycle();
    let _ = gc_collect_minor();
    assert!(
        minors_in_cycle() == before + 1 && gc_budgeted_cycle_active(),
        "premise: the minor ran inside the open full"
    );
}

fn finish_the_full() {
    for _ in 0..1_000_000 {
        if !gc_budgeted_cycle_active() {
            return;
        }
        budgeted_step();
    }
    panic!("the full completes");
}

/// The full has traced an old table and not judged it yet when the minor runs.
/// Is the value of the live key kept?
unsafe fn traced_table_across_a_minor() -> bool {
    let map = rooted(ptr_bits(js_weakmap_new() as usize));
    let (key, _) = alloc_old_test_object(0);
    rooted(ptr_bits(key as usize));
    let (value, value_fields) = alloc_old_test_object(1);
    value_fields.write(NUMBER);
    let _ = js_weakmap_set(
        f64::from_bits(*map),
        f64::from_bits(ptr_bits(key as usize)),
        f64::from_bits(ptr_bits(value as usize)),
    );
    promote_young_space_for_tests();
    root_old_chain();
    let table = owned_storage((*map & POINTER_MASK) as *const _) as usize;
    assert!(
        crate::arena::pointer_in_old_gen(table),
        "premise: the table is old"
    );
    open_budgeted_full_past_snapshot();
    for _ in 0..CHAIN {
        if ephemeron::seed_is_queued(table) {
            break;
        }
        budgeted_step();
    }
    assert!(
        ephemeron::seed_is_queued(table) && !is_marked(value as usize),
        "premise: the table is traced, its value waits for the weak pass"
    );
    minor_inside_the_full();
    finish_the_full();
    crate::gc::mark::heap_objects().contains(&(value as usize))
}

/// A map grows inside the cycle: its new table holds the pair of a dead old key
/// and waits for the full when the minor moves it. Is that pair gone after the
/// full? (No sabotage twin: the table has to follow the minor.)
unsafe fn moved_table_across_a_minor() -> bool {
    grown_table_across_a_minor(0)
}

/// The same with a table too large to copy: the minor retags it old in place.
unsafe fn large_table_across_a_minor() -> bool {
    grown_table_across_a_minor(4000)
}

unsafe fn grown_table_across_a_minor(live_keys: usize) -> bool {
    let map = rooted(ptr_bits(js_weakmap_new() as usize));
    let set = |key: f64| {
        let _ = js_weakmap_set(f64::from_bits(*map), key, f64::from_bits(NUMBER));
    };
    let old_key = || f64::from_bits(ptr_bits(alloc_old_test_object(0).0 as usize));
    let dead = old_key();
    set(dead);
    for _ in 0..live_keys {
        let key = old_key();
        rooted(key.to_bits());
        set(key);
    }
    promote_young_space_for_tests();
    root_old_chain();
    let table = || owned_storage((*map & POINTER_MASK) as *const _) as usize;
    let first = table();
    open_budgeted_full_past_snapshot();
    for _ in 0..10_000 {
        if table() != first {
            break;
        }
        let key = old_key();
        rooted(key.to_bits());
        set(key);
    }
    let before = table();
    assert!(
        before != first && crate::arena::pointer_in_nursery(before),
        "premise: the map grew into a young table"
    );
    minor_inside_the_full();
    assert_eq!(
        (table() == before, crate::arena::pointer_in_old_gen(before)),
        (live_keys != 0, live_keys != 0),
        "premise: the minor moved the table, or retagged the large one old"
    );
    assert!(
        !is_marked((dead.to_bits() & POINTER_MASK) as usize),
        "premise: nothing marked the dead key"
    );
    finish_the_full();
    let table = table() as *mut WeakStorage;
    (0..(*table).len as usize).all(|i| (*(*table).entries().add(i)).key != dead.to_bits())
}

/// The full traced a young table and noted its owner entry; then the minor
/// moves the table. Is the old address in the remembered set after the full?
unsafe fn noted_table_across_a_minor() -> bool {
    let map = rooted(ptr_bits(js_weakmap_new() as usize));
    let set_young_value = || {
        let (key, _) = alloc_old_test_object(0);
        rooted(ptr_bits(key as usize));
        let value = f64::from_bits(ptr_bits(js_weakmap_new() as usize));
        let _ = js_weakmap_set(
            f64::from_bits(*map),
            f64::from_bits(ptr_bits(key as usize)),
            value,
        );
    };
    set_young_value();
    promote_young_space_for_tests();
    let table = || owned_storage((*map & POINTER_MASK) as *const _) as usize;
    let first = table();
    open_budgeted_full_past_snapshot();
    for _ in 0..10_000 {
        if table() != first {
            break;
        }
        set_young_value();
    }
    let before = table();
    assert!(
        before != first && crate::arena::pointer_in_nursery(before),
        "premise: the map grew into a young table"
    );
    let header = before - GC_HEADER_SIZE;
    let noted = || {
        policy::with_open_full(|full| {
            full.full_mark_remembered_for_tests()
                .is_some_and(|s| s.external_pages.iter().any(|&(owner, _)| owner == header))
        })
        .unwrap_or(false)
    };
    for _ in 0..1_000_000 {
        if noted() || !gc_budgeted_cycle_active() {
            break;
        }
        budgeted_step();
    }
    assert!(noted(), "premise: the full noted the young table");
    minor_inside_the_full();
    assert_ne!(table(), before, "premise: the minor moved the table");
    finish_the_full();
    barrier::remembered_dirty_snapshot::<false>()
        .external_dirty_entries
        .iter()
        .any(|&(_, owner)| owner == header)
}

/// The full noted a large young table; the minor retags it old and moves its
/// value, which stays young. Does the table still name that value after the
/// full and one more minor?
unsafe fn promoted_table_keeps_its_young_value() -> bool {
    let map = rooted(ptr_bits(js_weakmap_new() as usize));
    let set = |value: u64| {
        let (key, _) = alloc_old_test_object(0);
        let key = f64::from_bits(*rooted(ptr_bits(key as usize)));
        let _ = js_weakmap_set(f64::from_bits(*map), key, f64::from_bits(value));
        key
    };
    for _ in 0..4000 {
        set(NUMBER);
    }
    promote_young_space_for_tests();
    let table = || owned_storage((*map & POINTER_MASK) as *const _) as usize;
    let first = table();
    open_budgeted_full_past_snapshot();
    for _ in 0..10_000 {
        if table() != first {
            break;
        }
        set(NUMBER);
    }
    let before = table();
    assert!(
        before != first && crate::arena::pointer_in_nursery(before),
        "premise: the map grew into a young table"
    );
    let (value, fields) = alloc_nursery_test_object(1);
    fields.write(NUMBER);
    let key = set(ptr_bits(value as usize));
    let held = || js_weakmap_get(f64::from_bits(*map), key).to_bits() & POINTER_MASK;
    let header = before - GC_HEADER_SIZE;
    let noted = || {
        policy::with_open_full(|full| {
            full.full_mark_remembered_for_tests()
                .is_some_and(|s| s.external_pages.iter().any(|&(owner, _)| owner == header))
        })
        .unwrap_or(false)
    };
    for _ in 0..1_000_000 {
        if noted() || !gc_budgeted_cycle_active() {
            break;
        }
        budgeted_step();
    }
    assert!(noted(), "premise: the full noted the young table");
    minor_inside_the_full();
    assert!(
        table() == before && crate::arena::pointer_in_old_gen(before),
        "premise: the minor retagged the table old"
    );
    let moved = held() as usize;
    assert!(
        moved != value as usize && crate::arena::pointer_in_nursery(moved),
        "premise: the value moved and is young"
    );
    finish_the_full();
    let _ = gc_collect_minor();
    let last = held() as usize;
    assert_ne!(last, moved, "premise: the last minor moved the value");
    let fields = (last as *const u8).add(std::mem::size_of::<crate::object::ObjectHeader>());
    crate::gc::mark::heap_objects().contains(&last) && fields.cast::<u64>().read() == NUMBER
}

const REFS: usize = 64;

/// Young WeakRefs to dead old targets; the minor moves them after the full
/// took its list of weak holders. How many does the full still clear?
unsafe fn moved_holders_across_a_minor() -> usize {
    let refs: Vec<*mut u64> = (0..REFS)
        .map(|_| {
            let (target, _) = alloc_old_test_object(0);
            let target = f64::from_bits(ptr_bits(target as usize));
            rooted(ptr_bits(crate::weakref::js_weakref_new(target) as usize))
        })
        .collect();
    open_budgeted_full_past_snapshot();
    crate::weakref::test_support::reset_full_weak_processing_work_units();
    for _ in 0..1_000_000 {
        if crate::weakref::test_support::full_weak_processing_work_units() >= 1 {
            break;
        }
        budgeted_step();
    }
    let before: Vec<u64> = refs.iter().map(|&r| *r).collect();
    minor_inside_the_full();
    assert!(
        refs.iter().zip(&before).all(|(&r, &b)| *r != b),
        "premise: the minor moved the holders"
    );
    finish_the_full();
    refs.iter()
        .filter(|&&r| {
            crate::weakref::js_weakref_deref(f64::from_bits(*r)).to_bits()
                == crate::value::TAG_UNDEFINED
        })
        .count()
}

#[test]
fn a_queued_table_comes_back_after_a_minor() {
    assert!(in_a_cycle(false, traced_table_across_a_minor));
}

#[test]
fn the_queued_table_fixture_notices_a_missing_hold() {
    assert!(!in_a_cycle(true, traced_table_across_a_minor));
}

#[test]
fn a_weak_table_the_minor_moved_is_still_judged_by_the_full() {
    assert!(in_a_cycle(false, moved_table_across_a_minor));
}

#[test]
fn a_large_weak_table_the_minor_promoted_is_still_judged_by_the_full() {
    assert!(in_a_cycle(false, large_table_across_a_minor));
}

#[test]
fn the_owner_entry_follows_a_moved_weak_table() {
    assert!(!in_a_cycle(false, noted_table_across_a_minor));
}

#[test]
fn a_weak_table_the_minor_promoted_keeps_its_young_value() {
    assert!(in_a_cycle(false, promoted_table_keeps_its_young_value));
}

#[test]
fn weak_refs_the_minor_moved_are_still_cleared_by_the_full() {
    assert_eq!(in_a_cycle(false, moved_holders_across_a_minor), REFS);
}

#[test]
fn the_weak_ref_fixture_notices_a_missing_hold() {
    assert!(in_a_cycle(true, moved_holders_across_a_minor) < REFS);
}
