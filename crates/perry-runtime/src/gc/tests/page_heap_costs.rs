//! The page heap's cheaper paths: an object without references is not queued
//! by the mark, the store barrier and the growth replay read headers, and the
//! thread-exit walk visits finalize pages only. Each rule has a control with
//! one of its conditions dropped.

use super::super::*;
use super::support::*;
use crate::arena::sabotage;
use crate::gc::mark::leaf_object_sabotage as leaf;
use crate::object::shapes;

const OBJECTS: usize = 64;

struct Fixture {
    holder: *mut crate::array::ArrayHeader,
    objects: Vec<*mut crate::object::ObjectHeader>,
    keys: usize,
}

unsafe fn slot_of_object(obj: *mut crate::object::ObjectHeader, i: usize) -> *mut u64 {
    (obj as *mut u8)
        .add(std::mem::size_of::<crate::object::ObjectHeader>())
        .cast::<u64>()
        .add(i)
}

unsafe fn alive(user: usize) -> bool {
    crate::pheap::is_cell_start(user - GC_HEADER_SIZE)
}

unsafe fn store(parent: usize, slot: *mut u64, bits: u64) {
    *slot = bits;
    runtime_write_barrier_gc_slot(parent, slot as usize, bits);
}

/// A rooted old array of young `{a, b}` objects on one new shape. Nothing but
/// the shape names the keys array.
unsafe fn fixture(root: &mut u64, old_keys: bool) -> Fixture {
    let (holder, elements) = alloc_old_test_array(OBJECTS as u32);
    *root = ptr_bits(holder as usize);
    js_gc_register_global_root(root as *mut u64 as i64);
    let payload = std::mem::size_of::<crate::array::ArrayHeader>() + 16;
    let keys = if old_keys {
        crate::arena::arena_alloc_gc_old_born_tenured(payload, 8, GC_TYPE_ARRAY)
    } else {
        crate::arena::arena_alloc_gc(payload, 8, GC_TYPE_ARRAY)
    } as *mut crate::array::ArrayHeader;
    (*keys).length = 2;
    (*keys).capacity = 2;
    (*keys).named = std::ptr::null_mut();
    let names = crate::array::array_elements_ptr(keys) as *mut u64;
    *names = 0;
    *names.add(1) = 0;
    let shape = shapes::shape_descriptor_ensure(keys as *const crate::array::ArrayHeader, 2, 2)
        .expect("a shape id");
    let mut objects = Vec::new();
    for i in 0..OBJECTS {
        let (obj, fields) = alloc_nursery_test_object(2);
        (*obj).parent_class_id = shape.0;
        *fields = (i as f64).to_bits();
        *fields.add(1) = (i as f64 + 0.5).to_bits();
        store(holder as usize, elements.add(i), ptr_bits(obj as usize));
        objects.push(obj);
    }
    Fixture {
        holder,
        objects,
        keys: keys as usize,
    }
}

fn isolated<R: Send + 'static>(run: impl FnOnce() -> R + Send + 'static) -> R {
    std::thread::spawn(move || {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let result = run();
        leaf::set(0);
        result
    })
    .join()
    .unwrap()
}

fn full() {
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
}

fn young() {
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_young_collection(&trace);
}

/// The keys array is named by the shape alone and no old carrier roots it.
fn keys_survive(armed: u8, collect: fn()) -> bool {
    isolated(move || unsafe {
        let mut root = 0u64;
        let f = fixture(&mut root, false);
        leaf::set(armed);
        collect();
        assert!(alive(f.holder as usize));
        assert!(f.objects.iter().all(|&o| alive(o as usize)));
        let kept = alive(f.keys);
        if armed == 0 {
            assert!(
                f.objects
                    .iter()
                    .all(|&o| shapes::object_shape_record(o).is_some())
            );
        }
        kept
    })
}

#[test]
fn a_full_keeps_the_keys_of_unqueued_objects() {
    assert!(keys_survive(0, full));
}

#[test]
fn a_full_without_a_queued_carrier_loses_the_keys() {
    assert!(!keys_survive(leaf::CARRIER, full));
}

#[test]
fn a_young_keeps_young_keys_of_unqueued_objects() {
    assert!(keys_survive(0, young));
}

#[test]
fn a_young_that_ignores_the_age_of_the_keys_loses_them() {
    assert!(!keys_survive(leaf::YOUNG_KEYS, young));
}

