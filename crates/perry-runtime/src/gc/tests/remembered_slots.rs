//! The slot remembered set (`arena::remembered_slots`): a store of a young
//! child into an old in-body slot records one bit, the minor keeps the child
//! and the bit only while the word names a young child, and the producers'
//! sabotaged twins lose the child.

use super::super::*;
use super::support::*;
use crate::arena::sabotage;

fn string_bytes(addr: usize) -> Vec<u8> {
    unsafe {
        let s = addr as *const crate::StringHeader;
        std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize).to_vec()
    }
}

/// Store a young string into slot 0 of an old object through the slot barrier
/// (with `producer` sabotaged when given), run `minors` minors, and report the
/// word left in the slot and whether it still names the same string bytes.
fn old_slot_after_minors(
    producer: Option<u16>,
    minors: usize,
    overwrite: Option<u64>,
) -> (bool, bool) {
    std::thread::spawn(move || {
        let _guard = CopyingNurseryTestGuard::new(2);
        // A sabotage loses the edge on purpose: its loss is the subject.
        let _verify_off = producer.map(|_| crate::gc::verify::PostCollectionVerifyOff::new());
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;
        let (parent, fields) = unsafe { alloc_old_test_object(1) };
        let child = young_leaf();
        let expected = string_bytes(child);
        unsafe { *fields = ptr_bits(child) };
        {
            let _sabotage = producer.map(sabotage::Guard::arm);
            js_write_barrier_slot(ptr_bits(parent as usize), fields as u64, ptr_bits(child));
        }
        if let Some(value) = overwrite {
            unsafe { *fields = value };
        }
        for _ in 0..minors {
            let _ = gc_collect_minor();
        }
        let word = unsafe { *fields };
        let kept = overwrite.is_none()
            && word == ptr_bits(child)
            && collection_reached(child)
            && string_bytes(child) == expected;
        (kept, parent_remembered(parent as usize))
    })
    .join()
    .expect("remembered-slot test thread must not panic")
}

#[test]
fn a_young_child_in_an_old_slot_survives_the_minor_through_its_bit() {
    let (kept, recorded) = old_slot_after_minors(None, 1, None);
    assert!(
        kept,
        "the young child must be evacuated and the old slot rewritten"
    );
    assert!(
        recorded,
        "the child is still young after one minor: the bit stays"
    );
}

#[test]
fn a_tenured_target_drops_the_bit() {
    let (kept, recorded) = old_slot_after_minors(None, 3, None);
    assert!(kept);
    assert!(
        !recorded,
        "the child tenured: the slot names an old object, the bit goes"
    );
}

#[test]
fn an_overwritten_slot_drops_the_bit_at_the_next_minor() {
    let (_, recorded) = old_slot_after_minors(None, 1, Some(42f64.to_bits()));
    assert!(
        !recorded,
        "a number over a recorded slot must lose its bit at the next minor"
    );
}

#[test]
fn weak_and_hook_slots_never_take_a_bit() {
    let _guard = GcTestIsolationGuard::new();
    unsafe {
        for obj_type in [GC_TYPE_WEAK_STORAGE, GC_TYPE_MAP, GC_TYPE_SET] {
            let user = crate::arena::arena_alloc_gc_old_born_tenured(64, 8, obj_type) as usize;
            let header = (user - GC_HEADER_SIZE) as *mut GcHeader;
            assert!(
                !crate::gc::barrier::slot_takes_remembered_bit(header, user + 8),
                "type {obj_type} keeps the owner form"
            );
        }
    }
}

/// Run `body` on a fresh thread with an isolated copying nursery; a panic
/// (the debug post-drain probe firing on a sabotaged producer) is returned.
fn isolated_minor_fixture<T: Send + 'static>(
    body: impl FnOnce() -> T + Send + 'static,
) -> std::thread::Result<T> {
    std::thread::spawn(move || {
        let _guard = CopyingNurseryTestGuard::new(2);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;
        body()
    })
    .join()
}

/// Did the minor keep the young string `word` that `slot` names? The cell is
/// not moved: the slot holds the same word, a collection reached the cell and
/// its bytes are intact. (A missed child is freed.)
fn kept_by_minor(slot: *mut u64, word: u64, expected: &[u8]) -> bool {
    let child = (word & POINTER_MASK) as usize;
    let now = unsafe { *slot };
    now == word && collection_reached(child) && string_bytes(child) == expected
}

