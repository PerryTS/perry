use super::super::barrier::RememberedSetClearState;
use super::super::*;
use super::support::*;
use crate::closure::js_closure_alloc;

mod incremental_barrier;

unsafe fn field_index_not_on_last_page(fields: *mut u64, field_count: u32) -> usize {
    assert!(field_count > 1);
    let last_page =
        crate::arena::generation_page_for_addr(fields.add(field_count as usize - 1) as usize);
    for i in 0..field_count as usize {
        if crate::arena::generation_page_for_addr(fields.add(i) as usize) != last_page {
            return i;
        }
    }
    panic!("test object did not span multiple field pages");
}

unsafe fn field_indices_on_distinct_pages(fields: *mut u64, field_count: u32) -> (usize, usize) {
    assert!(field_count > 1);
    let first = field_index_not_on_last_page(fields, field_count);
    let first_page = crate::arena::generation_page_for_addr(fields.add(first) as usize);
    for i in 0..field_count as usize {
        if crate::arena::generation_page_for_addr(fields.add(i) as usize) != first_page {
            return (first, i);
        }
    }
    panic!("test object did not span two field pages");
}

fn remembered_maintenance_entry_count() -> usize {
    let external_dirty =
        EXTERNAL_DIRTY_SLOT_PAGES.with(|s| s.borrow().values().map(Vec::len).sum::<usize>());
    let fallback = REMEMBERED_SET.with(|s| s.borrow().len());
    external_dirty + fallback
}

/// The external-slot pair cache answers a repeated `(header, page)` mark
/// without touching the table, records nothing twice, and is dropped when
/// the table drops the pair — so the next mark re-records it.
#[test]
fn external_dirty_slot_pair_cache_mirrors_the_table() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    let header = 0x7000_0000usize;
    let page = 0x1234usize;
    let entries =
        || EXTERNAL_DIRTY_SLOT_PAGES.with(|s| s.borrow().values().map(Vec::len).sum::<usize>());

    assert!(
        super::super::barrier::mark_dirty_external_slot_page(header, page),
        "first mark records the pair"
    );
    assert_eq!(entries(), 1);
    assert!(
        !super::super::barrier::mark_dirty_external_slot_page(header, page),
        "cache hit: nothing new"
    );
    assert_eq!(entries(), 1, "a hit records nothing");
    // A different header on the same page is a miss that records.
    assert!(super::super::barrier::mark_dirty_external_slot_page(
        header + 0x100,
        page
    ));
    assert_eq!(entries(), 2);
    // Back to the first pair: the table still holds it, so not new — and the
    // cache now names the second pair, so this goes through the table.
    assert!(!super::super::barrier::mark_dirty_external_slot_page(
        header, page
    ));
    assert_eq!(entries(), 2);

    // Clearing the remembered set drops the pairs and the cache with them:
    // the same mark records again.
    reset_remembered_set();
    assert_eq!(entries(), 0);
    assert!(
        super::super::barrier::mark_dirty_external_slot_page(header + 0x100, page),
        "re-recorded after the clear"
    );
    assert_eq!(entries(), 1);
    reset_remembered_set();
}

#[test]
fn incremental_mark_barrier_active_count_tracks_thread_activation() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    let before = PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT.load(Ordering::SeqCst);
    let valid_ptrs = ValidPointerSet::new();

    let active = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
    assert_eq!(
        PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT.load(Ordering::SeqCst),
        before + 1
    );
    // Replacing the active cycle state on the same thread must not count the
    // thread twice.
    incremental_mark_barrier_enable(&valid_ptrs, true);
    assert_eq!(
        PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT.load(Ordering::SeqCst),
        before + 1
    );
    drop(active);
    assert_eq!(
        PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT.load(Ordering::SeqCst),
        before
    );
}

/// The opaque barrier (parent and child, no slot) lists the old parent once,
/// however often it fires, and the young collection keeps the child.
#[test]
fn test_write_barrier_old_to_young_records() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old, fields) = unsafe { alloc_old_test_object(1) };
    unsafe {
        *fields = ptr_bits(young);
    }
    assert!(!parent_remembered(old as usize));
    let before = crate::pheap::remset_len();
    js_write_barrier(ptr_bits(old as usize), ptr_bits(young));
    assert_eq!(
        crate::pheap::remset_len(),
        before + 1,
        "an old-to-young write lists its parent"
    );
    js_write_barrier(ptr_bits(old as usize), ptr_bits(young));
    assert_eq!(
        crate::pheap::remset_len(),
        before + 1,
        "a parent is listed once however often the barrier fires"
    );
    assert_remembered_parent_keeps(old as usize, young, "opaque barrier");
}

