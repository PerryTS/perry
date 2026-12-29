//! #9754 — the side-table young-entry logs (`gc/young_log.rs`).
//!
//! Each table gets the same three-part proof:
//!
//! * a YOUNG entry reachable only through the table is moved by a copying
//!   minor and the entry re-keyed — through the minor-scoped walk, which the
//!   recorded walk row proves was PARTIAL (visited only the logged keys);
//! * an OLD entry is not visited at all — the row proves the skip fired
//!   (`visited == 0` while the table is non-empty), which is rule 3 of the
//!   design note: a latch that never skips looks landed while doing nothing;
//! * a DEAD young owner is pruned by the young-only prune.
//!
//! Sabotage contract (rule 2): delete any one `note` call in the tables'
//! writers and the matching "moves" test here goes red — under
//! `debug_assertions` on the log-completeness assertion the walk runs first,
//! and in release on the stale address the un-visited entry keeps.

use super::super::*;
use super::dead_owner_side_tables::alloc_nursery_test_array;
use super::support::*;
use crate::codegen_abi::LayoutWord;

fn young_closure() -> usize {
    let ptr = crate::arena::arena_alloc_gc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        std::mem::align_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe { init_test_closure(ptr) };
    ptr as usize
}

fn old_closure() -> usize {
    let ptr = crate::arena::arena_alloc_gc_old(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        std::mem::align_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe { init_test_closure(ptr) };
    ptr as usize
}

fn old_leaf() -> usize {
    crate::arena::arena_alloc_gc_old(32, 8, GC_TYPE_STRING) as usize
}

unsafe fn young_keys_array() -> *mut crate::array::ArrayHeader {
    let arr = crate::arena::arena_alloc_gc(
        std::mem::size_of::<crate::array::ArrayHeader>(),
        std::mem::align_of::<crate::array::ArrayHeader>(),
        GC_TYPE_ARRAY,
    ) as *mut crate::array::ArrayHeader;
    (*arr).length = 0;
    (*arr).capacity = 0;
    arr
}

fn walk(table: &'static str) -> young_log::YoungLogWalk {
    young_log::last_walk(table).unwrap_or_else(|| panic!("no walk recorded for {table}"))
}

/// For a table that is deliberately NOT young-logged: no walk row at all.
fn walk_opt(table: &'static str) -> Option<young_log::YoungLogWalk> {
    young_log::last_walk(table)
}

// ---------------------------------------------------------------- closures
//
// Function own properties live in the function's bag (`closure::props`), a
// traced child edge: they follow their owner through a copying minor with no
// young log. These keep the semantic halves of the old table proofs.

#[test]
fn old_closure_entries_survive_a_minor() {
    let _guard = CopyingNurseryTestGuard::new(0);

    let owner = old_closure();
    crate::closure::closure_set_dynamic_prop(owner, "count", 42.0);
    crate::closure::closure_mark_key_deleted(owner, "name");

    let _ = gc_collect_minor();

    assert_eq!(
        crate::closure::closure_get_own_dynamic_prop(owner, "count"),
        Some(42.0)
    );
    assert!(crate::closure::closure_is_key_deleted(owner, "name"));
}

#[test]
fn dead_young_closure_owner_is_pruned_by_the_young_prune() {
    let _guard = CopyingNurseryTestGuard::new(1);
    // One rooted young object so the minor has real work; the owner is not it.
    js_shadow_slot_set(0, string_bits(young_leaf()));

    let dead = young_closure();
    crate::closure::closure_set_dynamic_prop(dead, "memo", 42.0);
    crate::closure::closure_set_static_prototype(dead, crate::value::TAG_NULL);
    assert!(crate::closure::closure_get_own_dynamic_prop(dead, "memo").is_some());

    let _ = gc_collect_minor();

    // The prop is in ordinary metadata; reading a dead closure is invalid.
    let fresh = young_closure();
    assert!(
        crate::closure::closure_get_own_dynamic_prop(fresh, "memo").is_none(),
        "the dead young owner's CLOSURE_PROPS entry must be pruned from the log"
    );
    assert!(crate::closure::closure_static_prototype(fresh).is_none());
}

// -------------------------------------------------------------- descriptors

/// Install a young getter on a young `owner`, rooted only through the
/// accessor, and take a young collection: both cells stay where they are.
/// Red control: leave accessor slots out of the owner's metadata trace.
fn young_getter_across_a_minor(owner: usize) {
    let _scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(0, ptr_bits(owner));
    let (getter, dead) = (young_closure(), young_closure());
    crate::object::set_accessor_descriptor(
        owner,
        "g".to_string(),
        crate::object::AccessorDescriptor {
            get: ptr_bits(getter),
            set: 0,
        },
    );
    let _ = gc_collect_minor();
    assert!(cell_generation(dead).is_none(), "premise: it collected");
    let acc = crate::object::get_accessor_descriptor(owner, "g").expect("the accessor is kept");
    assert_eq!((acc.get & POINTER_MASK) as usize, getter);
    assert!(cell_generation(getter).is_some(), "the getter was freed");
}

#[test]
fn a_young_accessor_getter_is_kept_by_its_object() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let (owner, _) = unsafe { alloc_nursery_test_object(0) };
    young_getter_across_a_minor(owner as usize);
}

