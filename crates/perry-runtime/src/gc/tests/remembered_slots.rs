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
    producer: Option<u8>,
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
            && word != ptr_bits(child)
            && string_bytes((word & POINTER_MASK) as usize) == expected;
        (kept, crate::arena::remembered_slot_is_set(fields as usize))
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
fn sabotaged_barrier_bit_loses_the_young_child() {
    let (kept, _) = old_slot_after_minors(Some(sabotage::BARRIER), 1, None);
    assert!(
        !kept,
        "without its bit the old slot must keep the stale from-space word"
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

/// Did the minor rewrite `slot` from the young `old_word` to a copy with the
/// same bytes? (A missed slot keeps the stale from-space word.)
fn rewritten_to_copy(slot: *mut u64, old_word: u64, expected: &[u8]) -> bool {
    let word = unsafe { *slot };
    word != old_word && string_bytes((word & POINTER_MASK) as usize) == expected
}

/// (b) An old array element: the same bit rule as an object field.
fn old_array_element_after_minor(producer: Option<u8>) -> (bool, bool) {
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
        let recorded = crate::arena::remembered_slot_is_set(slot as usize);
        let _ = gc_collect_minor();
        (
            rewritten_to_copy(slot, string_bits(child), &expected),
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

#[test]
fn sabotaged_barrier_bit_loses_the_old_array_element() {
    let (kept, recorded) = old_array_element_after_minor(Some(sabotage::BARRIER));
    assert!(
        !recorded && !kept,
        "without its bit the element keeps the stale word"
    );
}

/// (b) The array push's entry (`js_write_barrier_slot_array_element`): the element
/// store records the same bit as the validated-parent entry, and an old child
/// records none.
fn array_entry_element_after_minor(producer: Option<u8>, old_child: bool) -> (bool, bool) {
    isolated_minor_fixture(move || unsafe {
        let _verify_off = producer.map(|_| crate::gc::verify::PostCollectionVerifyOff::new());
        let (arr, elements) = alloc_old_test_array(4);
        let slot = elements.add(3);
        if old_child {
            let (other, _) = alloc_old_test_array(1);
            *slot = ptr_bits(other as usize);
            js_write_barrier_slot_array_element(arr as u64, slot as u64, ptr_bits(other as usize));
            return (false, crate::arena::remembered_slot_is_set(slot as usize));
        }
        let child = young_leaf();
        let expected = string_bytes(child);
        *slot = string_bits(child);
        {
            let _sabotage = producer.map(sabotage::Guard::arm);
            js_write_barrier_slot_array_element(arr as u64, slot as u64, string_bits(child));
        }
        let recorded = crate::arena::remembered_slot_is_set(slot as usize);
        let _ = gc_collect_minor();
        (
            rewritten_to_copy(slot, string_bits(child), &expected),
            recorded,
        )
    })
    .expect("array entry fixture must not panic")
}

#[test]
fn the_array_push_entry_records_a_young_element_and_the_minor_keeps_it() {
    let (kept, recorded) = array_entry_element_after_minor(None, false);
    assert!(recorded, "the array entry must record the element slot");
    assert!(kept, "the recorded element must be rewritten to the copy");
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
        "without its bit the element keeps the stale word"
    );
}

/// The cohort probe's page set (`note_minor_remembered_parents`) is walked
/// per remembered word: it names exactly the pages of the recorded slots,
/// with one visit per word that has a bit, not one per slot.
#[test]
fn the_recorded_word_walk_names_the_pages_of_the_recorded_slots() {
    isolated_minor_fixture(|| unsafe {
        let (arr, elements) = alloc_old_test_array(1200);
        let children: Vec<usize> = (0..4).map(|_| young_leaf()).collect();
        // Three adjacent slots (at most two remembered words), one pages away.
        for (i, &idx) in [0usize, 1, 2, 1100].iter().enumerate() {
            let slot = elements.add(idx);
            *slot = string_bits(children[i]);
            js_write_barrier_slot_array_element(arr as u64, slot as u64, string_bits(children[i]));
        }
        let mut by_slot = std::collections::BTreeSet::new();
        let mut slots = 0usize;
        crate::gc::barrier::for_each_remembered_slot(|slot| {
            slots += 1;
            by_slot.insert(crate::arena::generation_page_for_addr(slot as usize));
        });
        let mut by_word = std::collections::BTreeSet::new();
        let mut words = 0usize;
        crate::gc::barrier::for_each_remembered_word(|addr| {
            words += 1;
            by_word.insert(crate::arena::generation_page_for_addr(addr));
        });
        assert_eq!(slots, 4, "all four element stores record a bit");
        assert!(
            words < slots,
            "the walk visits words, not slots ({words} words)"
        );
        assert_eq!(by_word, by_slot, "the same pages either way");
        assert!(by_slot.len() >= 2, "the far element is on another page");
    })
    .expect("word walk fixture must not panic");
}

/// (b) A bulk copy (memmove) of young values into an old array, settled by
/// the range replay: every element is tested and each young one gets a bit.
fn bulk_copy_into_old_array(producer: Option<u8>) -> (usize, usize) {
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
        let recorded = (0..N)
            .filter(|&i| crate::arena::remembered_slot_is_set(elements.add(i) as usize))
            .count();
        let _ = gc_collect_minor();
        let kept = expected
            .iter()
            .filter(|(i, old, bytes)| rewritten_to_copy(elements.add(*i), *old, bytes))
            .count();
        (kept, recorded)
    })
    .expect("bulk copy fixture must not panic")
}

#[test]
fn a_bulk_copy_of_young_values_into_an_old_array_records_each_young_element() {
    let (kept, recorded) = bulk_copy_into_old_array(None);
    assert_eq!(
        recorded, 4,
        "one bit per young element, none for the numbers"
    );
    assert_eq!(kept, 4);
}

#[test]
fn sabotaged_range_replay_loses_the_bulk_copied_children() {
    let (kept, recorded) = bulk_copy_into_old_array(Some(sabotage::REPLAY));
    assert_eq!((kept, recorded), (0, 0));
}

/// (b) The layout rebuild that ends a bulk element write, on an old sparse
/// array (`length > capacity`): it derives no layout, and still records each
/// young element of the dense prefix.
fn rebuild_of_an_old_sparse_array(exact: bool, producer: Option<u8>) -> (usize, usize) {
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
        let recorded = (0..N)
            .filter(|&i| crate::arena::remembered_slot_is_set(elements.add(i) as usize))
            .count();
        let _ = gc_collect_minor();
        let kept = expected
            .iter()
            .enumerate()
            .filter(|(i, (old, bytes))| rewritten_to_copy(elements.add(*i), *old, bytes))
            .count();
        (kept, recorded)
    })
    .expect("sparse rebuild fixture must not panic")
}

