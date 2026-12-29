//! What only a weak edge names after a traced in-place promotion.
//!
//! A copying minor that promotes its young blocks in place traces them: an
//! object there that the trace did not reach is dead, as it is in from-space
//! (`gc::died_in_this_minor`). The same minor frees the young-large and
//! malloc objects only it held. So every weak consumer clears it at that
//! minor: a WeakRef never hands it back, a FinalizationRegistry queues its
//! job once with the held value, an ephemeron entry keyed by it goes, and the
//! address-keyed side tables drop it.
//!
//! Each test runs its subject and the twin that restores one wrong answer of
//! the predicate (`died_sabotage`); the twin must give the other result.
use super::super::dead_owner::died_sabotage;
use super::super::*;
use super::support::*;

const LARGE_CAPACITY: u32 = 20_000;

/// A young-large array: its own extent, freed by the minor that finds it dead.
unsafe fn young_large_array() -> usize {
    let arr = crate::array::js_array_alloc(LARGE_CAPACITY) as usize;
    assert!(
        crate::pheap::cell_of(arr)
            .is_some_and(|cell| cell.large && cell.generation == crate::pheap::Gen::New),
        "fixture: a new large cell"
    );
    arr
}

/// An object with `child` in field 0.
unsafe fn object_naming(child: usize) -> usize {
    let x = crate::object::js_object_alloc(0, 2);
    crate::object::js_object_set_field(x, 0, crate::value::JSValue::from_bits(ptr_bits(child)));
    x as usize
}

/// The bytes of the string at `user`.
unsafe fn string_bytes(user: usize) -> Vec<u8> {
    let s = user as *const crate::StringHeader;
    let data = (s as *const u8).add(std::mem::size_of::<crate::StringHeader>());
    std::slice::from_raw_parts(data, (*s).byte_len as usize).to_vec()
}

fn field0(obj: usize) -> u64 {
    crate::object::js_object_get_field(obj as *const _, 0).bits()
}

/// One traced copying minor that promotes every young block in place.
fn young_collection() {
    let _ = young_collection_trace();
}

fn full_collection() {
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
}

/// Run `body` on a fresh thread heap with in-place promotion on and `mode`
/// armed.
fn on_fresh_heap<T: Send + 'static>(body: fn() -> T) -> T {
    std::thread::spawn(move || {
        let _guard = CopyingNurseryTestGuard::new(4);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _no_stack = crate::pheap::scan::NoStackGuard::new();
        body()
    })
    .join()
    .unwrap()
}

/// WITNESS-B: X lies in a block the minor promotes in place with a trace,
/// X.child is a young-large array, only a WeakRef names X. Returns
/// `(weakref cleared, X.child freed)`; with `root_x` X is also a root.
fn witness_b(root_x: bool) -> (bool, bool) {
    unsafe {
        let child = young_large_array();
        let x = object_naming(child);
        assert_eq!(
            cell_generation(x),
            Some(crate::pheap::Gen::New),
            "fixture: X is new"
        );
        let holder =
            crate::weakref::test_support::weakref_without_realm(f64::from_bits(ptr_bits(x)));
        js_shadow_slot_set(0, ptr_bits(holder as usize));
        js_shadow_slot_set(1, if root_x { ptr_bits(x) } else { 0 });
        young_collection();
        assert_eq!(
            collection_reached(x),
            root_x,
            "premise: the young collection reached X exactly when a root named it"
        );
        let child_freed = cell_generation(child).is_none();
        let holder = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        let target = field0(holder);
        let cleared = target == crate::value::TAG_UNDEFINED;
        if !cleared {
            assert_eq!((target & POINTER_MASK) as usize, x);
            assert_eq!((field0(x) & POINTER_MASK) as usize, child);
        }
        (cleared, child_freed)
    }
}

/// A WeakRef (shadow slot 0) names a new large cell, which a root (slot 1)
/// names or not. Returns `(weakref cleared, the large cell freed)`.
fn large_target(rooted: bool) -> (bool, bool) {
    unsafe {
        let large = young_large_array();
        let holder =
            crate::weakref::test_support::weakref_without_realm(f64::from_bits(ptr_bits(large)));
        js_shadow_slot_set(0, ptr_bits(holder as usize));
        js_shadow_slot_set(1, if rooted { ptr_bits(large) } else { 0 });
        young_collection();
        let holder = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        (
            field0(holder) == crate::value::TAG_UNDEFINED,
            cell_generation(large).is_none(),
        )
    }
}

#[test]
fn a_weakref_to_a_large_cell_that_dies_in_a_young_collection_is_cleared_by_it() {
    assert_eq!(on_fresh_heap(|| large_target(false)), (true, true));
    assert_eq!(on_fresh_heap(|| large_target(true)), (false, false));
}