/// The slot barrier lists the old parent once and the young collection keeps
/// the child; the same bytes written without the barrier list nothing.
#[test]
fn test_write_barrier_slot_marks_dirty_page_and_dedups() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    unsafe {
        *fields = ptr_bits(young);
    }
    let before = crate::pheap::remset_len();
    assert_parent_not_remembered(old_obj as usize, "raw write");
    assert_eq!(crate::pheap::remset_len(), before);
    js_write_barrier_slot(ptr_bits(old_obj as usize), fields as u64, ptr_bits(young));
    assert_eq!(crate::pheap::remset_len(), before + 1);
    js_write_barrier_slot(ptr_bits(old_obj as usize), fields as u64, ptr_bits(young));
    assert_eq!(
        crate::pheap::remset_len(),
        before + 1,
        "the same parent is listed once"
    );
    assert_remembered_parent_keeps(old_obj as usize, young, "slot barrier");
}

/// `runtime_store_jsvalue_slot` into a parent large enough to be a run of
/// pages: the store is done, the parent is listed, the child is kept.
#[test]
fn test_barriered_slot_store_api_trace_counters() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(2048) };
    let child_bits = ptr_bits(young);
    runtime_store_jsvalue_slot(old_obj as usize, fields as usize, 0, child_bits);
    unsafe {
        assert_eq!(*fields, child_bits);
    }
    assert_remembered_parent_keeps(old_obj as usize, young, "runtime_store_jsvalue_slot");
}

#[test]
fn test_remembered_set_clear_state_slices_maintenance_entries() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();

    EXTERNAL_DIRTY_SLOT_PAGES.with(|s| {
        let mut pages = s.borrow_mut();
        pages.insert(0x1000, vec![0x10, 0x20]);
        pages.insert(0x2000, vec![0x30]);
    });
    REMEMBERED_SET.with(|s| {
        let mut headers = s.borrow_mut();
        headers.insert(0x40);
        headers.insert(0x50);
    });

    let initial = remembered_maintenance_entry_count();
    assert_eq!(initial, 5);

    let mut state = RememberedSetClearState::new();
    assert!(
        !state.step(1),
        "one cleanup unit must not drain all maintenance structures"
    );
    assert_eq!(remembered_maintenance_entry_count(), initial - 1);

    let mut calls = 1usize;
    while !state.step(1) {
        calls += 1;
        assert!(
            calls <= initial,
            "remembered cleanup should finish after one call per maintenance entry"
        );
    }

    assert!(calls > 1);
    assert_eq!(remembered_maintenance_entry_count(), 0);
}

#[test]
fn test_write_barrier_young_to_young_skipped() {
    let _guard = GcTestIsolationGuard::new();
    let parent = unsafe { alloc_nursery_test_object(1).0 as usize };
    let child = unsafe { alloc_nursery_test_object(0).0 as usize };
    let before = crate::pheap::remset_len();
    js_write_barrier(ptr_bits(parent), ptr_bits(child));
    assert_eq!(
        crate::pheap::remset_len(),
        before,
        "a young parent is traced by the young collection itself and is not listed"
    );
    assert_parent_not_remembered(parent, "young parent");
}

#[test]
fn test_write_barrier_old_to_old_skipped() {
    let _guard = GcTestIsolationGuard::new();
    let (parent, fields) = unsafe { alloc_old_test_object(1) };
    let (child, _) = unsafe { alloc_old_test_object(0) };
    unsafe {
        *fields = ptr_bits(child as usize);
    }
    let before = crate::pheap::remset_len();
    js_write_barrier(ptr_bits(parent as usize), ptr_bits(child as usize));
    js_write_barrier_slot(
        ptr_bits(parent as usize),
        fields as u64,
        ptr_bits(child as usize),
    );
    assert_eq!(
        crate::pheap::remset_len(),
        before,
        "an old child needs no record"
    );
    assert_parent_not_remembered(parent as usize, "old child");
}

