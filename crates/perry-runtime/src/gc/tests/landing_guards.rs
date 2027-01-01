//! Guards of the page heap (non-moving, young collections, the full marker) that
//! no other file holds: the heap generation, young names behind old holders, the C
//! entry of a host safepoint, and what makes memory outside the small pages collect.
use super::super::heap_generation::heap_generation;
use super::super::*;
use super::support::*;
use crate::pheap::cmark;

fn guards() -> impl Sized {
    let guard = CopyingNurseryTestGuard::new(2);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    (scan, triggers, guard)
}

fn alive(user: usize) -> bool {
    crate::pheap::is_cell_start(user - GC_HEADER_SIZE)
}

/// Drop a young string and birth strings until one takes its address.
/// `collect` runs in between. The generation each of the two was born in.
fn generations_at_one_address(collect: impl FnOnce()) -> (u64, u64) {
    let mut first: Vec<usize> = (0..4000).map(|_| young_leaf()).collect();
    first.sort_unstable();
    let before = heap_generation();
    collect();
    for _ in 0..200_000 {
        if first.binary_search(&young_leaf()).is_ok() {
            return (before, heap_generation());
        }
    }
    panic!("premise: no address was used again");
}

/// `regex::perex_position_hint` finds a string by its address, its two lengths and
/// the heap generation. A string at the address of a dead one of the same lengths
/// must not find the dead one's position, whichever collection freed the cell.
/// Red control: no `HeapChange::begin` around the sweep step (`gc::cycle`).
#[test]
fn an_address_used_again_after_a_young_collection_is_of_another_generation() {
    let _guards = guards();
    let (before, after) = generations_at_one_address(|| {
        let _ = gc_collect_minor();
    });
    assert!(after > before, "generation {before} -> {after}");
}

#[test]
fn an_address_used_again_after_a_full_is_of_another_generation() {
    let _guards = guards();
    let (before, after) = generations_at_one_address(full_collection_precise);
    assert!(after > before, "generation {before} -> {after}");
}

/// The end of a marking cycle leaves the sweep to the births after it. A cell freed
/// by one of those steps died in the end, so the end's generation covers it.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn an_old_address_freed_by_a_late_sweep_step_is_of_another_generation() {
    let _guards = guards();
    js_shadow_slot_set(0, ptr_bits(unsafe { alloc_old_test_object(1).0 } as usize));
    let dead: Vec<usize> = (0..4000)
        .map(|_| unsafe { alloc_old_test_object(1).0 } as usize)
        .collect();
    let before = heap_generation();
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    cmark::run_to_end(0);
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::OldGenBytes,
        steps_before: Some(GcStepSnapshot::current()),
    });
    assert!(crate::pheap::sweep::pending(), "premise: a late sweep");
    let ended = heap_generation();
    pheap_cycle::finish_pending_sweep();
    assert!(
        dead.iter().any(|&user| !alive(user)),
        "premise: cells were freed"
    );
    assert!(ended > before, "generation {before} -> {ended}");
    cmark::configure(false, 0, 0);
}

/// The Rust heap is no root: the same words in a `RootedValues` are kept
/// (`rooted_container_values`), in a `Vec` they are not.
#[test]
fn a_plain_vec_of_values_is_no_root() {
    let _guards = guards();
    let rooted = young_leaf();
    js_shadow_slot_set(0, string_bits(rooted));
    let values: Vec<u64> = (0..8).map(|_| string_bits(young_leaf())).collect();
    let _ = gc_collect_minor();
    assert!(alive(rooted), "the rooted witness");
    for word in std::hint::black_box(&values) {
        assert!(
            !alive((word & POINTER_MASK) as usize),
            "a Vec kept {word:#x}"
        );
    }
}