fn a_referenced_string_survives(armed: u8, collect: fn()) -> bool {
    isolated(move || unsafe {
        let mut root = 0u64;
        let f = fixture(&mut root, true);
        let text = crate::arena::arena_alloc_gc(24, 8, GC_TYPE_STRING) as usize;
        let last = f.objects[OBJECTS - 1];
        store(last as usize, slot_of_object(last, 1), string_bits(text));
        leaf::set(armed);
        collect();
        alive(text)
    })
}

#[test]
fn an_object_with_a_reference_is_queued() {
    assert!(a_referenced_string_survives(0, full));
    assert!(a_referenced_string_survives(0, young));
}

#[test]
fn an_object_whose_slots_are_not_read_loses_its_reference() {
    assert!(!a_referenced_string_survives(leaf::SLOTS, full));
    assert!(!a_referenced_string_survives(leaf::SLOTS, young));
}

fn promoted_carriers_are_noted(armed: u8) -> bool {
    isolated(move || unsafe {
        let mut root = 0u64;
        let f = fixture(&mut root, true);
        let record = shapes::object_shape_record(f.objects[0]);
        assert!(record.is_some());
        leaf::set(armed);
        young();
        assert!(!shapes::old_generation_carrier_already_noted(record));
        // The check after a collection walks every old cell with the visitor
        // that makes this note, so it would stand in for the collector.
        let _off = crate::gc::verify::PostCollectionVerifyOff::new();
        young();
        assert!(crate::pheap::is_old(
            header_from_user_ptr(f.objects[0] as *const u8) as *mut u8
        ));
        shapes::old_generation_carrier_already_noted(record)
    })
}

#[test]
fn promoting_an_unqueued_object_notes_its_shape() {
    assert!(promoted_carriers_are_noted(0));
    assert!(!promoted_carriers_are_noted(leaf::NOTE));
}

#[test]
fn an_abandoned_full_trace_leaves_no_carried_note() {
    isolated(|| unsafe {
        let mut root = 0u64;
        let f = fixture(&mut root, true);
        let record = shapes::object_shape_record(f.objects[0]).expect("a record");
        full_trace::begin_full_trace();
        shapes::note_full_trace_carrier(Some(record));
        assert!(record.carried_in_full_trace());
        full_trace::abort_full_trace();
        assert!(!record.carried_in_full_trace());
    });
}

/// `(slot recorded, string survives the young collection)`.
fn stored_string(slots: u32, index: usize, sabotaged: bool) -> (bool, bool) {
    isolated(move || unsafe {
        let (parent, elements) = alloc_old_test_array(slots);
        let mut root = ptr_bits(parent as usize);
        js_gc_register_global_root(&mut root as *mut u64 as i64);
        let header = header_from_user_ptr(parent as *const u8) as *mut u8;
        let _off = sabotaged.then(|| sabotage::Guard::arm(sabotage::BARRIER));
        let old = crate::arena::arena_alloc_gc_old_born_tenured(24, 8, GC_TYPE_STRING) as usize;
        let slot = elements.add(index);
        store(parent as usize, slot, string_bits(old));
        assert_eq!(crate::pheap::remset_len(), 0, "an old child owes nothing");
        let text = crate::arena::arena_alloc_gc(24, 8, GC_TYPE_STRING) as usize;
        store(parent as usize, slot, string_bits(text));
        store(parent as usize, slot, string_bits(text));
        assert!(crate::pheap::remset_len() <= 1, "one entry per parent");
        let recorded = crate::pheap::reads_slot(header, slot as usize);
        young();
        (recorded, alive(text))
    })
}

#[test]
fn a_store_into_an_old_cell_records_the_parent() {
    assert_eq!(stored_string(8, 3, false), (true, true));
    assert_eq!(stored_string(4096, 3000, false), (true, true));
    assert_eq!(stored_string(8, 3, true), (false, false));
    assert_eq!(stored_string(4096, 3000, true), (false, false));
}

/// Stores into one large run: the parent is listed once, and the slots stored
/// into are due, not their neighbours.
#[test]
fn a_listed_large_parent_records_each_slot() {
    isolated(|| unsafe {
        let (parent, elements) = alloc_old_test_array(4096);
        let header = header_from_user_ptr(parent as *const u8) as *mut u8;
        let text = crate::arena::arena_alloc_gc(24, 8, GC_TYPE_STRING) as usize;
        for index in [10usize, 12, 3000] {
            store(parent as usize, elements.add(index), string_bits(text));
        }
        assert_eq!(crate::pheap::remset_len(), 1);
        let due: Vec<usize> = (0..4096)
            .filter(|&i| crate::pheap::reads_slot(header, elements.add(i) as usize))
            .collect();
        assert_eq!(due, [10, 12, 3000]);
    });
}