/// (b) An old array element: the same bit rule as an object field.
fn old_array_element_after_minor(producer: Option<u16>) -> (bool, bool) {
    isolated_minor_fixture(move || unsafe {
        // A sabotage loses the edge on purpose: its loss is the subject.
        let _verify_off = producer.map(|_| crate::gc::verify::PostCollectionVerifyOff::new());
        let (arr, elements) = alloc_old_test_array(4);
        let slot = elements.add(2);
        let child = young_leaf();
        let expected = string_bytes(child);
        *slot = string_bits(child);
        {
            let _sabotage = producer.map(sabotage::Guard::arm);
            js_write_barrier_slot(ptr_bits(arr as usize), slot as u64, string_bits(child));
        }
        let recorded = parent_remembered(arr as usize);
        let _ = gc_collect_minor();
        (
            *slot == string_bits(child)
                && collection_reached(child)
                && string_bytes(child) == expected,
            recorded,
        )
    })
    .expect("old array element fixture must not panic")
}

#[test]
fn a_young_child_in_an_old_array_element_survives_through_its_bit() {
    let (kept, recorded) = old_array_element_after_minor(None);
    assert!(recorded, "the element store must record its slot");
    assert!(kept, "the recorded element must be rewritten to the copy");
}

/// (b) The array push's entry (`js_write_barrier_slot_array_element`): the element
/// store records the same bit as the validated-parent entry, and an old child
/// records none.
fn array_entry_element_after_minor(producer: Option<u16>, old_child: bool) -> (bool, bool) {
    isolated_minor_fixture(move || unsafe {
        let _verify_off = producer.map(|_| crate::gc::verify::PostCollectionVerifyOff::new());
        let (arr, elements) = alloc_old_test_array(4);
        let slot = elements.add(3);
        if old_child {
            let (other, _) = alloc_old_test_array(1);
            *slot = ptr_bits(other as usize);
            js_write_barrier_slot_array_element(arr as u64, slot as u64, ptr_bits(other as usize));
            return (false, parent_remembered(arr as usize));
        }
        let child = young_leaf();
        let expected = string_bytes(child);
        *slot = string_bits(child);
        {
            let _sabotage = producer.map(sabotage::Guard::arm);
            js_write_barrier_slot_array_element(arr as u64, slot as u64, string_bits(child));
        }
        let recorded = parent_remembered(arr as usize);
        let _ = gc_collect_minor();
        (kept_by_minor(slot, string_bits(child), &expected), recorded)
    })
    .expect("array entry fixture must not panic")
}

#[test]
fn the_array_push_entry_records_a_young_element_and_the_minor_keeps_it() {
    let (kept, recorded) = array_entry_element_after_minor(None, false);
    assert!(recorded, "the array entry must remember the array");
    assert!(
        kept,
        "the young collection must keep the element of the remembered array"
    );
}

#[test]
fn the_array_push_entry_records_nothing_for_an_old_child() {
    let (_, recorded) = array_entry_element_after_minor(None, true);
    assert!(!recorded, "an old child owes the minor nothing");
}

#[test]
fn sabotaged_array_push_entry_loses_the_element() {
    let (kept, recorded) = array_entry_element_after_minor(Some(sabotage::BARRIER), false);
    assert!(
        !recorded && !kept,
        "without the record the young collection frees the element"
    );
}

/// (b) A bulk copy (memmove) of young values into an old array, settled by
/// the range replay: every element is tested and each young one gets a bit.
fn bulk_copy_into_old_array(producer: Option<u16>) -> (usize, bool) {
    isolated_minor_fixture(move || unsafe {
        // A sabotage loses the edge on purpose: its loss is the subject.
        let _verify_off = producer.map(|_| crate::gc::verify::PostCollectionVerifyOff::new());
        const N: usize = 8;
        let (arr, elements) = alloc_old_test_array(N as u32);
        let mut words = [0u64; N];
        let mut expected = Vec::new();
        for (i, word) in words.iter_mut().enumerate() {
            if i % 2 == 0 {
                let child = young_leaf();
                expected.push((i, string_bits(child), string_bytes(child)));
                *word = string_bits(child);
            } else {
                *word = (i as f64).to_bits();
            }
        }
        std::ptr::copy_nonoverlapping(words.as_ptr(), elements, N);
        {
            let _sabotage = producer.map(sabotage::Guard::arm);
            crate::gc::replay_old_parent_slot_range_barriers(arr as usize, elements, N);
        }
        let recorded = parent_remembered(arr as usize);
        let _ = gc_collect_minor();
        let kept = expected
            .iter()
            .filter(|(i, old, bytes)| kept_by_minor(elements.add(*i), *old, bytes))
            .count();
        (kept, recorded)
    })
    .expect("bulk copy fixture must not panic")
}