#[test]
fn a_bulk_write_into_an_old_sparse_array_records_each_young_element() {
    assert_eq!(rebuild_of_an_old_sparse_array(false, None), (8, 8));
    assert_eq!(rebuild_of_an_old_sparse_array(true, None), (8, 8));
}

#[test]
fn sabotaged_range_replay_loses_the_sparse_arrays_children() {
    let lost = rebuild_of_an_old_sparse_array(false, Some(sabotage::REPLAY));
    assert_eq!(lost, (0, 0));
}

/// (b) Array growth copies the old store verbatim into a new old store; the
/// recorded slots move with the bytes (`remembered_range_copy`). The source
/// then stops naming the child, as the grown-from store does.
fn growth_moves_recorded_slots(producer: Option<u8>) -> (bool, bool) {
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
            assert!(crate::gc::relocate_copied_old_object_remembered_slots(
                dst as usize,
                src as usize,
                dst as usize,
                bytes,
            ));
        }
        *src_elements.add(1) = 0f64.to_bits();
        let slot = dst_elements.add(1);
        let recorded = crate::arena::remembered_slot_is_set(slot as usize);
        let _ = gc_collect_minor();
        (
            rewritten_to_copy(slot, string_bits(child), &expected),
            recorded,
        )
    })
    .expect("growth fixture must not panic")
}

#[test]
fn array_growth_moves_the_recorded_slots_with_the_bytes() {
    let (kept, recorded) = growth_moves_recorded_slots(None);
    assert!(recorded && kept);
}

#[test]
fn sabotaged_bit_copy_loses_the_grown_arrays_child() {
    let (kept, recorded) = growth_moves_recorded_slots(Some(sabotage::COPY));
    assert!(!recorded && !kept);
}

