//! A non-moving test heap implements the synchronous version-3 callbacks.
//! Retain the payload bytes so lookups can check the identity of a cleared key.
use super::*;
use crate::object::ObjectHeader;
use crate::value::js_nanbox_pointer;
use std::cell::RefCell;
use std::collections::HashSet;

thread_local! {
    static OWNED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    static DEAD: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    /// Owned, live payloads the host's liveness query declines (answers 0,
    /// Unknown) although it owns them.
    static DECLINED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    static NEXT_EPOCH: Cell<u64> = const { Cell::new(1) };
}

unsafe extern "C" fn allocate(size: usize, align: usize, _kind: u8) -> *mut u8 {
    let align = align.max(GC_HEADER_SIZE).max(16);
    let layout = std::alloc::Layout::from_size_align(size + align, align).unwrap();
    let base = std::alloc::alloc_zeroed(layout);
    assert!(!base.is_null());
    let payload = base.add(align);
    OWNED.with(|owned| owned.borrow_mut().insert(payload as usize));
    payload
}
unsafe extern "C" fn reallocate(_: *mut u8, _: usize) -> *mut u8 {
    unreachable!("no relocation in this test")
}
unsafe extern "C" fn collect() -> u64 {
    0
}
unsafe extern "C" fn owns(addr: usize) -> u32 {
    OWNED.with(|owned| u32::from(owned.borrow().contains(&addr)))
}
unsafe extern "C" fn query(_: *mut c_void, addr: usize) -> u32 {
    if DECLINED.with(|declined| declined.borrow().contains(&addr)) {
        return 0;
    }
    if DEAD.with(|dead| dead.borrow().contains(&addr)) {
        2
    } else {
        owns(addr)
    }
}
unsafe extern "C" fn record(context: *mut c_void, slots: *const PerryEphemeronV2) {
    let records = &mut *(context as *mut Vec<(usize, usize, u32)>);
    records.push((
        (*slots).key_candidate,
        (*slots).value_candidate,
        (*slots).key_kind,
    ));
}

unsafe extern "C" fn note(_: u32, _: usize) -> u32 {
    1
}
unsafe extern "C" fn safepoint() -> u32 {
    1
}
unsafe extern "C" fn live() -> usize {
    0
}

unsafe extern "C" fn transfer(source: usize, target: usize) -> u32 {
    assert_eq!((owns(source), owns(target)), (1, 1));
    // The host retains the old allocation through the replacement's alias
    // edge. Store it in the test allocator's prefix, before the GC header.
    *((target - GC_HEADER_SIZE) as *mut usize).sub(1) = source;
    1
}

unsafe extern "C" fn identity(source: usize) -> usize {
    panic!("collection hashing must use the array's identity token: {source}")
}

/// A fresh test thread: every managed allocation is the host's.
fn install(version: u32) {
    crate::string::reset_native_program_atom_directory();
    unsafe { std::env::set_var("PERRY_EXPERIMENTAL_EXTERNAL_GC_FOUNDATION", "1") };
    let table = HostGC {
        version,
        size: std::mem::size_of::<HostGC>() as u32,
        allocate,
        reallocate,
        collect,
        owns_payload: owns,
    };
    assert_eq!(unsafe { perry_gc_set_host(&table) }, 1);
    let growth = super::super::array_growth::HostArrayGrowthV1 {
        version: 1,
        size: std::mem::size_of::<super::super::array_growth::HostArrayGrowthV1>() as u32,
        transfer: Some(transfer),
        identity: Some(identity),
    };
    assert_eq!(
        unsafe { super::super::array_growth::perry_gc_set_host_array_growth_v1(&growth) },
        1
    );
    let bytes = super::super::HostExternalBytesV1 {
        version: 1,
        size: std::mem::size_of::<super::super::HostExternalBytesV1>() as u32,
        note,
        safepoint,
        live_bytes: live,
    };
    assert_eq!(
        unsafe { super::super::perry_gc_set_host_external_bytes_v1(&bytes) },
        1
    );
}

/// One host collection: `weak` runs between the fixed point and post-trace.
fn host_epoch(weak: impl FnOnce()) {
    let epoch = NEXT_EPOCH.with(|next| next.replace(next.get() + 1));
    assert_eq!(perry_gc_host_trace_begin_v3(epoch), 1);
    weak();
    assert_eq!(
        unsafe { perry_gc_host_post_trace_v3(epoch, std::ptr::null_mut(), Some(query)) },
        1
    );
}