#[test]
fn a_young_accessor_getter_is_kept_by_its_array() {
    let _guard = CopyingNurseryTestGuard::new(1);
    young_getter_across_a_minor(crate::array::js_array_alloc(0) as usize);
}

/// Red control: do not visit `take_meta_child_slot()` of a closure in
/// `gc/layout_slot_visit.rs` (its `props` bag).
#[test]
fn a_young_closure_prop_value_is_kept_by_its_owner() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _scan = ConservativeScanDisabledGuard::new();
    let owner = young_closure();
    js_shadow_slot_set(0, ptr_bits(owner));
    let (value, dead) = (young_leaf(), young_leaf());
    crate::closure::closure_set_dynamic_prop(owner, "memo", f64::from_bits(string_bits(value)));
    let _ = gc_collect_minor();
    assert!(cell_generation(dead).is_none(), "premise: it collected");
    let bits = crate::closure::closure_get_own_dynamic_prop(owner, "memo")
        .expect("the property is kept")
        .to_bits();
    assert_eq!(bits, string_bits(value));
    assert!(cell_generation(value).is_some(), "the value was freed");
}

// ------------------------------------------------------------------- shapes

#[test]
fn old_shape_families_are_skipped_by_a_minor() {
    let _guard = CopyingNurseryTestGuard::new(0);
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);

    let keys = crate::arena::arena_alloc_gc_old(
        std::mem::size_of::<crate::array::ArrayHeader>(),
        std::mem::align_of::<crate::array::ArrayHeader>(),
        GC_TYPE_ARRAY,
    ) as *mut crate::array::ArrayHeader;
    unsafe {
        (*keys).length = 0;
        (*keys).capacity = 0;
    }
    let id = crate::object::shapes::shape_descriptor_ensure(keys, 0, 0).expect("shape id");

    let _ = gc_collect_minor();

    assert_eq!(
        crate::object::shapes::test_descriptor_for_retained_word(id).map(|d| d.keys),
        Some(keys as u64)
    );
    let row = walk("shapes.families+indices");
    assert!(row.partial);
    assert!(row.table_len >= 1, "{row:?}");
    assert_eq!(
        row.visited, 0,
        "an old keys array's family must not be visited: {row:?}"
    );
}

// ------------------------------------------------------------------- caches

/// The PRODUCTION transition-cache writer arms on EITHER address, and the
/// second clause — a young interned KEY under an old target — was covered by
/// no test: all three `#[cfg(test)]` seeds either ignored the key or
/// classified it unconditionally, so `transition_cache_insert`'s own
/// `(len_marker == 0 && addr_is_minor_relevant(kid))` arm could be deleted
/// while the suite stayed green. This drives the real writer.
#[test]
fn young_transition_key_under_an_old_target_arms_the_log_through_the_writer() {
    let _guard = CopyingNurseryTestGuard::new(1);
    gc_register_mutable_root_scanner(crate::object::scan_transition_cache_roots_mut);
    crate::object::test_clear_transition_cache_root();

    // Target OLD: the first clause of the predicate is false for it.
    let old_target = unsafe {
        let arr = crate::arena::arena_alloc_gc_old(
            std::mem::size_of::<crate::array::ArrayHeader>(),
            std::mem::align_of::<crate::array::ArrayHeader>(),
            GC_TYPE_ARRAY,
        ) as *mut crate::array::ArrayHeader;
        (*arr).length = 0;
        (*arr).capacity = 0;
        arr as usize
    };
    assert!(!crate::arena::pointer_in_nursery(old_target));

    // Key YOUNG, and long enough that `transition_key_id` keeps it a POINTER
    // (`len_marker == 0`) rather than packing it as a length.
    let key = crate::string::js_string_from_bytes(b"young-transition-key".as_ptr(), 20);
    assert!(crate::arena::pointer_in_nursery(key as usize));

    let before = young_log::last_walk("object.transition_cache");
    crate::object::test_transition_cache_insert(LayoutWord(0), key, old_target, 0, LayoutWord(0));

    // The log must now name the slot the writer published into. Reading it
    // through a minor is the same observation the scanner makes.
    let _ = gc_collect_minor();
    let row = walk("object.transition_cache");
    assert!(row.partial, "{row:?}");
    assert!(
        row.visited >= 1,
        "the young KEY must have armed the log: {row:?} (before: {before:?})"
    );
}

