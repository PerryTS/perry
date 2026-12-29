//! Regression tests for the #10969 review of canonical shape identity
//! (step 2.5). They began as the review's witnesses (findings 1, 2 and 3);
//! each now states the INVARIANT the runtime must keep, and asserts its
//! premises separately, so a run whose scenario did not happen fails on the
//! premise instead of passing.
//!
//! - Finding 1, generalized: after a minor, no published canonical list names
//!   a key at an address that key has moved away from — whichever producer
//!   built the list.
//! - Finding 2: a keys array handed to a class allocator is a raw copy of a
//!   root the allocator does not own. When the instance allocation itself
//!   collects, the instance must be born with the array's LIVE address.
//! - Finding 3: the class keys memo belongs to the agent that built it.

use super::super::*;
use super::runtime_roots::force_next_general_arena_alloc_slow;
use super::support::*;
use crate::array::ArrayHeader;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::object::ObjectHeader;
use crate::object::canonical_keys::{self, SharedLayout};
use crate::value::POINTER_MASK;

fn nursery_key(name: &str) -> *mut crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn set(handle: RuntimeHandle<'_>, key: *mut crate::StringHeader, value: f64) {
    handle.with_mut_ptr(|ptr| crate::object::js_object_set_field_by_name(ptr, key, value));
}

/// The address a handle roots right now, as an integer to compare. Never
/// dereferenced: a caller that needs the object reads it through the handle.
fn addr_of(handle: &RuntimeHandle<'_>) -> usize {
    handle.with_const_ptr(|ptr: *const u8| ptr as usize)
}

unsafe fn keys_of(handle: RuntimeHandle<'_>) -> *mut ArrayHeader {
    handle.with_const_ptr(|ptr: *const ObjectHeader| crate::object::object_keys(ptr).arr())
}

/// The production scanners for every table these scenarios touch. The
/// copying-nursery guard takes the thread's registry away, and a missing
/// rewrite would turn a hit into a miss (or a live array into a stale one)
/// for a reason that has nothing to do with the code under test.
fn register_object_model_scanners() {
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(crate::object::scan_object_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::scan_transition_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
}

/// Pin the conservative native-stack scan off so an allocation-point minor
/// may MOVE (see `AllocPointRelocationGuard` in
/// `runtime_roots/generator_attach_prototype.rs` for why both this and
/// `force_alloc_point_minor_pacing` are needed).
struct NoConservativeScan(Option<crate::gc::roots::ConservativeStackScanMode>);

impl NoConservativeScan {
    fn new() -> Self {
        Self(crate::gc::roots::set_conservative_stack_scan_override(
            Some(crate::gc::roots::ConservativeStackScanMode::Disabled),
        ))
    }
}

impl Drop for NoConservativeScan {
    fn drop(&mut self) {
        crate::gc::roots::set_conservative_stack_scan_override(self.0);
    }
}

/// Make the next general-arena allocation collect.
fn arm_collection_on_next_block(trigger: &GcTriggerThresholdTestGuard) {
    force_next_general_arena_alloc_slow();
    trigger.make_arena_trigger_due();
}

// ---------------------------------------------------------------- finding 1

/// A heap-string slot must name a live, unforwarded string with one of the
/// expected names, at an address none of the tracked keys has moved away from.
unsafe fn assert_slot_names_a_live_key(
    list: *const ArrayHeader,
    index: usize,
    moved_from: &[(usize, usize)],
    label: &str,
) {
    let bits = crate::array::js_array_get(list, index as u32).bits();
    let v = crate::JSValue::from_bits(bits);
    if !v.is_string() {
        // SSO keys and tombstones carry no address to go stale.
        return;
    }
    let addr = (bits & POINTER_MASK) as usize;
    for &(before, after) in moved_from {
        assert!(
            addr != before || before == after,
            "INVARIANT ({label}): canonical list {list:p} slot {index} names {addr:#x}, the \
             address its key moved AWAY from (live copy at {after:#x})"
        );
    }
    let header = crate::value::addr_class::try_read_tracked_gc_header(addr).unwrap_or_else(|| {
        panic!("INVARIANT ({label}): list {list:p} slot {index} = {addr:#x} is not a tracked cell")
    });
    assert_eq!(
        (*header.as_ptr()).gc_flags & GC_FLAG_FORWARDED,
        0,
        "INVARIANT ({label}): list {list:p} slot {index} names a forwarded cell at {addr:#x}"
    );
    let s = addr as *const crate::StringHeader;
    let bytes = std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize);
    assert!(
        [b"gk_a".as_slice(), b"gk_b", b"gk_c"].contains(&bytes),
        "INVARIANT ({label}): list {list:p} slot {index} names {:?}",
        String::from_utf8_lossy(bytes)
    );
}