#[test]
fn a_bulk_copy_of_young_values_into_an_old_array_records_each_young_element() {
    let (kept, recorded) = bulk_copy_into_old_array(None);
    assert!(recorded, "the range replay must remember the array");
    assert_eq!(kept, 4, "every young element is kept");
}

#[test]
fn sabotaged_range_replay_loses_the_bulk_copied_children() {
    let (kept, recorded) = bulk_copy_into_old_array(Some(sabotage::REPLAY));
    assert_eq!((kept, recorded), (0, false));
}

/// (b) The layout rebuild that ends a bulk element write, on an old sparse
/// array (`length > capacity`): it derives no layout, and still records each
/// young element of the dense prefix.
fn rebuild_of_an_old_sparse_array(exact: bool, producer: Option<u16>) -> (usize, bool) {
    isolated_minor_fixture(move || unsafe {
        // A sabotage loses the edge on purpose: its loss is the subject.
        let _verify_off = producer.map(|_| crate::gc::verify::PostCollectionVerifyOff::new());
        const N: usize = 8;
        let (arr, elements) = alloc_old_test_array(N as u32);
        let arr = arr as *mut crate::array::ArrayHeader;
        (*arr).length = 5_000_000;
        let mut expected = Vec::new();
        for i in 0..N {
            let child = young_leaf();
            expected.push((string_bits(child), string_bytes(child)));
            *elements.add(i) = string_bits(child);
        }
        {
            let _sabotage = producer.map(sabotage::Guard::arm);
            if exact {
                crate::array::rebuild_array_layout_exact(arr);
            } else {
                crate::array::rebuild_array_layout(arr);
            }
        }
        let recorded = parent_remembered(arr as usize);
        let _ = gc_collect_minor();
        let kept = expected
            .iter()
            .enumerate()
            .filter(|(i, (old, bytes))| kept_by_minor(elements.add(*i), *old, bytes))
            .count();
        (kept, recorded)
    })
    .expect("sparse rebuild fixture must not panic")
}

#[test]
fn a_bulk_write_into_an_old_sparse_array_records_each_young_element() {
    assert_eq!(rebuild_of_an_old_sparse_array(false, None), (8, true));
    assert_eq!(rebuild_of_an_old_sparse_array(true, None), (8, true));
}

#[test]
fn sabotaged_range_replay_loses_the_sparse_arrays_children() {
    let lost = rebuild_of_an_old_sparse_array(false, Some(sabotage::REPLAY));
    assert_eq!(lost, (0, false));
}

/// (b) Array growth copies the old store verbatim into a new old store; the
/// recorded slots move with the bytes (`remembered_range_copy`). The source
/// then stops naming the child, as the grown-from store does.
fn growth_moves_recorded_slots(producer: Option<u16>) -> (bool, bool) {
    isolated_minor_fixture(move || unsafe {
        // A sabotage loses the edge on purpose: its loss is the subject.
        let _verify_off = producer.map(|_| crate::gc::verify::PostCollectionVerifyOff::new());
        let (src, src_elements) = alloc_old_test_array(4);
        let child = young_leaf();
        let expected = string_bytes(child);
        *src_elements.add(1) = string_bits(child);
        js_write_barrier_slot(
            ptr_bits(src as usize),
            src_elements.add(1) as u64,
            string_bits(child),
        );
        let (dst, dst_elements) = alloc_old_test_array(8);
        let bytes = std::mem::size_of::<crate::array::ArrayHeader>() + 4 * 8;
        std::ptr::copy_nonoverlapping(src as *const u8, dst as *mut u8, bytes);
        (*dst).length = 8;
        (*dst).capacity = 8;
        {
            let _sabotage = producer.map(sabotage::Guard::arm);
            // The page heap's record names the parent, so no slot record is
            // carried: the copy says so and the caller replays the stores of
            // the new store (`js_array_grow`).
            if !crate::gc::relocate_copied_old_object_remembered_slots(
                dst as usize,
                src as usize,
                dst as usize,
                bytes,
            ) {
                crate::gc::replay_old_parent_slot_range_barriers(dst as usize, dst_elements, 4);
            }
        }
        *src_elements.add(1) = 0f64.to_bits();
        let slot = dst_elements.add(1);
        let recorded = parent_remembered(dst as usize);
        let _ = gc_collect_minor();
        (kept_by_minor(slot, string_bits(child), &expected), recorded)
    })
    .expect("growth fixture must not panic")
}