fn visit(payload: *mut u8) -> (u32, Vec<(usize, usize, u32)>) {
    let mut records = Vec::new();
    let rc = unsafe {
        perry_gc_visit_weak_collection_v2(
            payload,
            (&mut records as *mut Vec<_>).cast(),
            Some(record),
        )
    };
    (rc, records)
}

fn clear(payload: *mut u8) -> (u32, u32) {
    let mut removed = u32::MAX;
    let rc = unsafe {
        perry_gc_clear_dead_weak_collection_v2(
            payload,
            std::ptr::null_mut(),
            Some(query),
            &mut removed,
        )
    };
    (rc, removed)
}

unsafe extern "C" fn edge(context: *mut c_void, address: usize) {
    (*context.cast::<Vec<usize>>()).push(address);
}

/// Run the host marking and ephemeron fixed point from the test program's
/// roots. Clearing visits only live payloads reported by the weak adapter.
fn collect_from(roots: &[usize]) -> u32 {
    let mut removed = 0;
    host_epoch(|| {
        let mut work = roots.to_vec();
        let mut live = HashSet::new();
        let mut weak = Vec::new();
        let mut pending = Vec::new();
        loop {
            while let Some(address) = work.pop() {
                if unsafe { owns(address) } == 0 || !live.insert(address) {
                    continue;
                }
                let alias = unsafe { *((address - GC_HEADER_SIZE) as *const usize).sub(1) };
                work.push(alias);
                let payload = address as *mut u8;
                let (kind, records) = visit(payload);
                match kind {
                    0 => unsafe {
                        perry_gc_visit_object_edges(
                            payload,
                            (&mut work as *mut Vec<usize>).cast(),
                            edge,
                        );
                    },
                    1 => {
                        weak.push(payload);
                        for (key, value, kind) in records {
                            match kind {
                                1 => pending.push((key, value)),
                                2 => work.push(value),
                                _ => panic!("invalid ephemeron kind {kind}"),
                            }
                        }
                    }
                    _ => panic!("invalid weak collection"),
                }
            }
            pending.retain(|&(key, value)| {
                if live.contains(&key) {
                    work.push(value);
                    false
                } else {
                    true
                }
            });
            if work.is_empty() {
                break;
            }
        }
        DEAD.with(|dead| {
            OWNED.with(|owned| {
                *dead.borrow_mut() = owned.borrow().difference(&live).copied().collect();
            })
        });
        for payload in weak {
            let (rc, count) = clear(payload);
            assert_eq!(rc, 1, "the host weak pass stopped (protocol error)");
            removed += count;
        }
    });
    removed
}

fn boxed<T>(ptr: *const T) -> f64 {
    js_nanbox_pointer(ptr as i64)
}

fn truthy(value: f64) -> bool {
    value.to_bits() == crate::value::TAG_TRUE
}

fn host_key() -> *mut ObjectHeader {
    let object = crate::object::js_object_alloc(0, 0);
    assert!(host_owns_payload(object as usize));
    object
}

/// SEEDRELOAD1: an image key list cell is never host memory, so the host
/// answers Unknown for it at post-trace. A host full trace keeps its trie
/// node: a by-names walk of its keys after the collection still reaches the
/// cell (no heap list for the sequence), and the seed relinks on it (the next
/// document's seed run; a refused relink aborts startup).
fn image_seed_list_through_a_host_full_trace(content: u32) {
    install(3);
    let list = crate::gc::tests::image_seeds::value_done_list();
    crate::gc::tests::image_seeds::install_value_done_seed(content);
    host_epoch(|| {});
    let walked =
        unsafe { crate::object::static_shapes::canonical_keys_for_names(&[b"value", b"done"]) }
            .arr() as u64;
    assert_eq!(
        walked, list,
        "a host collection retired the image list's trie node: a by-names walk minted a heap list"
    );
    crate::gc::tests::image_seeds::install_value_done_seed(content + 1);
}

#[test]
fn a_host_full_trace_keeps_an_image_seed_list_canonical() {
    image_seed_list_through_a_host_full_trace(0x3c1);
}

/// Sabotage twin: without the image answer the host collection retires the
/// cell's node and the walk mints a second list.
#[test]
#[should_panic(expected = "a host collection retired the image list")]
fn sabotaged_recycled_image_list_is_retired_by_a_host_full_trace() {
    crate::object::canonical_keys::IMAGE_LIST_RECYCLED_SABOTAGE.with(|s| s.set(true));
    // The pre-HOSTPROBE1 reading too: the host's refusal is read as recycled.
    crate::value::addr_class::UNKNOWN_READS_DEAD_SABOTAGE.with(|s| s.set(true));
    image_seed_list_through_a_host_full_trace(0x3c3);
}