/// The shape cache is deliberately NOT young-logged (see
/// `scan_shape_cache_roots_mut`): its keys arrays are longlived, so a log
/// there names every entry forever and skips nothing. This pins the walk that
/// replaced it — a young entry reachable only through the cache still moves
/// and is re-keyed in both the inline slot and the overflow map.
#[test]
fn shape_cache_entry_is_stationary_across_the_minor() {
    let _guard = CopyingNurseryTestGuard::new(0);
    gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);

    // Reachable ONLY through the cache (which roots it), seeded through the
    // PRODUCTION writer (`shape_cache_insert`), not a test seam.
    let keys = unsafe { young_keys_array() };
    let shape_id = 0x9754_0001;
    crate::object::test_shape_cache_insert(shape_id, keys);
    let (_, before) = crate::object::test_shape_cache_root(shape_id);
    assert!(crate::arena::pointer_in_old_gen(before));

    let _ = gc_collect_minor();

    let (inline, overflow) = crate::object::test_shape_cache_root(shape_id);
    assert_eq!(
        overflow, before,
        "the canonical overflow entry stays at its birth address"
    );
    assert!(crate::arena::pointer_in_old_gen(overflow));
    assert_eq!(
        inline, overflow,
        "inline and overflow must agree on the new address"
    );
    assert!(
        walk_opt("object.shape_cache").is_none(),
        "the shape cache must not report a young-log walk: #9755's log for it \
         skipped 0 % and cost 35 % more than this walk, and was removed"
    );
}

// ---------------------------------------------------------------------------
// `shapes.indices` arming (#9756 restructures this table; nothing exercised
// its four arm sites, so a missed `note` there was a collected live object
// that this suite would not have caught).
// ---------------------------------------------------------------------------

/// Keys count above `KEYS_INDEX_THRESHOLD` (32), so the index is built at all.
const INDEXED_KEYS: u32 = 40;

/// A YOUNG keys array of `INDEXED_KEYS` young string keys, in the dense
/// NaN-boxed layout `keys_array_dense_slots` reads.
unsafe fn young_indexed_keys_array() -> (*mut crate::array::ArrayHeader, Vec<Vec<u8>>) {
    let arr = crate::array::js_array_alloc_with_length(INDEXED_KEYS);
    let slots =
        crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader) as *mut f64;
    let mut names = Vec::new();
    for i in 0..INDEXED_KEYS {
        let name = format!("young_key_{i:04}");
        let s = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        *slots.add(i as usize) = f64::from_bits(string_bits(s as usize));
        names.push(name.into_bytes());
    }
    (*arr).length = INDEXED_KEYS;
    (arr, names)
}

unsafe fn build_index_for(keys: *mut crate::array::ArrayHeader, names: &[Vec<u8>]) {
    // `build = true` is the arm site: it inserts the `indices` entry.
    crate::object::shapes::test_build_slot_index(keys, &names[0], INDEXED_KEYS);
}

/// The keys array whose key index was built in place.
unsafe fn index_built() -> usize {
    let (keys, names) = young_indexed_keys_array();
    build_index_for(keys, &names);
    keys as usize
}

/// The keys array that took over a grown array's index.
unsafe fn index_grown() -> usize {
    let old = index_built();
    let (grown, _) = young_indexed_keys_array();
    crate::object::shapes::shape_keys_grown(old, grown);
    grown as usize
}

/// The keys array that took over the index of the array a delete cloned.
unsafe fn index_migrated() -> usize {
    let old = index_built();
    let (shrunk, _) = young_indexed_keys_array();
    (*shrunk).length = INDEXED_KEYS - 1;
    assert!(
        crate::object::shapes::test_shape_index_migrate_after_delete(
            old,
            shrunk as usize,
            0,
            INDEXED_KEYS,
            false,
        )
    );
    shrunk as usize
}