#[test]
fn array_growth_moves_the_recorded_slots_with_the_bytes() {
    let (kept, recorded) = growth_moves_recorded_slots(None);
    assert!(recorded && kept);
}
/// (b) An in-place move inside one old array (unshift, splice): the bits move
/// with the elements.
fn in_place_move_moves_recorded_slots(producer: Option<u16>) -> (bool, bool) {
    isolated_minor_fixture(move || unsafe {
        // A sabotage loses the edge on purpose: its loss is the subject.
        let _verify_off = producer.map(|_| crate::gc::verify::PostCollectionVerifyOff::new());
        let (arr, elements) = alloc_old_test_array(4);
        let child = young_leaf();
        let expected = string_bytes(child);
        *elements = string_bits(child);
        js_write_barrier_slot(ptr_bits(arr as usize), elements as u64, string_bits(child));
        std::ptr::copy(elements, elements.add(1), 3);
        {
            let _sabotage = producer.map(sabotage::Guard::arm);
            assert!(crate::gc::relocate_moved_old_object_remembered_slots(
                arr as usize,
                elements as usize,
                elements.add(1) as usize,
                3 * 8,
            ));
        }
        *elements = 7f64.to_bits();
        let slot = elements.add(1);
        let recorded = crate::arena::remembered_slot_is_set(slot as usize);
        let _ = gc_collect_minor();
        (kept_by_minor(slot, string_bits(child), &expected), recorded)
    })
    .expect("in-place move fixture must not panic")
}

/// (b) A young parent promoted by the minor while its child stays young: the
/// collector records the promoted copy's slot, and the next minor keeps the
/// child through that bit. Sabotaged, the bit is missing: the debug post-drain
/// probe (`assert_covered_by`) refuses the minor.
fn promoted_parent_keeps_its_young_child(
    producer: Option<u16>,
) -> std::thread::Result<(bool, bool)> {
    isolated_minor_fixture(move || unsafe {
        let (parent, fields) = alloc_nursery_test_object(1);
        let offset = fields as usize - parent as usize;
        js_shadow_slot_set(0, ptr_bits(parent as usize));
        let field_of = || ((js_shadow_slot_get(0) & POINTER_MASK) as usize + offset) as *mut u64;
        let mut promoted = false;
        for _ in 0..=tenuring::GC_TENURING_SURVIVALS_MAX as usize + 1 {
            let owner = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
            let child = young_leaf();
            *field_of() = string_bits(child);
            js_write_barrier_slot(ptr_bits(owner), field_of() as u64, string_bits(child));
            {
                let _sabotage = producer.map(sabotage::Guard::arm);
                let _ = gc_collect_minor();
            }
            if matches!(
                cell_generation((js_shadow_slot_get(0) & POINTER_MASK) as usize),
                Some(crate::pheap::Gen::Old)
            ) {
                promoted = true;
                break;
            }
        }
        assert!(promoted, "fixture: the parent must tenure");
        let slot = field_of();
        let word = *slot;
        assert!(
            crate::pheap::is_young_cell((word & POINTER_MASK) as usize),
            "fixture: the child stored before the promoting minor is still young"
        );
        let expected = string_bytes((word & POINTER_MASK) as usize);
        let recorded = parent_remembered((js_shadow_slot_get(0) & POINTER_MASK) as usize);
        let _ = gc_collect_minor();
        // The child is a survivor already; the roots do not name it and the
        // parent is old, so only the promotion's record keeps it allocated.
        let child = (word & POINTER_MASK) as usize;
        let kept =
            *slot == word && cell_generation(child).is_some() && string_bytes(child) == expected;
        (kept, recorded)
    })
}