/// (b) An in-place move inside one old array (unshift, splice): the bits move
/// with the elements.
fn in_place_move_moves_recorded_slots(producer: Option<u8>) -> (bool, bool) {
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
        (
            rewritten_to_copy(slot, string_bits(child), &expected),
            recorded,
        )
    })
    .expect("in-place move fixture must not panic")
}

#[test]
fn an_in_place_element_move_moves_the_recorded_slot() {
    let (kept, recorded) = in_place_move_moves_recorded_slots(None);
    assert!(recorded && kept);
}

#[test]
fn sabotaged_bit_move_loses_the_moved_child() {
    let (kept, recorded) = in_place_move_moves_recorded_slots(Some(sabotage::COPY));
    assert!(!recorded && !kept);
}

/// (b) A young parent promoted by the minor while its child stays young: the
/// collector records the promoted copy's slot, and the next minor keeps the
/// child through that bit. Sabotaged, the bit is missing: the debug post-drain
/// probe (`assert_covered_by`) refuses the minor.
fn promoted_parent_keeps_its_young_child(
    producer: Option<u8>,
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
            if crate::arena::pointer_in_old_gen((js_shadow_slot_get(0) & POINTER_MASK) as usize) {
                promoted = true;
                break;
            }
        }
        assert!(promoted, "fixture: the parent must tenure");
        let slot = field_of();
        let word = *slot;
        assert!(
            crate::arena::pointer_in_nursery((word & POINTER_MASK) as usize),
            "fixture: the child stored before the promoting minor is still young"
        );
        let expected = string_bytes((word & POINTER_MASK) as usize);
        let recorded = crate::arena::remembered_slot_is_set(slot as usize);
        let _ = gc_collect_minor();
        (rewritten_to_copy(slot, word, &expected), recorded)
    })
}

#[test]
fn a_promoted_parent_records_its_young_childs_slot() {
    let (kept, recorded) = promoted_parent_keeps_its_young_child(None).expect("no panic");
    assert!(recorded && kept);
}

#[test]
fn sabotaged_collector_bit_is_refused_by_the_post_drain_probe() {
    crate::test_support::expect_child_panic(
        "unremembered that the full post-drain walk would remember",
        || promoted_parent_keeps_its_young_child(Some(sabotage::PROMOTE)),
    );
}