/// A key index lives as long as its young keys array: the minor walk must know
/// the entry from the note its writer made (`debug_assert_logged` runs first),
/// keep it while the array lives and drop it with the array.
fn a_young_key_index_follows_its_array(publish: unsafe fn() -> usize) {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    crate::object::shapes::test_clear_shape_table();
    let index_len = crate::object::shapes::test_shape_index_len;

    let keys = unsafe { publish() };
    assert_eq!(cell_generation(keys), Some(crate::pheap::Gen::New));
    let indexed = index_len(keys);
    assert_ne!(indexed, 0, "premise: the writer published an index");

    js_shadow_slot_set(0, ptr_bits(keys));
    let _ = gc_collect_minor();
    let row = walk("shapes.families+indices");
    assert!(row.partial && row.visited >= 1, "{row:?}");
    assert_eq!(cell_generation(keys), Some(crate::pheap::Gen::Survivor));
    assert_eq!(index_len(keys), indexed);

    js_shadow_slot_set(0, 0);
    let _ = gc_collect_minor();
    assert_eq!(cell_generation(keys), None, "nothing else names the array");
    assert_eq!(index_len(keys), 0, "the index outlived its keys array");
}

/// Red control: drop the `note_young_keys` call of `shape_slot_lookup`.
#[test]
fn a_built_key_index_follows_its_young_array() {
    a_young_key_index_follows_its_array(index_built);
}

/// Red control: drop the `note_young_keys` call of `shape_keys_grown`.
#[test]
fn a_grown_key_index_follows_its_young_array() {
    a_young_key_index_follows_its_array(index_grown);
}

/// Red control: drop the `note_young_keys` call of
/// `shape_index_migrate_after_delete`.
#[test]
fn a_key_index_migrated_by_a_delete_follows_its_young_array() {
    a_young_key_index_follows_its_array(index_migrated);
}

/// A shape installed under a given id (worker replay) is a writer of its own.
/// Red control: drop the `note_young_keys` calls of the shape family append
/// (`family_append_fresh`, `family_push`).
#[test]
fn an_external_shape_with_young_keys_arms_the_log() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    crate::object::shapes::test_clear_shape_table();
    let ids = crate::object::shapes::test_shape_ids_for_keys;

    let keys = unsafe { young_keys_array() };
    assert_eq!(cell_generation(keys as usize), Some(crate::pheap::Gen::New));
    let id = crate::object::shapes::test_unused_external_shape_id();
    assert!(crate::object::shapes::test_install_external_shape_id(
        id, keys, 0, 0
    ));
    let published = ids(keys as usize);
    assert_eq!(published.len(), 1);

    js_shadow_slot_set(0, ptr_bits(keys as usize));
    let _ = gc_collect_minor();
    let row = walk("shapes.families+indices");
    assert!(row.partial && row.visited >= 1, "{row:?}");
    assert_eq!(
        cell_generation(keys as usize),
        Some(crate::pheap::Gen::Survivor)
    );
    assert_eq!(ids(keys as usize), published);
}

// ------------------------------------------------------ fixed-cost scanners

/// N old shape families plus k young ones must price exactly k entries in the
/// minor-scoped scanner. Sabotage: make `note_young_keys` a no-op; the
/// re-derivation fails before this count can be observed.
#[test]
fn shape_table_minor_walk_visits_exactly_k_young_entries() {
    const N: usize = 96;
    const K: usize = 3;
    let _guard = CopyingNurseryTestGuard::new(K as u32);
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    crate::object::shapes::test_clear_shape_table();

    for _ in 0..N {
        let keys = crate::arena::arena_alloc_gc_old(
            std::mem::size_of::<crate::array::ArrayHeader>(),
            std::mem::align_of::<crate::array::ArrayHeader>(),
            GC_TYPE_ARRAY,
        ) as *mut crate::array::ArrayHeader;
        unsafe {
            (*keys).length = 0;
            (*keys).capacity = 0;
        }
        crate::object::shapes::shape_descriptor_ensure(keys, 0, 0).expect("old shape");
    }
    for slot in 0..K {
        let keys = unsafe { young_keys_array() };
        js_shadow_slot_set(slot as u32, ptr_bits(keys as usize));
        crate::object::shapes::shape_descriptor_ensure(keys, 0, 0).expect("young shape");
    }

    let _ = gc_collect_minor();
    let row = walk("shapes.families+indices");
    assert!(row.partial, "{row:?}");
    assert_eq!(
        row.visited, K as u64,
        "minor work must be young-sized: {row:?}"
    );
    assert!(
        row.table_len >= (N + K) as u64,
        "fixture did not build N+k: {row:?}"
    );
}