#[test]
fn a_promoted_parent_records_its_young_childs_slot() {
    let (kept, recorded) = promoted_parent_keeps_its_young_child(None).expect("no panic");
    assert!(recorded && kept);
}

/// An old parent holding a recorded young child dies: the sweep retires it
/// (`retire_dead_old_arena_header`, the one place a dead old arena object
/// becomes a hole, called by both the per-object sweep and the batched full
/// sweep `PendingOldUnregister::defer`). Returns whether its slot is still
/// recorded afterwards, then runs a minor. A bit left on the hole names a word
/// nothing rewrites any more: once the child is freed, a later minor follows
/// it into reused nursery memory (gcstress `atoms` -> `bursts`).
fn retired_old_parent_slot(producer: Option<u16>) -> std::thread::Result<bool> {
    std::thread::spawn(move || {
        let _guard = CopyingNurseryTestGuard::new(2);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;
        let (parent, fields) = unsafe { alloc_old_test_object(1) };
        let child = young_leaf();
        unsafe { *fields = ptr_bits(child) };
        js_write_barrier_slot(ptr_bits(parent as usize), fields as u64, ptr_bits(child));
        assert!(
            crate::arena::remembered_slot_is_set(fields as usize),
            "fixture: the barrier records the old slot"
        );
        let header = (parent as usize - GC_HEADER_SIZE) as *mut GcHeader;
        let recorded = {
            let _sabotage = producer.map(sabotage::Guard::arm);
            unsafe {
                crate::gc::oldgen::retire_dead_old_arena_header(header, (*header).size as usize)
            };
            crate::arena::remembered_slot_is_set(fields as usize)
        };
        // The post-collection check (here called directly: a minor could
        // tenure the child and drop the stale bit itself) refuses a bit on
        // the hole.
        crate::gc::verify::verify_remembered_set_after_collection(false);
        recorded
    })
    .join()
}

/// (e) Slot level: the young collection that scans a remembered WeakRef or
/// finalization record does not keep the referent, the target or the
/// unregister token through it; it keeps a strong field of the same parent.
/// Per slot: did the collection reach the child?
fn weak_slot_bits(class_id: u32, fields_n: u32) -> Vec<(usize, bool)> {
    isolated_minor_fixture(move || unsafe {
        let (obj, fields) = alloc_old_test_object(fields_n);
        (*obj).class_id = class_id;
        let children: Vec<usize> = (0..fields_n as usize)
            .map(|i| {
                let child = young_leaf();
                *fields.add(i) = string_bits(child);
                js_write_barrier_slot(
                    ptr_bits(obj as usize),
                    fields.add(i) as u64,
                    string_bits(child),
                );
                child
            })
            .collect();
        assert!(
            parent_remembered(obj as usize),
            "fixture: the strong field's store remembers the parent"
        );
        let _ = gc_collect_minor();
        children
            .iter()
            .enumerate()
            .map(|(i, &child)| (i, collection_reached(child)))
            .collect()
    })
    .expect("weak slot fixture must not panic")
}

#[test]
fn a_weakref_referent_never_takes_a_bit() {
    let bits = weak_slot_bits(crate::weakref::CLASS_ID_WEAKREF, 2);
    assert_eq!(bits, vec![(0, false), (1, true)]);
}

#[test]
fn a_finalization_records_target_and_token_never_take_a_bit() {
    let bits = weak_slot_bits(crate::weakref::CLASS_ID_FINALIZATION_RECORD, 3);
    assert_eq!(bits, vec![(0, false), (1, false), (2, true)]);
}

/// Every live block of `arena`: (owns a remembered bitmap, metadata bytes,
/// object-start words).
fn arena_meta(arena: &crate::arena::Arena) -> Vec<(bool, usize, usize)> {
    arena
        .blocks
        .iter()
        .filter(|block| !block.data.is_null() && block.size != 0)
        .map(|block| {
            (
                block.object_starts.has_remembered(),
                block.object_starts.bytes(),
                block.object_start_words().len(),
            )
        })
        .collect()
}