/// A young string stored under STRING_TAG is a young child like any other.
#[test]
fn test_write_barrier_old_to_young_string_tag() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young_str = crate::arena::arena_alloc_gc(32, 8, GC_TYPE_STRING) as usize;
    let (old, fields) = unsafe { alloc_old_test_object(1) };
    unsafe {
        *fields = STRING_TAG | young_str as u64;
    }
    js_write_barrier(ptr_bits(old as usize), STRING_TAG | young_str as u64);
    assert_remembered_parent_keeps(old as usize, young_str, "string child");
}

#[test]
fn test_write_barrier_non_pointer_child_skipped() {
    let _guard = GcTestIsolationGuard::new();
    let (old, _fields) = unsafe { alloc_old_test_object(1) };
    let before = crate::pheap::remset_len();
    // INTERNAL_WORD_TAG, an inline short string and a plain number in child position.
    for child in [
        0x7FFE_0000_0000_002A_u64,
        0x7FF9_0500_0000_0000_u64,
        3.14_f64.to_bits(),
    ] {
        js_write_barrier(ptr_bits(old as usize), child);
        assert_eq!(
            crate::pheap::remset_len(),
            before,
            "a child that is no heap reference lists nothing: {child:#x}"
        );
        assert_parent_not_remembered(old as usize, "non-pointer child");
    }
}

#[test]
fn test_write_barrier_non_pointer_parent_skipped() {
    let _guard = GcTestIsolationGuard::new();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let before = crate::pheap::remset_len();
    js_write_barrier_slot(0x7FFE_0000_0000_002A_u64, 0, ptr_bits(young));
    assert_eq!(
        crate::pheap::remset_len(),
        before,
        "a parent that is no heap reference lists nothing"
    );
}

/// A parent stays listed for as long as its child is young: the young
/// collection that ages the child without making it old keeps the record.
#[test]
fn test_gc_collect_minor_restores_live_old_young_rs() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old, fields) = unsafe { alloc_old_test_object(1) };
    unsafe {
        *fields = ptr_bits(young);
    }
    js_write_barrier_slot(ptr_bits(old as usize), fields as u64, ptr_bits(young));
    assert_remembered_parent_keeps(old as usize, young, "first young collection");
    for round in 0..3 {
        assert!(
            !crate::pheap::is_young_cell(young) || parent_remembered(old as usize),
            "round {round}: the child is still young and its old parent is no longer listed"
        );
        let _no_stack = ConservativeScanDisabledGuard::new();
        let _ = gc_collect_minor();
        assert!(
            collection_reached(young),
            "round {round}: a later young collection lost the child"
        );
    }
}

/// The negative of every store test: the same bytes written without a barrier
/// leave the old parent unlisted.
#[test]
fn test_old_young_edge_verifier_rejects_unbarriered_old_object_field() {
    let _guard = GcTestIsolationGuard::new();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    let before = crate::pheap::remset_len();
    unsafe {
        *fields = ptr_bits(young);
    }
    assert_eq!(crate::pheap::remset_len(), before);
    assert_parent_not_remembered(old_obj as usize, "raw write");
    unsafe {
        *fields = 0;
    }
}

/// An element store into an old array lists the array.
#[test]
fn test_old_young_edge_verifier_accepts_barriered_array_element() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_arr, elements) = unsafe { alloc_old_test_array(1) };
    unsafe {
        *elements = ptr_bits(young);
    }
    js_write_barrier_slot(ptr_bits(old_arr as usize), elements as u64, ptr_bits(young));
    assert_remembered_parent_keeps(old_arr as usize, young, "array element");
}

/// A store into the entries of an old Map lists the Map's store.
#[test]
fn test_old_young_edge_verifier_accepts_map_external_slot() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (map, entries, layout) = unsafe { alloc_old_test_map(4) };
    let store = unsafe { crate::map::test_map_store_word(map) };
    unsafe {
        (*map).size = 1;
        (*map).used = 1;
        *entries = ptr_bits(young);
    }
    write_barrier_slot_inner(ptr_bits(store), entries as usize, ptr_bits(young), true);
    assert_remembered_parent_keeps(store, young, "map entry");
    unsafe {
        retire_old_test_map(map, entries, layout);
    }
}