/// HOSTPROBE1: the host declines a live list it owns (its post-trace query
/// answers Unknown). The canonical trie keeps the list's node: a by-names walk
/// after the collection returns the same list instead of minting a second one.
fn declined_list_through_a_host_full_trace(names: &[&[u8]]) {
    install(3);
    crate::value::addr_class::UNKNOWN_MORTAL_ALLOWED.with(|s| s.set(true));
    let list = unsafe { crate::object::static_shapes::canonical_keys_for_names(names) }.arr();
    assert!(host_owns_payload(list as usize));
    DECLINED.with(|declined| declined.borrow_mut().insert(list as usize));
    host_epoch(|| {});
    DECLINED.with(|declined| declined.borrow_mut().clear());
    let walked = unsafe { crate::object::static_shapes::canonical_keys_for_names(names) }.arr();
    assert_eq!(
        walked, list,
        "a host Unknown retired a live list's trie node: a by-names walk minted a second list"
    );
}

#[test]
fn a_host_declined_live_list_keeps_its_trie_node() {
    declined_list_through_a_host_full_trace(&[b"hp1a", b"hp1b"]);
}

/// Sabotage twin: Unknown read as Dead retires the node.
#[test]
#[should_panic(expected = "a host Unknown retired a live list's trie node")]
fn sabotaged_unknown_as_dead_retires_a_declined_list() {
    crate::value::addr_class::UNKNOWN_READS_DEAD_SABOTAGE.with(|s| s.set(true));
    declined_list_through_a_host_full_trace(&[b"hp1c", b"hp1d"]);
}

/// HOSTPROBE1: the class keys memo keeps an entry whose live list the host
/// declines at post-trace.
fn declined_class_keys_memo_through_a_host_full_trace(names: &[&[u8]]) {
    const DECLINED_KEYS_CLASS_ID: u32 = 0x7f1e_0001;
    install(3);
    crate::value::addr_class::UNKNOWN_MORTAL_ALLOWED.with(|s| s.set(true));
    let keys = unsafe { crate::object::static_shapes::canonical_keys_for_names(names) };
    let list = keys.arr() as usize;
    crate::state::state()
        .object_hot
        .class_keys_by_id
        .borrow_mut()
        .insert(DECLINED_KEYS_CLASS_ID, (list, 0, keys.count(), keys.node()));
    DECLINED.with(|declined| declined.borrow_mut().insert(list));
    host_epoch(|| {});
    DECLINED.with(|declined| declined.borrow_mut().clear());
    let kept = crate::state::state()
        .object_hot
        .class_keys_by_id
        .borrow_mut()
        .remove(&DECLINED_KEYS_CLASS_ID)
        .map(|entry| entry.0);
    assert_eq!(
        kept,
        Some(list),
        "a host Unknown dropped a live class keys memo entry"
    );
}

#[test]
fn a_host_declined_class_keys_list_keeps_its_memo() {
    declined_class_keys_memo_through_a_host_full_trace(&[b"hp1e", b"hp1f"]);
}

/// Sabotage twin: Unknown read as Dead drops the entry.
#[test]
#[should_panic(expected = "a host Unknown dropped a live class keys memo entry")]
fn sabotaged_unknown_as_dead_drops_a_declined_class_keys_memo() {
    crate::value::addr_class::UNKNOWN_READS_DEAD_SABOTAGE.with(|s| s.set(true));
    declined_class_keys_memo_through_a_host_full_trace(&[b"hp1g", b"hp1h"]);
}

/// HOSTPROBE1 debug check: a host that declines a mortal (heap) address trips
/// the assertion the two prunes make on Unknown. Called directly: a panic
/// cannot unwind out of the host callback.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "host declined a mortal address")]
fn a_declined_mortal_address_trips_the_unknown_assertion() {
    install(3);
    let list =
        unsafe { crate::object::static_shapes::canonical_keys_for_names(&[b"hp1m", b"hp1n"]) }
            .arr();
    assert!(host_owns_payload(list as usize));
    crate::value::addr_class::debug_assert_unknown_is_immortal(list as usize);
}