/// Finding 1, generalized. The review found a longlived trie prefix that kept
/// a young key's pre-move address after a minor (82961db74). `3613234a7`
/// removed that mechanism; this test guards the invariant rather than the
/// mechanism: every producer of canonical lists — the grow path, a class
/// declaration that canonicalizes THROUGH a grown prefix, a whole-list
/// canonicalization of a caller's list, an `extend_key` hit, and a receiver
/// that dies before the minor — leaves no published list naming a key at the
/// address it moved away from.
#[test]
fn no_published_canonical_list_names_a_key_at_its_pre_move_address() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_object_model_scanners();
    canonical_keys::reset_for_test();
    let scope = RuntimeHandleScope::new();
    unsafe {
        let a = scope.root_string_ptr(nursery_key("gk_a"));
        let b = scope.root_string_ptr(nursery_key("gk_b"));
        let c = scope.root_string_ptr(nursery_key("gk_c"));
        let key = |h: &RuntimeHandle<'_>| addr_of(h);
        for (h, name) in [(&a, "a"), (&b, "b"), (&c, "c")] {
            assert!(
                crate::arena::pointer_in_nursery(key(h)),
                "premise: key {name} is young"
            );
        }

        // Grow path: [a], [a,b] with the young keys.
        let o1 = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        set(o1.dup(), key(&a) as *mut _, 1.0);
        set(o1.dup(), key(&b) as *mut _, 2.0);
        // A class whose declared list extends the grown prefix: canonicalizes
        // through [a] and [a,b] and publishes [a,b,c].
        let packed = b"gk_a\0gk_b\0gk_c\0";
        let cls = scope.root_raw_mut_ptr(crate::object::js_build_class_keys_array(
            0x0C1_7731,
            3,
            packed.as_ptr(),
            packed.len() as u32,
            0,
        ));
        // Whole-list canonicalization of a caller-built list of young keys.
        let scratch = crate::array::js_array_alloc_with_length(2);
        let scratch = scope.root_raw_mut_ptr(scratch);
        for (i, h) in [&a, &c].into_iter().enumerate() {
            let bits = crate::value::js_nanbox_string(key(h) as i64).to_bits();
            scratch.with_mut_ptr(|arr: *mut ArrayHeader| {
                crate::array::js_array_set(arr, i as u32, crate::JSValue::from_bits(bits))
            });
        }
        // `canonicalize` roots its own operand across its allocation.
        let ac = scratch.with_const_ptr(|list: *const ArrayHeader| {
            canonical_keys::canonicalize(&SharedLayout::shape_cache_entry(), list, 2)
        });
        assert_eq!(ac.len(), 2, "premise: [a,c] canonicalized");
        let ac = scope.root_raw_mut_ptr(ac.as_ptr());
        // An `extend_key` hit: [a] + b is the grown [a,b].
        let prefix_a =
            canonical_keys::canonicalize(&SharedLayout::shape_cache_entry(), keys_of(o1.dup()), 1);
        let ab = canonical_keys::extend_key(
            &SharedLayout::shape_cache_entry(),
            prefix_a,
            key(&b) as *const crate::StringHeader,
        );
        assert_eq!(
            ab.as_ptr(),
            keys_of(o1.dup()),
            "premise: extend_key hit the grown [a,b]"
        );
        // A receiver that dies before the minor: [a,c,b]. Its handle scope
        // ends here, so nothing roots it at the collection.
        {
            let inner = RuntimeHandleScope::new();
            let dead = inner.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            set(dead.dup(), key(&a) as *mut _, 1.0);
            set(dead.dup(), key(&c) as *mut _, 2.0);
            set(dead, key(&b) as *mut _, 3.0);
        }
        let published_before = canonical_keys::published_lists_for_test().len();
        assert!(
            published_before >= 4,
            "premise: several lists published ({published_before})"
        );
        let before = [key(&a), key(&b), key(&c)];

        let twin = young_leaf();
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        let after = [key(&a), key(&b), key(&c)];
        let moved: Vec<(usize, usize)> = before.iter().copied().zip(after).collect();
        assert!(
            crate::gc::kept_in_place(after, before),
            "premise: the collection reached the three keys ({moved:x?})"
        );
        assert_eq!(
            cell_generation(twin),
            None,
            "the same collection frees an unrooted twin"
        );

        let lists = canonical_keys::published_lists_for_test();
        eprintln!(
            "finding-1 invariant: {} published lists before the minor, {} after",
            published_before,
            lists.len()
        );
        for list in &lists {
            for i in 0..crate::array::js_array_length(*list) as usize {
                assert_slot_names_a_live_key(*list, i, &moved, "trie");
            }
        }
        // The live receivers' own lists, and a fresh receiver that grows
        // through the same keys and adopts whatever the trie hands it.
        for (label, list) in [
            ("o1", keys_of(o1)),
            ("class", addr_of(&cls) as *mut ArrayHeader),
            ("[a,c]", addr_of(&ac) as *mut ArrayHeader),
        ] {
            for i in 0..crate::array::js_array_length(list) as usize {
                assert_slot_names_a_live_key(list, i, &moved, label);
            }
        }
        let o2 = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        set(o2.dup(), nursery_key("gk_a"), 1.0);
        set(o2.dup(), nursery_key("gk_b"), 2.0);
        set(o2.dup(), nursery_key("gk_c"), 3.0);
        let list = keys_of(o2);
        assert_eq!(
            crate::array::js_array_length(list),
            3,
            "premise: o2 has three keys"
        );
        for i in 0..3 {
            assert_slot_names_a_live_key(list, i, &moved, "fresh receiver");
        }
    }
}