/// An old object, its shape and its keys array are old; new properties with names born
/// young are added. Are the names alive after a young collection, found by name?
/// Red control: `PHEAP_SABOTAGE=remembered` drops the old parents of young names.
#[test]
fn young_names_added_to_an_old_object_are_kept() {
    let _guards = guards();
    let name = |i: usize| format!("a property name born young, number {i:04}");
    let string = |text: &str| crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    let object = || (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::ObjectHeader;
    js_shadow_slot_set(0, ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    for i in 0..60 {
        crate::object::js_object_set_field_by_name(object(), string(&name(i)), i as f64);
        if i % 20 == 9 {
            // Object, shape and keys grow old; the names after this are young.
            for _ in 0..4 {
                let _ = gc_collect_minor();
            }
            assert_eq!(
                cell_generation(object() as usize),
                Some(crate::pheap::Gen::Old)
            );
        }
        if i % 20 == 15 {
            let _ = gc_collect_minor();
            // What a freed name leaves is used again.
            for _ in 0..4000 {
                let _ = young_leaf();
            }
        }
    }
    let keys = crate::object::js_object_keys(object());
    assert_eq!(unsafe { (*keys).length }, 60);
    for i in 0..60 {
        let value = crate::object::js_object_get_field_by_name(object(), string(&name(i)));
        assert_eq!(f64::from_bits(value.bits()), i as f64, "property {i}");
        unsafe {
            let word = *(crate::array::array_elements_ptr(keys) as *const u64).add(i);
            assert_string_bytes((word & POINTER_MASK) as *const _, name(i).as_bytes());
        }
    }
}

/// Push until the array moves. The new head.
unsafe fn grow(array: *mut crate::array::ArrayHeader) -> *mut crate::array::ArrayHeader {
    for i in 0..100_000 {
        let head = crate::array::js_array_push_f64(array, i as f64);
        if head != array {
            let old = &*((array as usize - GC_HEADER_SIZE) as *const GcHeader);
            assert_ne!(
                old.gc_flags & GC_FLAG_FORWARDED,
                0,
                "premise: a growth stub"
            );
            return head;
        }
    }
    panic!("premise: the array never moved");
}

/// An old object names an array by its first head. The array grew, so that head is a
/// growth stub and only the stub's word names the head with the elements. The head is
/// younger than the stub, so the stub is old while the head is young.
/// Red control: `PHEAP_SABOTAGE=remembered`.
#[test]
fn an_old_growth_stub_keeps_its_young_head() {
    let _guards = guards();
    unsafe {
        let (holder, _) = alloc_old_test_object(1);
        js_shadow_slot_set(0, ptr_bits(holder as usize));
        let first = crate::array::js_array_alloc(4);
        let word = crate::JSValue::from_bits(ptr_bits(first as usize));
        crate::object::js_object_set_field(holder, 0, word);
        let _ = gc_collect_minor();
        let head = grow(first);
        let length = (*head).length;
        let mut old_names_young = false;
        for _ in 0..6 {
            let _ = gc_collect_minor();
            assert!(alive(head as usize), "the head only the stub names");
            assert_eq!((*head).length, length);
            old_names_young |= cell_generation(first as usize) == Some(crate::pheap::Gen::Old)
                && cell_generation(head as usize) != Some(crate::pheap::Gen::Old);
        }
        assert!(old_names_young, "premise: an old stub named a young head");
        assert_eq!(crate::array::js_array_push_f64(first, 0.5), head);
    }
}

/// The C entry answers what the runtime's own safepoint answers, in the caller's
/// record when there is one, and never collects itself.
#[test]
fn the_c_entry_of_a_host_safepoint_reports_and_arms() {
    let _guards = guards();
    let _pacing = policy::force_moving_gc_pacing();
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
    policy::set_safepoint_pending(false);
    assert_eq!(
        js_gc_safepoint(std::ptr::null_mut()),
        JS_GC_STEP_STATUS_IDLE
    );
    assert!(!GC_SAFEPOINT_PENDING.with(|pending| pending.get()));

    for _ in 0..6_000 {
        let _ = young_leaf();
    }
    policy::set_safepoint_pending(false);
    let _cap = policy::ScavengeNurseryCapTestGuard::due_at_bytes(1);
    let collections = gc_collection_count();
    let mut out = JsGcStepResult {
        status: u32::MAX,
        active: u32::MAX,
        completed: u32::MAX,
        ..Default::default()
    };
    let status = js_gc_safepoint(&mut out);
    assert_eq!((status, out.status), (JS_GC_STEP_STATUS_IDLE, status));
    assert_eq!((out.active, out.completed), (0, 0));
    assert_eq!(
        gc_collection_count(),
        collections,
        "a host has no precise roots"
    );
    assert!(GC_SAFEPOINT_PENDING.with(|pending| pending.get()));
}

/// 2 GB of dropped 4 MB buffers, a boundary of the event loop after each.
#[test]
fn dropped_large_buffers_trigger_collections() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _pacing = policy::force_moving_gc_pacing();
    let _scan = ConservativeScanDisabledGuard::new();
    let before = gc_collection_count();
    let (mut born, mut most) = (Vec::new(), 0);
    for _ in 0..512 {
        born.push(crate::buffer::js_buffer_alloc(4 << 20, 0) as usize);
        crate::promise::js_promise_run_microtasks_event_loop();
        born.retain(|&user| alive(user));
        most = most.max(born.len());
    }
    assert!(gc_collection_count() > before, "no collection ran");
    assert!(most <= 128, "{most} buffers of 4 MB at once");
}

/// A million dropped cells of the malloc registry.
#[test]
fn dropped_malloc_cells_trigger_collections() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _pacing = policy::force_moving_gc_pacing();
    let _scan = ConservativeScanDisabledGuard::new();
    let before = gc_collection_count();
    let mut most = 0;
    for i in 1..=1_000_000 {
        let _ = gc_malloc(64, GC_TYPE_STRING);
        if i % 1000 == 0 {
            crate::promise::js_promise_run_microtasks_event_loop();
            most = most.max(malloc_object_count());
        }
    }
    assert!(gc_collection_count() > before, "no collection ran");
    assert!(most <= 500_000, "{most} cells at once");
}