/// An old parent holding a recorded young child dies: the sweep retires it
/// (`retire_dead_old_arena_header`, the one place a dead old arena object
/// becomes a hole, called by both the per-object sweep and the batched full
/// sweep `PendingOldUnregister::defer`). Returns whether its slot is still
/// recorded afterwards, then runs a minor. A bit left on the hole names a word
/// nothing rewrites any more: once the child is freed, a later minor follows
/// it into reused nursery memory (gcstress `atoms` -> `bursts`).
fn retired_old_parent_slot(producer: Option<u8>) -> std::thread::Result<bool> {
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

#[test]
fn a_dead_old_parent_takes_its_bits_with_it() {
    let recorded = retired_old_parent_slot(None).expect("no panic");
    assert!(
        !recorded,
        "the dead parent's hole must carry no remembered bit"
    );
}

#[test]
fn sabotaged_death_clear_is_refused_by_the_post_collection_verifier() {
    crate::test_support::expect_child_panic("remembered-bit verifier failed", || {
        retired_old_parent_slot(Some(sabotage::DEATH))
    });
}

/// (e) Slot level: a WeakRef referent and a finalization record's target and
/// unregister token never take a strong bit; a strong field of the same
/// parent does.
fn weak_slot_bits(class_id: u32, fields_n: u32) -> Vec<(usize, bool)> {
    isolated_minor_fixture(move || unsafe {
        let (obj, fields) = alloc_old_test_object(fields_n);
        (*obj).class_id = class_id;
        (0..fields_n as usize)
            .map(|i| {
                let child = young_leaf();
                *fields.add(i) = string_bits(child);
                js_write_barrier_slot(
                    ptr_bits(obj as usize),
                    fields.add(i) as u64,
                    string_bits(child),
                );
                (
                    i,
                    crate::arena::remembered_slot_is_set(fields.add(i) as usize),
                )
            })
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

/// GCB1M: the remembered bitmap exists only for old blocks. A nursery block's
/// metadata is the two header words and its object starts, nothing more
/// (before GCB1M every block carried `[W | starts | remembered | summary]`,
/// twice the bytes, zeroed and resident).
#[test]
fn nursery_blocks_own_no_remembered_bitmap_and_old_blocks_do() {
    std::thread::spawn(|| {
        let _guard = CopyingNurseryTestGuard::new(2);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;
        let (old, _) = unsafe { alloc_old_test_object(1) };
        let (young, _) = unsafe { alloc_nursery_test_object(1) };
        assert!(crate::arena::pointer_in_old_gen(old as usize));
        assert!(crate::arena::pointer_in_nursery(young as usize));
        let nursery = crate::arena::ARENA.with(|c| arena_meta(unsafe { &*c.get() }));
        assert!(!nursery.is_empty(), "fixture: Eden has a block");
        for (owns, bytes, words) in nursery {
            assert!(!owns, "a nursery block owns no remembered bitmap");
            assert_eq!(
                bytes,
                (2 + words) * 8,
                "nursery metadata = [W | rs | starts]"
            );
        }
        let old_blocks = crate::arena::OLD_ARENA.with(|c| arena_meta(unsafe { &*c.get() }));
        assert!(!old_blocks.is_empty(), "fixture: the old arena has a block");
        assert!(
            old_blocks.iter().all(|&(owns, _, _)| owns),
            "every old block owns its bitmap"
        );
    })
    .join()
    .expect("remembered-bitmap ownership test thread must not panic");
}

/// The bitmap of an old block is demand-zero: becoming old makes none of it
/// resident, and one recorded slot makes resident only the page of its bit
/// and the summary page.
#[cfg(target_os = "linux")]
#[test]
fn an_old_blocks_remembered_bitmap_is_resident_only_where_bits_were_set() {
    std::thread::spawn(|| {
        let _guard = CopyingNurseryTestGuard::new(2);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;
        let (parent, fields) = unsafe { alloc_old_test_object(1) };
        let bits =
            crate::arena::remembered_bits_for_old(fields as usize).expect("old block bitmap");
        let resident = |bits: crate::arena::RememberedBits| {
            let bytes = ((bits.words() + bits.words().div_ceil(64)) * 8).next_multiple_of(4096);
            let mut vec = vec![0u8; bytes / 4096];
            let rc = unsafe { libc::mincore(bits.rs().cast(), bytes, vec.as_mut_ptr()) };
            assert_eq!(rc, 0, "mincore on the remembered mapping");
            vec.iter().filter(|&&v| v & 1 != 0).count()
        };
        // Other fixtures of this thread may share the block; count what this
        // record adds.
        let before = resident(bits);
        // mincore also counts a page that was only read (the shared zero
        // page): a summary walk may have read the summary page, no more.
        if unsafe { bits.count() } == 0 {
            assert!(
                before <= 1,
                "an old block with no recorded slot maps at most its summary page ({before})"
            );
        }
        let child = young_leaf();
        unsafe { *fields = ptr_bits(child) };
        js_write_barrier_slot(ptr_bits(parent as usize), fields as u64, ptr_bits(child));
        assert!(crate::arena::remembered_slot_is_set(fields as usize));
        let after = resident(bits);
        assert!(
            after <= before + 2,
            "one bit touches at most its page and the summary page"
        );
        assert!(after >= 1);
        if bits.words() >= 8 * 512 {
            assert!(
                after < (bits.words() * 8).div_ceil(4096),
                "the bitmap is not resident whole"
            );
        }
    })
    .join()
    .expect("remembered-bitmap residency test thread must not panic");
}

/// The arena walk names blocks in the order they were opened, and the system
/// may map a later block below an earlier one.
#[test]
fn the_verifier_finds_an_owner_in_blocks_walked_in_any_address_order() {
    let walked = vec![
        (0x9000, 0x40),
        (0x9040, 0x20),
        (0x5000, 0x2020),
        (0x7000, 0x18),
    ];
    let extents = crate::gc::verify::LiveExtents::new(walked);
    assert_eq!(extents.enclosing(0x5228), Some(0x5000));
    assert_eq!(extents.enclosing(0x7010), Some(0x7000));
    assert_eq!(extents.enclosing(0x9058), Some(0x9040));
    for outside in [0x4ff8, 0x7020, 0x7018, 0x9060] {
        assert_eq!(extents.enclosing(outside), None, "{outside:#x}");
    }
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