#[test]
fn test_old_young_edge_verifier_trace_json_shape() {
    let _guard = GcTestIsolationGuard::new();
    let mut trace = GcCycleTrace::new(
        GcCollectionKind::Minor,
        GcTriggerSnapshot {
            kind: GcTriggerKind::Direct,
            steps_before: Some(GcStepSnapshot::current()),
        },
    )
    .expect("test requested GC trace capture");
    trace.old_young_edge_verifier = OldYoungEdgeVerifyStats {
        checked_old_objects: 3,
        checked_remembered_pages: 2,
        checked_old_to_young_edges: 1,
        missing_edges: 1,
        first_missing: Some(OldYoungEdgeMissing {
            parent: 0x1111,
            slot: 0x2222,
            child: 0x3333,
            ..Default::default()
        }),
        ..Default::default()
    };
    trace.record_phase("old_young_edge_verify", std::time::Duration::from_micros(7));

    let event = trace.into_json(GcStepSnapshot::current());

    assert_eq!(event["old_young_edge_verifier"]["checked_old_objects"], 3);
    assert_eq!(
        event["old_young_edge_verifier"]["checked_remembered_pages"],
        2
    );
    assert_eq!(
        event["old_young_edge_verifier"]["checked_old_to_young_edges"],
        1
    );
    assert_eq!(event["old_young_edge_verifier"]["missing_edges"], 1);
    assert_eq!(
        event["old_young_edge_verifier"]["first_missing"]["parent"],
        0x1111
    );
    assert_eq!(event["phase_us"]["old_young_edge_verify"], 7);
}

/// #11362: the hand-built fixture Map must not inherit recycled arena bytes.
/// `arena_alloc_gc_old` does not zero, so poison the payload the way a
/// previous occupant would (the suite's crash carried `0x7878…`) and require
/// the fixture initialiser to leave the owned `store` box and the traced
/// `meta` edge null. A non-null `store` is freed by the thread-exit arena
/// drop, which is how the entry-scan test SIGSEGV'd after it had passed.
#[test]
fn old_test_map_fixture_initialises_every_header_word_over_recycled_bytes() {
    let _guard = GcTestIsolationGuard::new();
    let map = crate::arena::arena_alloc_gc_old(
        std::mem::size_of::<crate::map::MapHeader>(),
        8,
        GC_TYPE_MAP,
    ) as *mut crate::map::MapHeader;
    let layout = std::alloc::Layout::from_size_align(16 * 4, 8).unwrap();
    let entries = unsafe { std::alloc::alloc_zeroed(layout) } as *mut u64;
    assert!(!entries.is_null());
    let (store, meta, size, used, epoch) = unsafe {
        std::ptr::write_bytes(
            map as *mut u8,
            0x78,
            std::mem::size_of::<crate::map::MapHeader>(),
        );
        init_test_map_header(map, entries, 4);
        let observed = (
            crate::map::test_map_store_word(map),
            (*map).meta as usize,
            (*map).size,
            (*map).used,
            (*map).compaction_epoch,
        );
        // Scrub BEFORE asserting: a failing arm must fail as a test, not as a
        // thread-exit SIGSEGV that takes the whole suite down with it.
        std::ptr::write_bytes(
            map as *mut u8,
            0,
            std::mem::size_of::<crate::map::MapHeader>(),
        );
        retire_old_test_map(map, entries, layout);
        observed
    };
    assert_eq!(
        store, 0,
        "fixture left recycled bytes in MapHeader.store; the thread-exit \
         arena drop would Box::from_raw them"
    );
    assert_eq!(
        meta, 0,
        "fixture left recycled bytes in the traced meta edge"
    );
    assert_eq!((size, used, epoch), (0, 0, 0));
}