/// The image and permanent-symbol arms of the same assertion hold.
#[test]
fn a_declined_immortal_address_passes_the_unknown_assertion() {
    install(3);
    let symbol = crate::symbol::persistent_symbol("perry.hostprobe1.immortal");
    crate::value::addr_class::debug_assert_unknown_is_immortal(symbol as usize);
    let image = crate::gc::tests::image_seeds::value_done_list();
    crate::value::addr_class::debug_assert_unknown_is_immortal(image as usize);
}

/// The weak pass sees every live entry as a conditional pair (an immortal
/// symbol key as a permanent one), unlinks exactly the dead key after the
/// fixed point, and keeps the others by their stable hash.
#[test]
fn host_weak_pass_unlinks_only_the_dead_key() {
    install(3);
    let (dead, live) = (host_key(), host_key());
    let runtime = crate::symbol::persistent_symbol("perry.c8c.table");
    let keys = [boxed(dead), boxed(live), boxed(runtime)];
    let map = crate::weakref::js_weakmap_new();
    for (index, key) in keys.iter().enumerate() {
        crate::weakref::js_weakmap_set(boxed(map), *key, index as f64);
    }
    let has = |key| truthy(crate::weakref::js_weakmap_has(boxed(map), key));
    // A value reachable only through a live key becomes a live key itself.
    let chained = host_key();
    crate::weakref::js_weakmap_set(boxed(map), boxed(live), boxed(chained));
    crate::weakref::js_weakmap_set(boxed(map), boxed(chained), 42.0);
    let before = perry_gc_weak_entries_cleared_epoch_v1();
    let roots = [map as usize, live as usize];
    assert_eq!(collect_from(&roots), 1);
    assert!(has(boxed(chained)));
    assert_ne!(perry_gc_weak_entries_cleared_epoch_v1(), before);
    assert!(!has(keys[0]));
    assert!(has(keys[1]));
    assert!(has(keys[2]));
    // A second collection with nothing dead removes nothing.
    assert_eq!(collect_from(&roots), 0);
    assert!(has(keys[1]));
}

/// Host objects keep their identity in Map, Set and WeakMap across a host
/// collection, and a grown array (a second address behind a forwarding
/// stub) is found by both names through main's identity token.
#[test]
#[cfg(feature = "native-host-objects")]
fn map_set_and_weakmap_identity_survive_a_host_epoch_and_array_growth() {
    install(3);
    let map = crate::map::js_map_alloc(4);
    let set = crate::set::js_set_alloc(4);
    let weak = boxed(crate::weakref::js_weakmap_new());
    let object = boxed(crate::object::js_object_alloc(0, 0));
    let array = crate::array::js_array_alloc(1);
    let old = boxed(array);
    let map = crate::map::js_map_set(map, object, 1.0);
    let map = crate::map::js_map_set(map, old, 2.0);
    let set = crate::set::js_set_add(set, object);
    let set = crate::set::js_set_add(set, old);
    crate::weakref::js_weakmap_set(weak, object, 3.0);
    crate::weakref::js_weakmap_set(weak, old, 4.0);
    let roots = [
        map as usize,
        set as usize,
        (weak.to_bits() & crate::value::POINTER_MASK) as usize,
    ];
    assert_eq!(collect_from(&roots), 0);
    let mut grown = array;
    for i in 0..64 {
        grown = crate::array::js_array_push_f64(grown, f64::from(i));
    }
    assert_ne!(grown, array, "growth gave the array a second address");
    for key in [object, old, boxed(grown)] {
        assert_eq!(crate::map::js_map_has(map, key), 1);
        assert_eq!(crate::set::js_set_has(set, key), 1);
        assert!(truthy(crate::weakref::js_weakmap_has(weak, key)));
    }
    assert_eq!(collect_from(&roots), 0);
    assert_eq!(crate::map::js_map_has(map, boxed(grown)), 1);
    assert_eq!(crate::set::js_set_has(set, boxed(grown)), 1);
    assert!(truthy(crate::weakref::js_weakmap_has(weak, boxed(grown))));
}