/// A WeakRef (slot 0) and a WeakMap entry (map in slot 1) name X, which a
/// root (slot 3) names or not; a sibling of X's size stays rooted (slot 2) so
/// X's page stays in use. After the young collection the allocator fills the
/// gaps of used pages first, until it hands X's address out again. Returns
/// `(weakref cleared by the collection, X's address handed out again, the
/// map has no entry for the object now at X's address)`.
fn reused_address(root_x: bool) -> (bool, bool, bool) {
    unsafe {
        let map = crate::weakref::js_weakmap_new();
        js_shadow_slot_set(1, ptr_bits(map as usize));
        let sibling = crate::object::js_object_alloc(0, 0) as usize;
        js_shadow_slot_set(2, ptr_bits(sibling));
        let x = crate::object::js_object_alloc(0, 0) as usize;
        js_shadow_slot_set(3, if root_x { ptr_bits(x) } else { 0 });
        let holder =
            crate::weakref::test_support::weakref_without_realm(f64::from_bits(ptr_bits(x)));
        js_shadow_slot_set(0, ptr_bits(holder as usize));
        crate::weakref::js_weakmap_set(
            f64::from_bits(js_shadow_slot_get(1)),
            f64::from_bits(ptr_bits(x)),
            7.0,
        );
        young_collection();
        let holder = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        let cleared = field0(holder) == crate::value::TAG_UNDEFINED;
        crate::pheap::set_gaps_first(true);
        let mut reused = false;
        for _ in 0..200_000 {
            if crate::object::js_object_alloc(0, 0) as usize == x {
                reused = true;
                break;
            }
        }
        crate::pheap::set_gaps_first(false);
        if reused {
            assert_eq!(
                field0(holder),
                crate::value::TAG_UNDEFINED,
                "the WeakRef must not name the new object at the dead target's address"
            );
        }
        let has = crate::weakref::js_weakmap_has(
            f64::from_bits(js_shadow_slot_get(1)),
            f64::from_bits(ptr_bits(x)),
        )
        .to_bits()
            == crate::value::TAG_TRUE;
        (cleared, reused, !has)
    }
}

#[test]
fn the_reused_address_of_a_dead_target_is_not_taken_for_it() {
    assert_eq!(on_fresh_heap(|| reused_address(false)), (true, true, true));
    assert_eq!(
        on_fresh_heap(|| reused_address(true)),
        (false, false, false)
    );
}

#[test]
fn a_weakref_to_a_cell_that_dies_in_a_young_collection_is_cleared_by_it() {
    assert_eq!(on_fresh_heap(|| witness_b(false)), (true, true));
}

#[test]
fn witness_b_control_a_rooted_x_keeps_its_weakref_and_its_child() {
    assert_eq!(on_fresh_heap(|| witness_b(true)), (false, false));
}

/// WITNESS-B with the Node-API weak reference table in place of the WeakRef:
/// a reference at count 0 names X, which lies in a block the minor promotes in
/// place; X.child is a young-large array; nothing else names X. Returns
/// `(napi_get_reference_value answers NULL, X.child freed)`.
fn node_api_witness_b(root_x: bool) -> (bool, bool) {
    use crate::node_api_host::*;
    unsafe {
        crate::feature_hooks::js_runtime_install_node_api_host();
        reset_env_for_test();
        let env = current_env();
        let child = young_large_array();
        let x = object_naming(child);
        assert_eq!(
            cell_generation(x),
            Some(crate::pheap::Gen::New),
            "fixture: X is new"
        );
        // A rooted survivor, so the minor has something to promote in place.
        let survivor = object_naming(0);
        js_shadow_slot_set(0, ptr_bits(survivor));
        js_shadow_slot_set(1, if root_x { ptr_bits(x) } else { 0 });
        let mut scope = std::ptr::null_mut();
        assert_eq!(napi_open_handle_scope(env, &mut scope), NapiStatus::Ok);
        let handle = add_handle(env, ptr_bits(x)).unwrap();
        let mut reference = std::ptr::null_mut();
        assert_eq!(
            napi_create_reference(env, handle, 0, &mut reference),
            NapiStatus::Ok
        );
        let mut before = std::ptr::null_mut();
        assert_eq!(
            napi_get_reference_value(env, reference, &mut before),
            NapiStatus::Ok
        );
        assert!(
            !before.is_null(),
            "fixture: the count-0 reference reads its live target"
        );
        // Close the scope: the handle that named X is gone, the weak
        // reference is the only name left.
        assert_eq!(napi_close_handle_scope(env, scope), NapiStatus::Ok);
        young_collection();
        assert_eq!(napi_open_handle_scope(env, &mut scope), NapiStatus::Ok);
        assert_eq!(
            collection_reached(x),
            root_x,
            "premise: the young collection reached X exactly when a root named it"
        );
        let child_freed = cell_generation(child).is_none();
        let mut read = 1usize as NapiValue;
        assert_eq!(
            napi_get_reference_value(env, reference, &mut read),
            NapiStatus::Ok
        );
        if !read.is_null() {
            assert_eq!((value_bits(env, read).unwrap() & POINTER_MASK) as usize, x);
        }
        (read.is_null(), child_freed)
    }
}