// ---------------------------------------------------------------- finding 2

/// Finding 2, both compiled-class entry points. The keys array is young (the
/// canonical copy of the class list), rooted by the test the way the codegen
/// per-class global roots it, and passed RAW, the way generated code passes
/// the global's value. The instance allocation is the collection point.
fn class_inline_keys_birth_keeps_old_backing(stamped: bool) {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    let _scan = NoConservativeScan::new();
    let trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_object_model_scanners();
    canonical_keys::reset_for_test();
    let label = if stamped {
        "js_object_alloc_class_inline_keys_stamped"
    } else {
        "js_object_alloc_class_inline_keys"
    };
    let class_id = if stamped { 0x0C1_7741 } else { 0x0C1_7742 };
    let scope = RuntimeHandleScope::new();
    unsafe {
        let packed = b"ck_x\0ck_y\0";
        let keys = scope.root_raw_mut_ptr(crate::object::js_build_class_keys_array(
            class_id,
            2,
            packed.as_ptr(),
            packed.len() as u32,
            0,
        ));
        let before = addr_of(&keys) as *mut ArrayHeader;
        assert!(
            crate::arena::pointer_in_old_gen(before as usize),
            "premise ({label}): I3 class keys array is old"
        );
        let shape_id = crate::object::shapes::layout_for_keys_ensure(before, 2);

        arm_collection_on_next_block(&trigger);
        let obj = if stamped {
            crate::object::js_object_alloc_class_inline_keys_stamped(
                class_id, 0, 2, before, shape_id.0, 0,
            )
        } else {
            crate::object::js_object_alloc_class_inline_keys(class_id, 0, 2, before)
        };
        let after = addr_of(&keys) as *mut ArrayHeader;
        assert_eq!(
            after, before,
            "I3 ({label}): the old keys address remains stable during instance allocation."
        );
        let installed = crate::object::object_keys(obj).arr();
        assert_eq!(
            installed, after,
            "INVARIANT ({label}): the instance must be born with the keys array's LIVE \
             address; installed {installed:p}, live {after:p}, pre-move {before:p}"
        );
    }
}

#[test]
fn class_inline_keys_birth_installs_the_live_keys_array_when_its_allocation_collects() {
    class_inline_keys_birth_keeps_old_backing(false);
}

#[test]
fn class_inline_keys_stamped_birth_installs_the_live_keys_array_when_its_allocation_collects() {
    class_inline_keys_birth_keeps_old_backing(true);
}