/// The mark loop reads the due slots of a page and not their neighbours: a
/// young cell in a slot between two of them that no store recorded is lost.
#[test]
fn a_young_collection_reads_only_the_due_slots_of_a_page() {
    isolated(|| unsafe {
        let (parent, elements) = alloc_old_test_array(4096);
        let mut root = ptr_bits(parent as usize);
        js_gc_register_global_root(&mut root as *mut u64 as i64);
        let texts = [10usize, 11, 12].map(|index| {
            let text = crate::arena::arena_alloc_gc(24, 8, GC_TYPE_STRING) as usize;
            if index == 11 {
                *elements.add(index) = string_bits(text);
            } else {
                store(parent as usize, elements.add(index), string_bits(text));
            }
            text
        });
        young();
        assert_eq!(texts.map(|text| alive(text)), [true, false, true]);
    });
}

/// Which of the young slots a replay leaves recorded.
fn replayed(slots: u32, young_at: &'static [usize], sabotaged: u16) -> Vec<bool> {
    isolated(move || unsafe {
        let (parent, elements) = alloc_old_test_array(slots);
        let header = header_from_user_ptr(parent as *const u8) as *mut u8;
        for &index in young_at {
            let text = crate::arena::arena_alloc_gc(24, 8, GC_TYPE_STRING) as usize;
            *elements.add(index) = string_bits(text);
        }
        let _off = (sabotaged != 0).then(|| sabotage::Guard::arm(sabotaged));
        crate::gc::barrier::replay_old_parent_slot_range(parent as usize, elements, slots as usize);
        young_at
            .iter()
            .map(|&index| crate::pheap::reads_slot(header, elements.add(index) as usize))
            .collect()
    })
}

#[test]
fn a_replay_records_every_slot_with_a_young_child() {
    const LARGE: &[usize] = &[0, 1, 600, 1700, 1701, 4095];
    assert_eq!(replayed(4096, LARGE, 0), vec![true; LARGE.len()]);
    assert_eq!(replayed(8, &[7], 0), vec![true]);
    let first_only = replayed(4096, LARGE, sabotage::REPLAY_FIRST);
    assert_eq!(first_only, [true, false, false, false, false, false]);
}

fn exit_work(walk: fn(&mut dyn FnMut(crate::pheap::Cell))) -> Vec<usize> {
    let mut found = Vec::new();
    walk(&mut |cell| {
        let kind = unsafe { (*(cell.header as *const GcHeader)).obj_type };
        if gc_type_owes_per_object_sweep(kind) {
            found.push(cell.header as usize);
        }
    });
    found.sort_unstable();
    found
}

#[test]
fn the_finalize_walk_meets_every_cell_with_exit_work() {
    isolated(|| {
        for i in 0..200 {
            std::hint::black_box(crate::map::js_map_alloc(4));
            std::hint::black_box(crate::set::js_set_alloc(4));
            std::hint::black_box(crate::buffer::buffer_alloc(16 + i * 40));
        }
        let all = exit_work(crate::pheap::for_each_cell);
        assert!(all.len() >= 200);
        assert_eq!(all, exit_work(crate::pheap::for_each_finalize_cell));
        crate::pheap::SKIP_FINALIZE_PAGE.set(true);
        let short = exit_work(crate::pheap::for_each_finalize_cell);
        crate::pheap::SKIP_FINALIZE_PAGE.set(false);
        assert!(short.len() < all.len());
    });
}

/// The slots of the array `parent` that the next young collection reads.
unsafe fn due_slots(parent: usize, elements: *mut u64, slots: usize) -> Vec<usize> {
    let header = header_from_user_ptr(parent as *const u8) as *mut u8;
    (0..slots)
        .filter(|&i| crate::pheap::reads_slot(header, elements.add(i) as usize))
        .collect()
}

fn young_text() -> usize {
    crate::arena::arena_alloc_gc(24, 8, GC_TYPE_STRING) as usize
}