#[test]
fn a_node_api_weak_reference_to_a_cell_that_dies_in_a_young_collection_is_cleared_by_it() {
    assert_eq!(on_fresh_heap(|| node_api_witness_b(false)), (true, true));
    assert_eq!(on_fresh_heap(|| node_api_witness_b(true)), (false, false));
}

/// A WeakRef holder that died in a promoting minor leaves the holder registry.
fn holder_left_registered(root_holder: bool) -> bool {
    let keep = young_leaf();
    js_shadow_slot_set(0, ptr_bits(keep));
    let holder = crate::weakref::test_support::weakref_without_realm(f64::from_bits(ptr_bits(keep)))
        as usize;
    js_shadow_slot_set(1, if root_holder { ptr_bits(holder) } else { 0 });
    young_collection();
    crate::weakref::test_support::weak_holder_addresses().contains(&holder)
}

#[test]
fn a_weak_holder_that_dies_in_a_young_collection_leaves_the_registry() {
    assert!(!on_fresh_heap(|| holder_left_registered(false)));
    assert!(on_fresh_heap(|| holder_left_registered(true)));
}

thread_local! {
    /// `(held value, its string bytes at delivery)` per cleanup call.
    static DELIVERED: std::cell::RefCell<Vec<(u64, Vec<u8>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

extern "C" fn record_cleanup(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    held: f64,
) -> f64 {
    let bits = held.to_bits();
    let bytes = unsafe { string_bytes((bits & POINTER_MASK) as usize) };
    DELIVERED.with(|d| d.borrow_mut().push((bits, bytes)));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// A FinalizationRegistry with a recording callback, rooted in shadow slot 0.
fn rooted_registry() -> f64 {
    DELIVERED.with(|d| d.borrow_mut().clear());
    let cb = crate::closure::js_closure_alloc(crate::fn_info!(record_cleanup, 1), 0);
    let reg = crate::weakref::js_finreg_new(f64::from_bits(ptr_bits(cb as usize)));
    js_shadow_slot_set(0, ptr_bits(reg as usize));
    f64::from_bits(js_shadow_slot_get(0))
}

fn deliveries() -> usize {
    crate::weakref::drain_pending_finalization_jobs();
    crate::promise::js_promise_run_microtasks_event_loop();
    DELIVERED.with(|d| d.borrow().len())
}

/// A registry names a dead object X of a promoted block, with a held string
/// only the record holds. Returns `(jobs queued by the minor, deliveries after
/// the minor, deliveries after two fulls too, every delivery had the held
/// string with its bytes)`.
fn finreg_target(root_x: bool) -> (usize, usize, usize, bool) {
    let registry = rooted_registry();
    let held = young_leaf();
    let held_bytes = unsafe { string_bytes(held) };
    let x = crate::object::js_object_alloc(0, 0) as usize;
    js_shadow_slot_set(1, if root_x { ptr_bits(x) } else { 0 });
    crate::weakref::js_finreg_register(
        registry,
        f64::from_bits(ptr_bits(x)),
        f64::from_bits(string_bits(held)),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    young_collection();
    assert_eq!(
        collection_reached(x),
        root_x,
        "premise: the young collection reached X exactly when a root named it"
    );
    let jobs = crate::weakref::pending_finalization_jobs_count();
    let after_minor = deliveries();
    full_collection();
    let _ = deliveries();
    full_collection();
    let total = deliveries();
    let intact = DELIVERED.with(|d| {
        d.borrow()
            .iter()
            .all(|(bits, bytes)| *bits == string_bits(held) && *bytes == held_bytes)
    });
    (jobs, after_minor, total, intact)
}

#[test]
fn finalization_registry_fires_once_at_the_minor_with_its_held_value() {
    assert_eq!(on_fresh_heap(|| finreg_target(false)), (1, 1, 1, true));
    assert_eq!(on_fresh_heap(|| finreg_target(true)), (0, 0, 0, true));
}

/// The unregister token of a live registration dies in a promoted block:
/// returns whether the record still names it after the minor.
fn finreg_token_kept(root_token: bool) -> bool {
    let registry = rooted_registry();
    let target = crate::object::js_object_alloc(0, 0) as usize;
    js_shadow_slot_set(1, ptr_bits(target));
    let token = crate::object::js_object_alloc(0, 0) as usize;
    js_shadow_slot_set(2, if root_token { ptr_bits(token) } else { 0 });
    crate::weakref::js_finreg_register(
        registry,
        f64::from_bits(ptr_bits(target)),
        1.0,
        f64::from_bits(ptr_bits(token)),
    );
    young_collection();
    let registry = f64::from_bits(js_shadow_slot_get(0));
    let bits = crate::weakref::test_support::finreg_cell_token_bits(registry, 0);
    bits != crate::value::TAG_UNDEFINED
}

#[test]
fn an_unregister_token_that_dies_in_a_young_collection_is_cleared_by_it() {
    assert!(!on_fresh_heap(|| finreg_token_kept(false)));
    assert!(on_fresh_heap(|| finreg_token_kept(true)));
}

/// A WeakMap (shadow slot 0) entry whose key is rooted (slot 1) or not, with a
/// value string only the entry holds. Returns `(occupied entries, get(key)
/// answers the value with its bytes)`; the second is false for a dead key.
fn weakmap_entry(key_rooted: bool) -> (u32, bool) {
    let map = crate::weakref::js_weakmap_new();
    js_shadow_slot_set(0, ptr_bits(map as usize));
    let key = crate::object::js_object_alloc(0, 0) as usize;
    let value = young_leaf();
    let value_bytes = unsafe { string_bytes(value) };
    crate::weakref::js_weakmap_set(
        f64::from_bits(js_shadow_slot_get(0)),
        f64::from_bits(ptr_bits(key)),
        f64::from_bits(string_bits(value)),
    );
    js_shadow_slot_set(1, if key_rooted { ptr_bits(key) } else { 0 });
    young_collection();
    let map = f64::from_bits(js_shadow_slot_get(0));
    let occupied = crate::weakref::test_support::weak_occupied_entries(map);
    let answers = key_rooted && {
        let got = crate::weakref::js_weakmap_get(map, f64::from_bits(js_shadow_slot_get(1)));
        let bits = got.to_bits();
        bits & crate::value::TAG_MASK == crate::value::STRING_TAG
            && unsafe { string_bytes((bits & POINTER_MASK) as usize) } == value_bytes
    };
    (occupied, answers)
}

#[test]
fn a_weakmap_entry_whose_key_dies_in_a_young_collection_is_cleared_by_it() {
    assert_eq!(on_fresh_heap(|| weakmap_entry(false)), (0, false));
}

#[test]
fn a_live_key_keeps_a_value_only_it_reaches() {
    assert_eq!(on_fresh_heap(|| weakmap_entry(true)), (1, true));
}

/// A non-ASCII string with a cached UTF-16 index, dead at the next minor.
fn indexed_dead_string() -> usize {
    let bytes = "\u{e9}".repeat(3000);
    let s = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    let _ = crate::string::js_string_char_code_at(s, 2500);
    assert!(utf16_indexed(s as usize), "premise: the index is cached");
    s as usize
}

fn utf16_indexed(owner: usize) -> bool {
    crate::string::test_utf16_index_entries()
        .iter()
        .any(|&(o, _)| o == owner)
}

/// The dead-owner fan-out (side tables, Node-API weak references) for an
/// owner that died in a promoted block.
fn utf16_index_kept(rooted: bool) -> bool {
    let s = indexed_dead_string();
    js_shadow_slot_set(0, ptr_bits(young_leaf()));
    js_shadow_slot_set(1, if rooted { string_bits(s) } else { 0 });
    young_collection();
    utf16_indexed(s)
}

#[test]
fn side_tables_drop_an_owner_that_dies_in_a_young_collection() {
    assert!(!on_fresh_heap(|| utf16_index_kept(false)));
    assert!(on_fresh_heap(|| utf16_index_kept(true)));
}

/// The predicate itself: an untraced promotion has no dead.
#[test]
fn nothing_dies_in_an_untraced_promotion() {
    let died = |mode: u8, traced: bool| {
        std::thread::spawn(move || {
            let _guard = CopyingNurseryTestGuard::new(0);
            let _mode = died_sabotage::Guard::arm(mode);
            let s = young_leaf();
            let header = unsafe { &*header_from_user_ptr(s as *const u8) };
            [
                crate::arena::HeapSpace::NurseryEden,
                crate::arena::HeapSpace::PromotedYoung,
            ]
            .map(|space| died_in_this_minor(header, space, traced))
        })
        .join()
        .unwrap()
    };
    assert_eq!(died(0, true), [true, true]);
    assert_eq!(died(0, false), [false, false]);
    assert_eq!(died(died_sabotage::UNTRACED_COUNTS, false), [true, true]);
}

mod grown;