/// Finding 2, `js_object_alloc_class_dynamic_parent`. The merged list is
/// already published young by a grow-path receiver, so the MISS path's
/// canonicalization hits it without allocating and the instance allocation is
/// the collection point. The HIT path is the same collection landing on a
/// cached young list.
#[test]
fn dynamic_parent_birth_installs_the_live_merged_keys_when_its_allocation_collects() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    let _scan = NoConservativeScan::new();
    let trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_object_model_scanners();
    canonical_keys::reset_for_test();
    let scope = RuntimeHandleScope::new();
    for (phase, parent_cid, child_cid, names) in [
        (
            "miss",
            0x0C1_7751u32,
            0x0C1_7752u32,
            ["dm_a", "dm_b", "dm_c"],
        ),
        (
            "hit",
            0x0C1_7753u32,
            0x0C1_7754u32,
            ["dh_a", "dh_b", "dh_c"],
        ),
    ] {
        unsafe {
            let parent_packed = format!("{}\0{}\0", names[0], names[1]);
            let parent = scope.root_raw_mut_ptr(crate::object::js_build_class_keys_array(
                parent_cid,
                2,
                parent_packed.as_ptr(),
                parent_packed.len() as u32,
                0,
            ));
            crate::object::register_class(child_cid, parent_cid);
            let own_packed = format!("{}\0", names[2]);
            // The merged list, published young by the grow path.
            let grown = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            for (i, name) in names.iter().enumerate() {
                set(grown.dup(), nursery_key(name), i as f64);
            }
            let merged_before = keys_of(grown.dup());
            assert!(
                crate::arena::pointer_in_old_gen(merged_before as usize),
                "premise ({phase}): I3 merged list is old"
            );
            if phase == "hit" {
                // Fill the shape cache without collecting.
                let _ = crate::object::js_object_alloc_class_dynamic_parent(
                    child_cid,
                    1,
                    own_packed.as_ptr(),
                    own_packed.len() as u32,
                );
            }
            arm_collection_on_next_block(&trigger);
            let inst = crate::object::js_object_alloc_class_dynamic_parent(
                child_cid,
                1,
                own_packed.as_ptr(),
                own_packed.len() as u32,
            );
            let merged_after = keys_of(grown);
            assert_eq!(
                merged_after, merged_before,
                "I3 ({phase}): the old merged list remains stable during instance allocation."
            );
            let installed = crate::object::object_keys(inst).arr();
            assert_eq!(
                installed, merged_after,
                "INVARIANT ({phase}): a dynamically-parented instance must be born with the \
                 merged list's LIVE address; installed {installed:p}, live {merged_after:p}, \
                 pre-move {merged_before:p}"
            );
            assert_eq!(
                crate::array::js_array_length(installed),
                3,
                "INVARIANT ({phase}): parent keys first, then own"
            );
            assert_ne!(
                addr_of(&parent),
                0,
                "premise ({phase}): the parent keys are rooted"
            );
        }
    }
}

// ---------------------------------------------------------------- finding 3

/// Finding 3. Two agents register the same class id, each with an array in
/// its own heap. Neither the other agent's registration nor its prune may
/// change what this agent's memo names — on the process-global table the
/// worker's registration replaced the main thread's entry, and a prune that
/// could not attribute the foreign address then dropped it.
#[test]
fn class_keys_memo_belongs_to_the_agent_that_built_it() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    const AGENT_MEMO_CLASS_ID: u32 = 0x0C1_7761;
    let packed = b"pa_x\0pa_y\0";
    let scope = RuntimeHandleScope::new();
    let mine = scope.root_raw_mut_ptr(crate::object::js_build_class_keys_array(
        AGENT_MEMO_CLASS_ID,
        2,
        packed.as_ptr(),
        packed.len() as u32,
        0,
    ));
    let current = || addr_of(&mine);
    let registered = || {
        crate::object::registered_class_keys_array(AGENT_MEMO_CLASS_ID)
            .map(|(a, _)| a.arr() as usize)
    };
    assert_eq!(
        registered(),
        Some(current()),
        "premise: this agent registered its array"
    );

    let (tx, rx) = std::sync::mpsc::channel::<(usize, Option<usize>, Option<usize>)>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let worker = std::thread::spawn(move || {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let packed = b"pa_x\0pa_y\0";
        let theirs = crate::object::js_build_class_keys_array(
            AGENT_MEMO_CLASS_ID,
            2,
            packed.as_ptr(),
            packed.len() as u32,
            0,
        ) as usize;
        let seen = crate::object::registered_class_keys_array(AGENT_MEMO_CLASS_ID)
            .map(|(a, _)| a.arr() as usize);
        crate::object::alloc::prune_dead_class_keys_entries(&|_| false);
        let seen_after_prune = crate::object::registered_class_keys_array(AGENT_MEMO_CLASS_ID)
            .map(|(a, _)| a.arr() as usize);
        tx.send((theirs, seen, seen_after_prune))
            .expect("spawning thread is waiting");
        // Keep this thread's heap mapped until the spawning thread is done.
        let _ = done_rx.recv();
    });
    let (theirs, worker_saw, worker_saw_after_prune) = rx.recv().expect("worker reported");
    let after_worker = registered();
    crate::object::alloc::prune_dead_class_keys_entries(&|_| false);
    let after_own_prune = registered();
    let _ = done_tx.send(());
    worker.join().expect("worker thread panicked");

    assert_ne!(theirs, current(), "premise: the worker built its own array");
    assert_eq!(
        worker_saw,
        Some(theirs),
        "INVARIANT: the worker's memo names the worker's array"
    );
    assert_eq!(
        worker_saw_after_prune,
        Some(theirs),
        "INVARIANT: the worker's prune keeps the worker's live entry"
    );
    assert_eq!(
        after_worker,
        Some(current()),
        "INVARIANT: another agent registering class {AGENT_MEMO_CLASS_ID:#x} must not change this agent's \
         memo (it names {after_worker:x?}; this agent's array is {:#x}, the worker's {theirs:#x})",
        current()
    );
    assert_eq!(
        after_own_prune,
        Some(current()),
        "INVARIANT: this agent's prune keeps this agent's live entry"
    );
}