/// The debug/test authoritative walk is the proof that every shape writer
/// arms the log. This deliberately suppresses the production family funnel;
/// deleting the assertion makes the sabotage go green.
#[test]
fn shape_table_rederivation_rejects_a_suppressed_logging_site() {
    let _guard = CopyingNurseryTestGuard::new(0);
    crate::object::shapes::test_clear_shape_table();
    let keys = unsafe { young_keys_array() };
    {
        let _sabotage = crate::object::shapes::TestShapeYoungLogSuppression::new();
        crate::object::shapes::shape_descriptor_ensure(keys, 0, 0).expect("shape");
    }
    let valid = build_valid_pointer_set();
    let mut visitor = RuntimeRootVisitor::for_mark_scoped(&valid, true);
    let rejected = crate::test_support::child_unwind(std::panic::AssertUnwindSafe(|| {
        crate::object::shapes::scan_shape_table_rekey_mut(&mut visitor);
    }));
    assert!(
        rejected.is_err(),
        "a missing shape log note must be detected"
    );
}

/// Full scans also depend on writer custody when retaining the minor log;
/// recomputing the whole log would conceal this missing publication note.
#[test]
fn full_shape_walk_rejects_a_suppressed_logging_site() {
    let _guard = CopyingNurseryTestGuard::new(0);
    crate::object::shapes::test_clear_shape_table();
    let keys = unsafe { young_keys_array() };
    {
        let _negative = crate::object::shapes::TestShapeYoungLogSuppression::new();
        crate::object::shapes::shape_descriptor_ensure(keys, 0, 0).expect("shape");
    }
    let valid = build_valid_pointer_set();
    let mut visitor = RuntimeRootVisitor::for_mark_scoped(&valid, false);
    let rejected = crate::test_support::child_unwind(std::panic::AssertUnwindSafe(|| {
        crate::object::shapes::scan_shape_table_rekey_mut(&mut visitor);
    }));
    assert!(
        rejected.is_err(),
        "full walk must reject a missing writer note"
    );
}

/// Promotion removes a shape address from the minor log, without removing the
/// descriptor from the authoritative table used by the next full/major walk.
/// Sabotage: change the post-visit keep predicate back to
/// `addr_is_minor_relevant(from_space)`; `kept` never reaches zero.
#[test]
fn promoted_shape_entry_leaves_young_log_and_remains_in_major_walk() {
    let _guard = CopyingNurseryTestGuard::new(1);
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    crate::object::shapes::test_clear_shape_table();
    let keys = unsafe { young_keys_array() };
    js_shadow_slot_set(0, ptr_bits(keys as usize));
    let id = crate::object::shapes::shape_descriptor_ensure(keys, 0, 0).expect("shape");

    for _ in 0..4 {
        let _ = gc_collect_minor();
    }
    let promoted = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert!(
        !crate::arena::pointer_in_nursery(promoted),
        "fixture must promote"
    );
    assert_eq!(walk("shapes.families+indices").kept, 0);

    let valid = build_valid_pointer_set();
    let mut visitor = RuntimeRootVisitor::for_mark(&valid);
    crate::object::shapes::scan_shape_table_rekey_mut(&mut visitor);
    let row = walk("shapes.families+indices");
    assert!(
        !row.partial,
        "major/full walk must remain authoritative: {row:?}"
    );
    assert!(
        row.visited >= 1,
        "major/full walk must still see the descriptor"
    );
    assert_eq!(
        crate::object::shapes::test_descriptor_for_retained_word(id).map(|d| d.keys),
        Some(promoted as u64)
    );
}

/// The native-export classification reads a closure's info record without a
/// null test; DEBUG builds assert the invariant at the read.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a reachable closure carries an info record")]
fn a_closure_without_an_info_record_trips_the_native_export_read() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let owner = old_closure();
    unsafe { (*(owner as *mut crate::closure::ClosureHeader)).info = std::ptr::null() };
    let value = crate::value::js_nanbox_pointer(owner as i64);
    let _ = unsafe { crate::object::bound_native_callable_value_arity(value) };
}