const PRECISE: u16 = GC_LAYOUT_SIDE_MASK | GC_LAYOUT_ALL_POINTERS;

/// The due slots after the replay of a growth into an old array of 4096 slots
/// whose header says `layout`: young strings at 0, 1, 600 and 4095, and an old
/// string, a number and a hole between them.
fn grown(layout: u16, sabotaged: u16) -> Vec<usize> {
    isolated(move || unsafe {
        let (parent, elements) = alloc_old_test_array(4096);
        let old = crate::arena::arena_alloc_gc_old_born_tenured(24, 8, GC_TYPE_STRING) as usize;
        *elements.add(2) = string_bits(old);
        *elements.add(3) = 7f64.to_bits();
        *elements.add(4) = crate::value::TAG_HOLE;
        for index in [0usize, 1, 600, 4095] {
            *elements.add(index) = string_bits(young_text());
        }
        let header = header_from_user_ptr(parent as *const u8) as *mut GcHeader;
        let kept = (*header)._reserved & !(GC_LAYOUT_STATE_MASK | GC_LAYOUT_ALL_POINTERS);
        (*header)._reserved = kept | layout;
        let _off = (sabotaged != 0).then(|| sabotage::Guard::arm(sabotaged));
        crate::array::replay_array_growth_write_barriers(parent);
        due_slots(parent as usize, elements, 4096)
    })
}

/// An array that only ever held references is replayed as one range: the word
/// that only the range form obeys leaves the first child alone.
#[test]
fn growth_replays_an_array_of_references_as_one_range() {
    assert_eq!(grown(PRECISE, 0), [0, 1, 600, 4095]);
    assert_eq!(grown(PRECISE, sabotage::REPLAY_FIRST), [0]);
    assert_eq!(grown(GC_LAYOUT_UNKNOWN, 0), [0, 1, 600, 4095]);
}

/// An array whose layout says "no reference" is not read: the young strings
/// put into it behind the layout's back stay unrecorded.
#[test]
fn growth_does_not_read_a_pointer_free_array() {
    assert!(grown(GC_LAYOUT_POINTER_FREE, 0).is_empty());
}

/// Growth of a 70,000-slot array (its dirty bits are longer than one word) by
/// the record alone: `(carried, due slots of the copy)`. Slot 5 lost its young
/// child behind the barrier's back, so only the source's record names it.
fn carried(young_source: bool, sabotaged: u16) -> (bool, Vec<usize>) {
    const SLOTS: usize = 70_000;
    isolated(move || unsafe {
        let bytes = std::mem::size_of::<crate::array::ArrayHeader>() + SLOTS * 8;
        let (source, from) = if young_source {
            let source = crate::arena::arena_alloc_gc_young_owing(bytes, 8, GC_TYPE_ARRAY)
                as *mut crate::array::ArrayHeader;
            assert!(!source.is_null());
            let header = header_from_user_ptr(source as *const u8);
            assert_eq!((*header).gc_flags & GC_FLAG_TENURED, 0);
            (*source).length = SLOTS as u32;
            (*source).capacity = SLOTS as u32;
            (*source).named = std::ptr::null_mut();
            let from = crate::array::array_elements_ptr(source) as *mut u64;
            std::ptr::write_bytes(from, 0, SLOTS);
            (source, from)
        } else {
            alloc_old_test_array(SLOTS as u32)
        };
        for index in [3usize, 5, 700, 69_000] {
            store(source as usize, from.add(index), string_bits(young_text()));
        }
        *from.add(5) = 0;
        let (copy, to) = alloc_old_test_array(2 * SLOTS as u32);
        std::ptr::copy_nonoverlapping(from, to, SLOTS);
        let _off = (sabotaged != 0).then(|| sabotage::Guard::arm(sabotaged));
        let done = crate::gc::relocate_copied_old_object_remembered_slots(
            copy as usize,
            source as usize,
            copy as usize,
            bytes,
        );
        (done, due_slots(copy as usize, to, 2 * SLOTS))
    })
}

#[test]
fn growth_carries_the_record_of_an_old_large_array() {
    assert_eq!(carried(false, 0), (true, vec![3, 5, 700, 69_000]));
    assert_eq!(carried(false, sabotage::COPY), (true, vec![]));
}

/// The record of a young array is empty and proves nothing.
#[test]
fn growth_of_a_young_array_carries_nothing() {
    assert_eq!(carried(true, 0), (false, vec![]));
}