/// One old backing serves a whole growth chain: after a minor every list
/// on it still resolves at the same address
/// with its own count, and the tip keeps growing in place there.
#[test]
fn a_stationary_backing_keeps_every_list_on_it() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_object_model_scanners();
    canonical_keys::reset_for_test();
    let scope = RuntimeHandleScope::new();
    unsafe {
        let o = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        for (i, name) in ["mv_0", "mv_1", "mv_2"].into_iter().enumerate() {
            set(o.dup(), nursery_key(name), i as f64);
        }
        let short = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        set(short.dup(), nursery_key("mv_0"), 0.0);
        let before = keys_of(o.dup());
        assert_eq!(
            keys_of(short.dup()),
            before,
            "premise: [mv_0] and [mv_0..2] share a backing"
        );
        assert!(
            crate::arena::pointer_in_old_gen(before as usize),
            "premise: I3 backing is old"
        );
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        let after = keys_of(o.dup());
        assert_eq!(after, before, "I3: the minor cannot move the backing");
        assert_eq!(
            keys_of(short.dup()),
            after,
            "both lists must follow the one backing"
        );
        for (obj, count) in [(short, 1u32), (o.dup(), 3)] {
            let view = obj.with_const_ptr(|p: *const ObjectHeader| crate::object::object_keys(p));
            assert_eq!(view.count(), count);
            for i in 0..count {
                let mut sso = [0; crate::value::SHORT_STRING_MAX_LEN];
                let expected = format!("mv_{i}");
                assert_eq!(
                    crate::string::js_string_key_bytes(view.get(i), &mut sso),
                    Some(expected.as_bytes())
                );
            }
        }
        // The trie kept its stable address: re-growing [mv_0] hits [mv_0, mv_1] at
        // the new address, and the tip grows in place there.
        let proof = SharedLayout::shape_cache_entry();
        let one = canonical_keys::canonicalize(&proof, after, 1);
        assert_eq!(
            (one.as_ptr(), one.len()),
            (after, 1),
            "the stationary [mv_0] is known"
        );
        let two = canonical_keys::extend_key(&proof, one, nursery_key("mv_1"));
        assert_eq!((two.as_ptr(), two.len()), (after, 2));
        set(o.dup(), nursery_key("mv_3"), 3.0);
        assert_eq!(keys_of(o), after, "the stationary tip grows in place");
    }
}

// ------------------------------------------------- weak-table death ordering

/// The class memo and canonical trie hold stationary old backings weakly.
/// Full-trace death pruning must retire both words before storage is reused;
/// otherwise a recycled array could be served under the dead layout's identity.
#[test]
fn a_dead_weak_keys_entry_is_dropped_before_its_storage_is_reused() {
    const DEAD_MEMO_CLASS_ID: u32 = 0x0C1_7762;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_object_model_scanners();
    canonical_keys::reset_for_test();
    crate::arena::arena_reset_all_blocks_to_zero();

    let memo = || {
        crate::object::registered_class_keys_array(DEAD_MEMO_CLASS_ID)
            .map(|(a, _)| a.arr() as usize)
    };
    let trie_names = |addr: usize| {
        canonical_keys::published_lists_for_test()
            .into_iter()
            .any(|list| list as usize == addr)
    };

    // Keep this allocation class's page live explicitly. Static layout lists
    // now live in the image, so they no longer accidentally anchor this page;
    // an entirely empty page may be returned instead of reusing its old address.
    let anchors = RuntimeHandleScope::new();
    let _before =
        anchors.root_raw_mut_ptr(crate::array::js_array_alloc_canonical_keys(1, false, false));

    // An old canonical list nothing roots, also remembered as a class's keys
    // (the memo stores canonical lists; `remember_class_keys` is its writer).
    let raw = crate::array::js_array_alloc(1);
    let raw = crate::array::js_array_push(raw, crate::JSValue::from_bits(crate::value::TAG_HOLE));
    let list = unsafe { canonical_keys::canonicalize(&SharedLayout::shape_cache_entry(), raw, 1) };
    let addr = list.addr();
    let capacity = unsafe { (*list.as_ptr()).capacity };
    let _after = anchors.root_raw_mut_ptr(crate::array::js_array_alloc_canonical_keys(
        capacity, false, false,
    ));
    crate::state::state()
        .object_hot
        .class_keys_by_id
        .borrow_mut()
        .insert(DEAD_MEMO_CLASS_ID, (addr, 1, 1, canonical_keys::NO_NODE));
    assert!(
        crate::arena::pointer_in_old_gen(addr),
        "I3: the list is old"
    );
    assert!(trie_names(addr), "premise: the trie published the list");
    assert_eq!(memo(), Some(addr), "premise: the memo names the list");

    let _ = collect_minor_trace(GcTriggerKind::Direct);
    assert_eq!(memo(), Some(addr), "I3: a minor retains old weak lists");
    assert!(trie_names(addr));
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    assert_eq!(memo(), None, "the full death prune retires the class memo");
    assert!(
        !trie_names(addr),
        "the full death prune retires trie witnesses"
    );

    // The storage really is reused -- otherwise the ordering above was never
    // at stake -- and the reused array is not served under the old entries.
    let mut reused = false;
    // The page heap refills a freed slot when its run comes round, not at once.
    assert!(
        cell_generation(addr).is_none(),
        "premise: the full freed the dead list"
    );
    for _ in 0..200_000 {
        let next = crate::array::js_array_alloc_canonical_keys(capacity, false, false);
        reused |= next as usize == addr;
        if reused {
            break;
        }
    }
    assert!(
        reused,
        "premise: the dead list's storage was handed out again"
    );
    assert_eq!(
        memo(),
        None,
        "INVARIANT: a recycled array served as a class's keys"
    );
    assert!(
        !trie_names(addr),
        "INVARIANT: a recycled array served as a canonical list"
    );

    crate::state::state()
        .object_hot
        .class_keys_by_id
        .borrow_mut()
        .remove(&DEAD_MEMO_CLASS_ID);
    canonical_keys::reset_for_test();
}