/// An array that grew has two addresses on a host heap, and the host keeps
/// both while either is live (`array_growth`'s transfer contract). So a weak
/// slot written before the growth stays findable while only the grown address
/// is held, and every one is cleared once neither is.
#[test]
#[cfg(feature = "native-host-objects")]
fn a_weak_slot_follows_an_array_that_grew_on_a_host_heap() {
    install(3);
    extern "C" fn cleanup(
        _: *const crate::closure::ClosureHeader,
        _: crate::closure::JsThis,
        _: f64,
    ) -> f64 {
        0.0
    }
    let callback = crate::closure::js_closure_alloc(crate::fn_info!(cleanup, 1), 0);
    let registry = crate::weakref::js_finreg_new(boxed(callback));
    let array = crate::array::js_array_alloc(1);
    let old = boxed(array);
    let map = boxed(crate::weakref::js_weakmap_new());
    let set = boxed(crate::weakref::js_weakset_new());
    crate::weakref::js_weakmap_set(map, old, 4.0);
    crate::weakref::js_weakset_add(set, old);
    let weak_ref = crate::weakref::js_weakref_new(old);
    crate::weakref::js_finreg_register(boxed(registry), old, 7.0, old);
    let mut grown = array;
    for i in 0..64 {
        grown = crate::array::js_array_push_f64(grown, f64::from(i));
    }
    assert_ne!(grown, array, "premise: the array has a second address");
    let address = |value: f64| (value.to_bits() & crate::value::POINTER_MASK) as usize;
    let jobs = crate::weakref::pending_finalization_jobs_count();
    let holders = [
        address(map),
        address(set),
        weak_ref as usize,
        registry as usize,
    ];
    let mut roots = holders.to_vec();
    roots.push(grown as usize);
    for _ in 0..2 {
        assert_eq!(collect_from(&roots), 0, "the grown array is held");
        assert_eq!(crate::weakref::js_weakmap_get(map, boxed(grown)), 4.0);
        assert!(truthy(crate::weakref::js_weakset_has(set, boxed(grown))));
        let target = crate::weakref::js_weakref_deref(boxed(weak_ref));
        assert_eq!(
            crate::value::resolve_forwarding(address(target)),
            grown as usize
        );
    }
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), jobs);
    // The map's key, the set's key, the WeakRef, the record's target and token.
    assert_eq!(collect_from(&holders), 5);
    assert_eq!(
        crate::weakref::js_weakref_deref(boxed(weak_ref)).to_bits(),
        crate::value::TAG_UNDEFINED
    );
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), jobs + 1);
}

/// CanBeHeldWeakly on a host heap: a host cell and the immortal runtime and
/// well-known symbols may be weak keys; Symbol.for symbols and primitives
/// may not.
#[test]
fn host_weak_key_admission_follows_can_be_held_weakly_for_symbols() {
    install(3);
    let runtime = crate::symbol::persistent_symbol("perry.c8c.runtime");
    let well_known = crate::symbol::well_known_symbol("iterator");
    let name = crate::string::js_string_from_bytes(b"c8c".as_ptr(), 3);
    let registered = unsafe {
        crate::symbol::js_symbol_for(f64::from_bits(
            crate::value::JSValue::string_ptr(name).bits(),
        ))
    };
    for (name, value, admitted) in [
        ("runtime", boxed(runtime), true),
        ("well-known", boxed(well_known), true),
        ("host cell", boxed(host_key()), true),
        (
            "fresh symbol",
            unsafe { crate::symbol::js_symbol_new_empty() },
            true,
        ),
        ("Symbol.for", registered, false),
        ("number", 5.0, false),
    ] {
        assert_eq!(
            crate::weakref::is_valid_weak_target(value),
            admitted,
            "{name}"
        );
    }
}

#[test]
fn host_weak_pass_clears_weakref_targets_and_queues_finalization() {
    install(3);
    extern "C" fn cleanup(
        _: *const crate::closure::ClosureHeader,
        _: crate::closure::JsThis,
        _: f64,
    ) -> f64 {
        0.0
    }
    let callback = crate::closure::js_closure_alloc(crate::fn_info!(cleanup, 1), 0);
    let registry = crate::weakref::js_finreg_new(boxed(callback));
    let (dead, live) = (
        crate::object::js_object_alloc(0, 0),
        crate::object::js_object_alloc(0, 0),
    );
    let dead_ref = crate::weakref::js_weakref_new(boxed(dead));
    let live_ref = crate::weakref::js_weakref_new(boxed(live));
    crate::weakref::js_finreg_register(boxed(registry), boxed(dead), 7.0, boxed(dead));
    assert!(!crate::weakref::weak_target_holders_allocated());
    let jobs = crate::weakref::pending_finalization_jobs_count();
    let roots = [
        registry as usize,
        dead_ref as usize,
        live_ref as usize,
        live as usize,
    ];
    // The target occurs in three weak slots: the WeakRef, the record's
    // target, and its unregister token. Each slot is cleared exactly once,
    // regardless of the host's relative visit order for record and registry.
    assert_eq!(collect_from(&roots), 3);
    assert_eq!(collect_from(&roots), 0);
    assert_eq!(
        crate::weakref::js_weakref_deref(boxed(dead_ref)).to_bits(),
        crate::value::TAG_UNDEFINED
    );
    assert_eq!(
        crate::weakref::js_weakref_deref(boxed(live_ref)).to_bits(),
        boxed(live).to_bits()
    );
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), jobs + 1);
}