/// The forward verifier reads old page cells: a young child stored without a
/// barrier is a missing edge, the same store with one is not.
#[test]
fn the_verifier_sees_an_unrecorded_edge_of_an_old_page_cell() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _roots = ShadowAndGlobalRootResetGuard;
    let (parent, fields) = unsafe { alloc_old_test_object(1) };
    js_shadow_slot_set(0, ptr_bits(parent as usize));
    let child = ptr_bits(young_leaf());
    unsafe { *fields = child };
    let missing = || crate::gc::verify::verify_old_to_young_edges_collect().missing_edges;
    assert_eq!(missing(), 1, "the unrecorded edge must be reported");
    js_write_barrier_slot(ptr_bits(parent as usize), fields as u64, child);
    assert_eq!(missing(), 0, "the recorded edge is covered");
}

/// After a module compiled without write barriers was entered, a requested
/// young collection is a full one: the edge no barrier recorded survives.
#[test]
fn a_module_without_write_barriers_ends_young_collections() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _roots = ShadowAndGlobalRootResetGuard;
    let _scan = ConservativeScanDisabledGuard::new();
    assert!(
        crate::gc::gen_gc_enabled(),
        "fixture: young collections run"
    );
    crate::gc::barrier::js_gc_write_barriers_omitted();
    let (parent, fields) = unsafe { alloc_old_test_object(1) };
    js_shadow_slot_set(0, ptr_bits(parent as usize));
    let child = young_leaf();
    unsafe { *fields = ptr_bits(child) };
    crate::gc::gc_collect_minor();
    assert!(
        crate::pheap::is_cell_start(child as usize - GC_HEADER_SIZE),
        "the collection freed a child of a reachable old object"
    );
}

/// A listed malloc parent that dies leaves the list before the malloc sweep
/// frees it: the page pass that follows writes the header of every listed
/// parent.
#[test]
fn a_dead_malloc_parent_leaves_the_remembered_list_before_it_is_freed() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    let header = {
        let parent = crate::gc::gc_malloc(std::mem::size_of::<u64>(), GC_TYPE_STRING);
        unsafe { header_from_user_ptr(parent) }
    };
    crate::pheap::remember(header as *mut u8, header as usize);
    assert!(crate::pheap::listed_parents().contains(&(header as usize)));
    crate::gc::oldgen::sweep_malloc_objects();
    assert!(
        !crate::gc::malloc::gc_malloc_header_is_tracked(header as *const GcHeader),
        "fixture: the sweep frees the parent"
    );
    assert!(
        !crate::pheap::listed_parents().contains(&(header as usize)),
        "the list names a freed malloc object"
    );
}

/// `length = n` on an old array keeps the remembered edges of the survivors:
/// a minor after a truncation that rebuilds nothing must still evacuate them.
#[test]
fn truncated_old_array_keeps_its_young_survivors() {
    std::thread::spawn(|| {
        let _guard = CopyingNurseryTestGuard::new(2);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;
        const LEN: usize = 10;
        const KEEP: usize = 7;
        let (arr, elements) = unsafe { alloc_old_test_array(LEN as u32) };
        let expected: Vec<Vec<u8>> = (0..LEN)
            .map(|i| {
                let child = young_leaf();
                unsafe { crate::array::note_array_slot(arr, i, ptr_bits(child)) };
                string_bytes(child)
            })
            .collect();
        let before: Vec<u64> = (0..KEEP).map(|i| unsafe { *elements.add(i) }).collect();
        crate::array::js_array_set_length(arr, KEEP as f64);
        let _ = gc_collect_minor();
        for i in 0..KEEP {
            let word = unsafe { *elements.add(i) };
            assert!(
 crate::gc::kept_in_place(word, before[i]),
 "page heap: the value must name the same cell after the call, and a collection must have reached it"
);
            assert_eq!(string_bytes((word & POINTER_MASK) as usize), expected[i]);
        }
        for i in KEEP..LEN {
            assert_eq!(unsafe { *elements.add(i) }, crate::value::TAG_HOLE);
        }
        assert_eq!(crate::gc::verify_array_hole_tails(), None);
    })
    .join()
    .expect("truncation test thread must not panic")
}