// ------------------------------------------------------- S3b: key atoms

fn atom_hash(text: &[u8]) -> u64 {
    crate::object::key_bytes_hash(text.as_ptr(), text.len())
}

fn atom_bits(atom: usize) -> u64 {
    crate::value::js_nanbox_string(atom as i64).to_bits()
}

/// S3b: a key text has ONE string object in an agent — its atom — and every
/// canonical list written after the atom exists holds it. The atom table holds
/// immortal image leaves without scanning or rewriting them. A moving minor
/// moves the receiver while stationary key lists and a fresh pool mint keep
/// the same atom address. Interning is separate: the intern cache never hands out an atom.
#[test]
fn immortal_atom_keeps_its_identity_while_its_receiver_moves() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_object_model_scanners();
    canonical_keys::reset_for_test();
    let scope = RuntimeHandleScope::new();
    let text = b"atom_mv_kind";
    let hash = atom_hash(text);
    unsafe {
        let atom =
            crate::string::js_string_pool_atom(text.as_ptr(), text.len() as u32, hash, 0) as usize;
        assert!(
            !crate::arena::pointer_in_nursery(atom),
            "premise: the atom is born outside the nursery"
        );
        // A receiver grows the key through a DIFFERENT string with the text.
        let copy = nursery_key("atom_mv_kind");
        assert_ne!(copy as usize, atom, "premise: two string objects, one text");
        let o = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        set(o.dup(), nursery_key("atom_mv_a"), 1.0);
        set(o.dup(), copy, 2.0);
        let receiver_before = addr_of(&o);
        let list = keys_of(o.dup());
        assert_eq!(
            crate::array::js_array_get(list, 1).bits(),
            atom_bits(atom),
            "INVARIANT: the written list holds the atom, not the grower's copy"
        );

        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert!(
            crate::gc::kept_in_place(addr_of(&o), receiver_before),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert_eq!(
            keys_of(o.dup()),
            list,
            "INVARIANT: the key backing stays stationary"
        );
        let moved = crate::string::atom_lookup(text, hash).expect("the atom survives") as usize;
        assert_eq!(moved, atom, "INVARIANT: image atoms never move");
        let header = crate::value::addr_class::try_read_tracked_gc_header(moved)
            .expect("the image atom is a tracked cell");
        assert_eq!(
            (*header.as_ptr()).gc_flags & GC_FLAG_FORWARDED,
            0,
            "INVARIANT: the table names the live copy, not a forwarding header"
        );
        assert_eq!(
            crate::array::js_array_get(keys_of(o), 1).bits(),
            atom_bits(moved),
            "INVARIANT: the stationary list retains the image atom"
        );
        // Static-atom seeding routes a key from data to the same image atom.
        // Moving the receiver does not change either key's identity (§6a).
        assert_eq!(
            crate::string::js_string_intern(nursery_key("atom_mv_kind"), hash) as usize,
            moved,
            "INVARIANT: data keys and program keys meet at the same atom"
        );
        assert_eq!(
            crate::string::js_string_pool_atom(text.as_ptr(), text.len() as u32, hash, 0) as usize,
            moved,
            "a second mint finds the same image atom"
        );
        // A list written after the move holds the same image atom.
        let o2 = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        set(o2.dup(), nursery_key("atom_mv_b"), 1.0);
        set(o2.dup(), nursery_key("atom_mv_kind"), 2.0);
        assert_eq!(
            crate::array::js_array_get(keys_of(o2), 1).bits(),
            atom_bits(moved),
            "INVARIANT: a list written after collection holds the image atom"
        );
    }
}