/// A version-2 host clears no weak storage: weak collections are refused at
/// construction, while WeakRef keeps main's admission (and stays strong).
#[test]
#[should_panic(expected = "weak semantics require a host weak/ephemeron adapter")]
fn version_2_host_refuses_weak_collections() {
    install(2);
    assert!(crate::weakref::is_valid_weak_target(boxed(
        crate::object::js_object_alloc(0, 0)
    )));
    crate::weakref::require_host_weak_collections();
}

/// WEAKIMG1: an immortal weak key (an image cell, as `Object.prototype` is in
/// a compiled program, and a permanent symbol) under a weak-clearing host. The
/// test host cannot attribute either (its query answers Unknown), so the
/// runtime decides both Live before it asks: admitted as WeakRef target,
/// WeakMap key, WeakSet member and FinalizationRegistry target and token;
/// never cleared, never finalized, and no weak pass stops, across host fulls.
fn immortal_keys_through_host_fulls() {
    install(3);
    let image = crate::value::addr_class::realm::weak_target_fixture();
    let symbol = boxed(crate::symbol::persistent_symbol("perry.weakimg1"));
    let keys = [image, symbol];
    for key in keys {
        assert!(
            crate::weakref::is_valid_weak_target(key),
            "an immortal key was refused as a weak target"
        );
    }
    extern "C" fn cleanup(
        _: *const crate::closure::ClosureHeader,
        _: crate::closure::JsThis,
        _: f64,
    ) -> f64 {
        panic!("a FinalizationRegistry callback ran for an immortal target")
    }
    let callback = crate::closure::js_closure_alloc(crate::fn_info!(cleanup, 1), 0);
    let registry = crate::weakref::js_finreg_new(boxed(callback));
    let refs = keys.map(crate::weakref::js_weakref_new);
    let map = crate::weakref::js_weakmap_new();
    let set = crate::weakref::js_weakset_new();
    for (index, key) in keys.iter().enumerate() {
        crate::weakref::js_weakmap_set(boxed(map), *key, index as f64);
        crate::weakref::js_weakset_add(boxed(set), *key);
        crate::weakref::js_finreg_register(boxed(registry), *key, 7.0 + index as f64, *key);
    }
    let jobs = crate::weakref::pending_finalization_jobs_count();
    let before = perry_gc_weak_entries_cleared_epoch_v1();
    let roots = [
        registry as usize,
        map as usize,
        set as usize,
        refs[0] as usize,
        refs[1] as usize,
    ];
    for _ in 0..3 {
        assert_eq!(collect_from(&roots), 0);
    }
    for (index, key) in keys.iter().enumerate() {
        assert_eq!(
            crate::weakref::js_weakref_deref(boxed(refs[index])).to_bits(),
            key.to_bits()
        );
        assert!(truthy(crate::weakref::js_weakmap_has(boxed(map), *key)));
        assert_eq!(
            crate::weakref::js_weakmap_get(boxed(map), *key),
            index as f64
        );
        assert!(truthy(crate::weakref::js_weakset_has(boxed(set), *key)));
    }
    assert_eq!(perry_gc_weak_entries_cleared_epoch_v1(), before);
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), jobs);
}

#[test]
fn immortal_weak_keys_stay_live_through_host_fulls() {
    immortal_keys_through_host_fulls();
}

/// Sabotage twin 1 (base): an image cell is no immortal key, so a host that
/// clears weaks refuses it at admission (the TypeError).
#[test]
#[should_panic(expected = "an immortal key was refused as a weak target")]
fn sabotaged_image_key_is_refused_at_admission() {
    IMMORTAL_KEY_SABOTAGE.with(|s| s.set(1));
    immortal_keys_through_host_fulls();
}

/// Sabotage twin 2: an image cell admitted but treated as a host key; the
/// weak pass asks the host, which cannot attribute it: protocol stop.
#[test]
#[should_panic(expected = "the host weak pass stopped")]
fn sabotaged_image_key_asking_the_host_stops_the_weak_pass() {
    IMMORTAL_KEY_SABOTAGE.with(|s| s.set(2));
    immortal_keys_through_host_fulls();
}