/// The strings of an old array of 1024 that is grown by the runtime, after a
/// young collection: how many are left.
fn grown_strings_survive(sabotaged: u16) -> usize {
    isolated(move || unsafe {
        let (source, from) = alloc_old_test_array(1024);
        let mut root = ptr_bits(source as usize);
        js_gc_register_global_root(&mut root as *mut u64 as i64);
        let texts: Vec<usize> = (0..1024)
            .map(|index| {
                let text = young_text();
                store(source as usize, from.add(index), string_bits(text));
                text
            })
            .collect();
        let grown = {
            let _off = (sabotaged != 0).then(|| sabotage::Guard::arm(sabotaged));
            crate::array::js_array_grow(source, 2048)
        };
        assert_ne!(grown, source);
        root = ptr_bits(grown as usize);
        std::hint::black_box(&root);
        // The outgrown array lists the same strings; without its slots the
        // copy is all that keeps them.
        let header = header_from_user_ptr(source as *const u8) as *mut u8;
        crate::pheap::remset_retain(&mut |parent| parent != header);
        let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
        young();
        texts.iter().filter(|&&text| alive(text)).count()
    })
}

#[test]
fn strings_of_a_grown_old_array_survive() {
    assert_eq!(grown_strings_survive(0), 1024);
    assert_eq!(grown_strings_survive(sabotage::COPY), 0);
}

/// Pushes through the entry compiled code calls, into an old large array:
/// `(answered by the hit test, due slots, strings left after a young
/// collection)`. Slot 12 takes an old string.
fn pushed(sabotaged: u16) -> (Vec<bool>, Vec<usize>, Vec<bool>) {
    isolated(move || unsafe {
        let (parent, elements) = alloc_old_test_array(4096);
        let mut root = ptr_bits(parent as usize);
        js_gc_register_global_root(&mut root as *mut u64 as i64);
        let _off = (sabotaged != 0).then(|| sabotage::Guard::arm(sabotaged));
        let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
        let old = crate::arena::arena_alloc_gc_old_born_tenured(24, 8, GC_TYPE_STRING) as usize;
        let push = |index: usize, text: usize| {
            let slot = elements.add(index);
            let settled =
                crate::gc::barrier::paged_store_settled(parent as usize, slot as usize, text);
            js_write_barrier_slot_array_element(parent as u64, slot as u64, string_bits(text));
            *slot = string_bits(text);
            settled.expect("a page-heap parent")
        };
        let mut settled = Vec::new();
        let texts = [10usize, 11, 12, 3000].map(|index| {
            let text = if index == 12 { old } else { young_text() };
            settled.push(push(index, text));
            text
        });
        let due = due_slots(parent as usize, elements, 4096);
        young();
        (settled, due, texts.map(|text| alive(text)).to_vec())
    })
}

/// The first young child of a slot word lists the parent and marks the page in
/// the general entry; the next one beside it is one bit; an old child owes nothing.
#[test]
fn a_push_into_an_old_large_array_records_its_slot() {
    let (settled, due, left) = pushed(0);
    assert_eq!(settled, [false, true, true, false]);
    assert_eq!(due, [10, 11, 3000]);
    assert_eq!(left, [true; 4]);
    let (_, due, left) = pushed(sabotage::BESIDE);
    assert_eq!(due, [10, 3000]);
    assert_eq!(left, [true, false, true, true]);
    let (_, due, left) = pushed(sabotage::BARRIER);
    assert!(due.is_empty());
    assert_eq!(left, [false, false, true, false]);
}

/// The hit test has nothing to do for a young parent, nor for a small old
/// one that is listed already.
#[test]
fn a_push_that_owes_nothing_is_answered_by_the_hit_test() {
    isolated(|| unsafe {
        let settled = |parent: usize, slot: *mut u64| {
            crate::gc::barrier::paged_store_settled(parent, slot as usize, young_text())
        };
        let (object, fields) = alloc_nursery_test_object(2);
        assert_eq!(settled(object as usize, fields), Some(true));
        assert_eq!(crate::pheap::remset_len(), 0);
        let (small, elements) = alloc_old_test_array(8);
        assert_eq!(settled(small as usize, elements), Some(false));
        store(small as usize, elements, string_bits(young_text()));
        assert_eq!(settled(small as usize, elements.add(3)), Some(true));
        assert_eq!(crate::pheap::remset_len(), 1);
    });
}