/// Old backing birth must reload a still-movable, non-atom key after its
/// allocation collects. Atoms now live in the immutable image instead.
#[test]
fn old_backing_birth_reloads_key_after_collection() {
    list_written_across_old_backing_collection(false);
}

/// S3b, a collection DURING the write: the canonical backing allocation that
/// publishes a list holding an atom is itself the collection point. The
/// published list must hold the atom's immutable image address.
#[test]
fn a_list_written_across_collection_holds_the_immortal_atom() {
    list_written_across_old_backing_collection(true);
}

fn list_written_across_old_backing_collection(with_atom: bool) {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    let _scan = NoConservativeScan::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_object_model_scanners();
    canonical_keys::reset_for_test();
    let name = if with_atom {
        "atom_during_kind"
    } else {
        "non_atom_during_key"
    };
    let text = name.as_bytes();
    let hash = atom_hash(text);
    unsafe {
        let atom = with_atom.then(|| {
            crate::string::js_string_pool_atom(text.as_ptr(), text.len() as u32, hash, 0) as usize
        });
        if let Some(atom) = atom {
            assert!(
                !crate::arena::pointer_in_nursery(atom),
                "premise: the atom is born outside the nursery"
            );
        }
        let scope = RuntimeHandleScope::new();
        let copy = scope.root_string_ptr(nursery_key(name));
        let before = copy.with_const_ptr(|k: *const crate::StringHeader| k as usize);
        assert!(crate::arena::pointer_in_nursery(before));
        // An old-born backing never collects on the page heap. A dead young
        // cell shows which collection ran.
        let twin = young_leaf();
        let full_capacity = ((crate::arena::BLOCK_SIZE
            - crate::gc::GC_HEADER_SIZE
            - std::mem::size_of::<crate::array::ArrayHeader>())
            / 8) as u32;
        let cycles = crate::gc::collections_run();
        // Old births until the old-growth rule is due: a collection is owed.
        let due = || {
            crate::gc::policy::old_reclaim_pressure_due_inner(
                crate::arena::old_gen_in_use_bytes(),
                crate::gc::policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.get()),
            )
        };
        let mut births = 0;
        while !due() {
            let _ = crate::array::js_array_alloc_canonical_keys(full_capacity, true, false);
            births += 1;
            assert!(births < 4096, "premise: old births make an old reclaim due");
        }
        let list = copy.with_const_ptr(|k: *const crate::StringHeader| {
            canonical_keys::extend_key(
                &SharedLayout::shape_cache_entry(),
                canonical_keys::CanonicalKeys::EMPTY,
                k,
            )
        });
        assert_eq!(
            crate::gc::collections_run(),
            cycles,
            "an old birth never collects"
        );
        assert!(crate::arena::pointer_in_old_gen(list.addr()));
        assert_eq!(
            copy.with_const_ptr(|k: *const crate::StringHeader| k as usize),
            before
        );
        assert_eq!(
            crate::array::js_array_get(list.as_ptr(), 0).bits(),
            atom_bits(atom.unwrap_or(before)),
            "the raw pointer held across the old birth is the key"
        );
        // The next collection point pays the debt.
        let _list_root = scope.root_raw_mut_ptr(list.as_ptr() as *mut ArrayHeader);
        crate::gc::gc_check_trigger();
        assert_eq!(
            crate::gc::collections_run(),
            cycles + 1,
            "the collection point after the old births collects"
        );
        assert!(
            cell_generation(twin).is_none(),
            "the collection freed the dead twin"
        );
        let after = copy.with_const_ptr(|k: *const crate::StringHeader| k as usize);
        assert!(
            crate::gc::kept_in_place(after, before),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        let live = if let Some(atom) = atom {
            let live = crate::string::atom_lookup(text, hash).expect("the atom survives") as usize;
            assert_eq!(
                live, atom,
                "INVARIANT: collection preserves the image address"
            );
            live
        } else {
            assert!(crate::string::atom_lookup(text, hash).is_none());
            after
        };
        assert_eq!(
            crate::array::js_array_get(list.as_ptr(), 0).bits(),
            atom_bits(live),
            "INVARIANT: the list holds the key's live address"
        );
    }
}

// ------------------------------------------- Longlived holds no movable word