/// A cached element stored into an old lazy array lists the lazy array.
#[test]
fn test_dirty_lazy_array_element_slot_scan_marks_cached_child() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let cached_length = 4usize;
    let lazy = crate::arena::arena_alloc_gc_old(
        std::mem::size_of::<crate::json_tape::LazyArrayHeader>()
            + cached_length * std::mem::size_of::<crate::value::JSValue>(),
        8,
        GC_TYPE_LAZY_ARRAY,
    ) as *mut crate::json_tape::LazyArrayHeader;
    let cached_child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    unsafe {
        (*lazy).cached_length = cached_length as u32;
        (*lazy).capacity = cached_length as u32;
        (*lazy).named = std::ptr::null_mut();
        (*lazy).ek_prefix = 0;
        (*lazy).ek_kind = 0;
        (*lazy).magic = crate::json_tape::LAZY_ARRAY_MAGIC;
        (*lazy).root_idx = 0;
        (*lazy).tape_len = 0;
        (*lazy).tape = std::ptr::null_mut();
        (*lazy).blob_str = std::ptr::null();
        (*lazy).walk_idx = u32::MAX;
        (*lazy).walk_tape_pos = 0;
        (*lazy).cumulative_walk_steps = 0;
        (*lazy).sequential_streak = 0;
        (*lazy).cached_count = 1;
        for i in 0..cached_length {
            crate::json_tape::lazy_slot(lazy, i).write(crate::value::TAG_HOLE);
        }
        let slot = crate::json_tape::lazy_slot(lazy, 1);
        slot.write(ptr_bits(cached_child));
        crate::gc::runtime_write_barrier_slot(lazy as usize, slot as usize, ptr_bits(cached_child));
    }
    assert_remembered_parent_keeps(lazy as usize, cached_child, "lazy array cached element");
}

#[test]
fn test_dirty_page_map_growth_span_marks_new_entries_pages() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_remembered_set();
    clear_marks();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    // The grown store must be born old (over the large-object threshold) for
    // its copied young children to need the replayed barrier.
    let map = crate::map::js_map_alloc(8192);
    for i in 0..8192 {
        crate::map::js_map_set(map, i as f64, 0.0);
    }
    crate::map::js_map_set(map, 8191.0, f64::from_bits(ptr_bits(young)));
    reset_remembered_set();
    crate::map::js_map_set(map, 8192.0, 0.0);
    assert_eq!(unsafe { (*map).capacity }, 16384);
    assert!(crate::arena::pointer_in_old_gen(unsafe {
        crate::map::test_map_store_word(map)
    }));
    let stats = mark_remembered_set_roots(&build_valid_pointer_set());
    assert!(stats.dirty_pages_scanned >= 1);
    assert_eq!(stats.newly_marked, 1);
    unsafe {
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(young as *const u8)) & GC_FLAG_MARKED,
            0
        );
    }
    clear_marks();
    remembered_set_clear();
}

/// A store into the elements of an old Set lists the Set's store.
#[test]
fn test_dirty_page_set_external_slot_marks_child() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (set, elements, layout) = unsafe { alloc_old_test_set(1) };
    let store = unsafe { crate::set::test_set_store_word(set) };
    unsafe {
        (*set).size = 1;
        (*set).used = 1;
    }
    runtime_store_gc_jsvalue_slot(store, elements as usize, ptr_bits(young));
    assert_eq!(unsafe { *elements }, ptr_bits(young));
    assert_remembered_parent_keeps(store, young, "set element");
    unsafe {
        retire_old_test_set(set, elements, layout);
    }
}

/// Resolving an old Promise with a young value lists the Promise.
#[test]
fn test_dirty_page_promise_value_slot_marks_child() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let promise = unsafe { alloc_old_test_promise() };
    crate::promise::js_promise_resolve(promise, f64::from_bits(ptr_bits(young)));
    assert_remembered_parent_keeps(promise as usize, young, "promise value");
}

pub(super) fn assert_heap_child_marked(ptr: *const u8, label: &str) {
    assert!(!ptr.is_null(), "{label} should not be null");
    unsafe {
        let header = header_from_user_ptr(ptr);
        assert_ne!(
            u8::from(crate::gc::mark_state::is_marked(header)),
            0,
            "{label} should be marked through the Promise remembered-set edge"
        );
    }
}