/// Every pointer word a Longlived object holds that names an object a minor
/// can move or free, as `(holder, index, target)`.
///
/// A Longlived object is neither barriered (`barrier_parent_needs_remembering`
/// answers false for it), nor swept, nor rewritten by a minor unless the minor
/// happens to trace through it, so a word naming a young (or malloc) object is
/// left behind by the first minor that moves its target — the stale header the
/// copier later reads. Longlived holds strings and arrays only (asserted below,
/// so a new kind of Longlived holder makes this walk fail instead of skipping
/// it), which makes the array elements every word there is to check.
unsafe fn longlived_words_naming_minor_collectible() -> Vec<(usize, usize, usize)> {
    let mut found = Vec::new();
    crate::arena::arena_walk_objects(|hp| {
        let header = hp as *mut GcHeader;
        let user = hp as usize + GC_HEADER_SIZE;
        if crate::arena::classify_heap_space(user) != crate::arena::HeapSpace::Longlived {
            return;
        }
        let ty = (*header).obj_type;
        assert!(
            ty == GC_TYPE_STRING || ty == GC_TYPE_ARRAY,
            "premise: a Longlived object of type {ty} at {user:#x}; this walk covers the \
             element words of arrays (and pointer-free strings) only"
        );
        if ty != GC_TYPE_ARRAY {
            return;
        }
        let arr = user as *const ArrayHeader;
        let elements = crate::array::array_elements_ptr(arr) as *const u64;
        for i in 0..(*arr).length as usize {
            let bits = *elements.add(i);
            let tag = bits & crate::value::TAG_MASK;
            if tag != crate::value::POINTER_TAG
                && tag != crate::value::STRING_TAG
                && tag != crate::value::BIGINT_TAG
            {
                continue;
            }
            let target = (bits & POINTER_MASK) as usize;
            if super::super::young_log::addr_is_minor_collectible(target) {
                found.push((user, i, target));
            }
        }
    });
    found
}

/// Building a class keys list must leave no Longlived object naming a young
/// key. A dynamically-parented class copies its parent's canonical list, whose
/// keys can include dynamic young strings; the builder used to copy them into a
/// Longlived temporary that canonicalization then dropped. Nothing traced or
/// rewrote that immortal array, so after a moving minor it named the atoms'
/// pre-move addresses — on OpenCode's TUI worker the evacuation verifier
/// reported it at the first minor of every run (`stale forwarded pointer`,
/// `parent_space=old_page`, `child_type=string`).
///
/// Negative control: allocate the builder's array with
/// `js_array_alloc_with_length_longlived` again (object/alloc.rs,
/// `build_keys_source_array`) and the INVARIANT below fails.
#[test]
fn no_longlived_object_names_a_young_key_after_a_class_keys_build() {
    const PARENT: u32 = 0x0C1_7761;
    const CHILD: u32 = 0x0C1_7762;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_object_model_scanners();
    canonical_keys::reset_for_test();
    let scope = RuntimeHandleScope::new();
    unsafe {
        let parent_packed = b"llk_a\0llk_b\0";
        let parent = scope.root_raw_mut_ptr(crate::object::js_build_class_keys_array(
            PARENT,
            2,
            parent_packed.as_ptr(),
            parent_packed.len() as u32,
            0,
        ));
        // Literal atoms are image leaves now. Install an equal dynamic key to
        // retain this witness's young-key premise for the prefix-copy path.
        let young_key = nursery_key("llk_a");
        parent.with_mut_ptr(|p: *mut ArrayHeader| {
            crate::array::js_array_set(p, 0, crate::JSValue::string_ptr(young_key));
        });
        let first_key =
            parent.with_const_ptr(|p: *const ArrayHeader| crate::array::js_array_get(p, 0).bits());
        let first_key_addr = (first_key & POINTER_MASK) as usize;
        assert!(
            crate::JSValue::from_bits(first_key).is_string()
                && crate::arena::pointer_in_nursery(first_key_addr),
            "premise: the parent's canonical list holds a young key a minor can move"
        );
        crate::object::register_class(CHILD, PARENT);
        let own_packed = b"llk_c\0";
        let inst = scope.root_raw_mut_ptr(crate::object::js_object_alloc_class_dynamic_parent(
            CHILD,
            1,
            own_packed.as_ptr(),
            own_packed.len() as u32,
        ));
        assert_eq!(
            crate::array::js_array_length(keys_of(inst)),
            3,
            "premise: the dynamic-parent birth merged the parent's keys"
        );

        let before = longlived_words_naming_minor_collectible();
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        let moved = parent
            .with_const_ptr(|p: *const ArrayHeader| crate::array::js_array_get(p, 0).bits())
            & POINTER_MASK;
        let moved = moved as usize;
        assert!(
            crate::gc::kept_in_place(moved, first_key_addr),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        let after = longlived_words_naming_minor_collectible();
        assert!(
            before.is_empty() && after.is_empty(),
            "INVARIANT: a Longlived object names a young object (holder, index, target): \
             before the minor {before:#x?}, after it {after:#x?} (the parent's first key moved \
             {first_key_addr:#x} -> {moved:#x})"
        );
    }
}