/// Every Promise entry that stores a reference field of an old Promise lists it.
#[test]
fn test_promise_pointer_field_stores_dirty_old_page() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();

    let promise = unsafe { alloc_old_test_promise() };
    let callback = js_closure_alloc(crate::fn_info!(test_captured_singleton_func, 0), 0);
    let next = crate::promise::js_promise_then(promise, callback, std::ptr::null());
    assert_remembered_parent_keeps(
        promise as usize,
        [callback as usize, next as usize],
        "js_promise_then",
    );

    let inner = unsafe { alloc_old_test_promise() };
    let outer = crate::promise::js_promise_new();
    crate::promise::js_promise_resolve_with_promise(outer, inner);
    assert_remembered_parent_keeps(
        inner as usize,
        outer as usize,
        "js_promise_resolve_with_promise",
    );

    let promise = unsafe { alloc_old_test_promise() };
    let fulfill = js_closure_alloc(crate::fn_info!(test_captured_singleton_func, 0), 0);
    let reject = js_closure_alloc(crate::fn_info!(test_captured_singleton_func, 0), 0);
    crate::promise::js_promise_attach_handlers(promise, fulfill, reject);
    assert_remembered_parent_keeps(
        promise as usize,
        [fulfill as usize, reject as usize],
        "js_promise_attach_handlers",
    );

    let promise = unsafe { alloc_old_test_promise() };
    let on_finally = js_closure_alloc(crate::fn_info!(test_captured_singleton_func, 0), 0);
    let _next = crate::promise::js_promise_finally(promise, on_finally);
    let (fulfill_wrap, reject_wrap) = unsafe { ((*promise).on_fulfilled, (*promise).on_rejected) };
    assert_remembered_parent_keeps(
        promise as usize,
        [fulfill_wrap as usize, reject_wrap as usize],
        "js_promise_finally",
    );
}

/// Setting a young cause on an old Error lists the Error.
#[test]
fn test_dirty_page_error_cause_slot_marks_child() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let error = unsafe { alloc_old_test_error() };
    unsafe {
        crate::error::error_set_cause(error, f64::from_bits(ptr_bits(young)));
    }
    assert_remembered_parent_keeps(error as usize, young, "error cause");
}

/// The whole path in one: barriered field store, young collection, child kept.
#[test]
fn test_gc_collect_minor_keeps_dirty_page_child_alive() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = unsafe { alloc_nursery_test_object(0).0 as usize };
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    unsafe {
        *fields = ptr_bits(young);
    }
    js_write_barrier_slot(ptr_bits(old_obj as usize), fields as u64, ptr_bits(young));
    assert_remembered_parent_keeps(old_obj as usize, young, "object field");
    assert_eq!(
        unsafe { *fields },
        ptr_bits(young),
        "the page heap does not move the child"
    );
}

/// A cell held across young collections is new, then a survivor, then old,
/// and stays old.
#[test]
fn test_minor_gc_promotes_after_two_survivals() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let user_ptr = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    unsafe {
        crate::gc::pin_object(header_from_user_ptr(user_ptr));
    }
    let generation = || cell_generation(user_ptr as usize);
    assert!(matches!(generation(), Some(crate::pheap::Gen::New)));
    let _ = gc_collect_minor();
    assert!(
        matches!(generation(), Some(crate::pheap::Gen::Survivor)),
        "the first survival makes a survivor, not yet an old cell: {:?}",
        generation().map(|g| g as u8)
    );
    let _ = gc_collect_minor();
    assert!(
        matches!(generation(), Some(crate::pheap::Gen::Old)),
        "the second survival makes the cell old: {:?}",
        generation().map(|g| g as u8)
    );
    let _ = gc_collect_minor();
    assert!(
        matches!(generation(), Some(crate::pheap::Gen::Old)),
        "an old cell stays old across later collections"
    );
    unsafe {
        crate::gc::unpin_object(header_from_user_ptr(user_ptr));
    }
}

// Regression (2026-07 GC audit, old→malloc hole): the fallback minor's
// remembered-set scan used to seed only NURSERY children; a malloc-GC child
// on a dirty old page stayed unmarked and the minor malloc sweep freed it.
// Exercises both halves of the fix: the barrier recording the old→malloc
// edge and `try_mark_young_user_ptr_as_seed` accepting malloc children.
/// A malloc object is a child that owes a record too: the old parent is listed
/// and the young collection leaves the malloc object tracked.
#[test]
fn test_remembered_set_scan_marks_malloc_child_of_old_parent() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();
    let malloc_child = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(malloc_child);
    }
    let (old_arr, elements) = unsafe { alloc_old_test_array(1) };
    unsafe {
        *elements = ptr_bits(malloc_child as usize);
    }
    assert_parent_not_remembered(old_arr as usize, "raw write");
    js_write_barrier_slot(
        ptr_bits(old_arr as usize),
        elements as u64,
        ptr_bits(malloc_child as usize),
    );
    assert!(
        parent_remembered(old_arr as usize),
        "an old-to-malloc store lists its parent"
    );
    let _ = gc_collect_minor();
    assert!(
        malloc_user_ptr_tracked(malloc_child),
        "the young collection dropped the malloc child of a listed old parent"
    );
}
