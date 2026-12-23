//! R-EXACT-EDGE: the copying minor classifies a word that carries a POINTER,
//! STRING or BIGINT tag from its region and its header's ARENA flag alone,
//! when the region is a block of this heap published as eden or as the
//! from-survivor (`CopyingPointerSet::classify_exact_young`). Every other
//! word, and every raw word, is the full classifier's. The answers are pinned
//! one by one, then by collections and what they leave in the heap; each
//! question the rule asks has a sabotaged twin that must fail.

use super::super::*;
use super::support::*;
use crate::gc::copying_pointer_set::exact_edge_sabotage::{
    self as sabotage, Guard, LARGE_AS_EDEN, RAW_FAST, SKIP_ARENA, UNCHECKED,
};

/// The message of the cross-check every exact answer passes in test and debug
/// builds.
const CROSS_CHECK: &str = "R-EXACT-EDGE";

fn string_bytes(addr: usize) -> Vec<u8> {
    unsafe {
        let s = addr as *const crate::StringHeader;
        std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize).to_vec()
    }
}

/// A zeroed string cell of `bytes` payload bytes: an empty string.
unsafe fn leaf(bytes: usize) -> usize {
    let p = crate::arena::arena_alloc_gc(bytes, 8, GC_TYPE_STRING);
    p.write_bytes(0, bytes);
    p as usize
}

/// A header written INSIDE the payload of a young string, 16 bytes in, and
/// the address of the cell it claims to head. The cell is in an eden block
/// of this heap; whether it is the heap's object is the header's to say.
unsafe fn cell_inside_a_young_leaf(obj_type: u8, gc_flags: u8) -> usize {
    let host = leaf(64);
    assert_eq!(
        crate::arena::classify_heap_space(host),
        crate::arena::HeapSpace::NurseryEden,
        "premise: the host is in eden"
    );
    assert!(!crate::arena::is_large_storage(host));
    ((host + 16) as *mut GcHeader).write(GcHeader {
        obj_type,
        gc_flags,
        _reserved: 0,
        size: 32,
    });
    host + 16 + GC_HEADER_SIZE
}

/// What the exact classification and the full one answer for `addr`.
fn answers(addr: usize) -> (Option<CopyingPointerKind>, Option<CopyingPointerKind>) {
    let ptrs = CopyingPointerSet::new();
    (
        ptrs.classify_exact_young(addr).map(|ptr| ptr.kind),
        ptrs.classify(addr).map(|ptr| ptr.kind),
    )
}

fn message(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

#[test]
fn the_exact_classification_answers_only_small_young_blocks_of_this_heap() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;

        let (old, _) = alloc_old_test_object(1);
        let rooted = young_leaf();
        js_shadow_slot_set(0, string_bits(rooted));
        let _ = gc_collect_minor();
        let survivor = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        assert_eq!(
            crate::arena::classify_heap_space(survivor),
            crate::arena::active_survivor_space(),
            "premise: the rooted leaf was copied to the space the next minor evacuates"
        );
        let eden = young_leaf();
        let large = leaf(LARGE_OBJECT_THRESHOLD_BYTES + 8);
        assert!(crate::arena::is_large_storage(large) && crate::arena::pointer_in_nursery(large));
        let no_arena = cell_inside_a_young_leaf(GC_TYPE_STRING, 0);

        // A cell of another heap: a young string of a thread that stays alive.
        let (addr_tx, addr_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let other_thread = std::thread::spawn(move || {
            addr_tx.send(young_leaf()).unwrap();
            let _ = done_rx.recv();
        });
        let other = addr_rx.recv().unwrap();
        // Only Linux publishes regions across heaps; elsewhere the page map is
        // per-thread, so another heap's cell is outside this one.
        let other_ownership = if cfg!(target_os = "linux") {
            crate::arena::RegionOwnership::OtherHeap
        } else {
            crate::arena::RegionOwnership::Outside
        };
        assert_eq!(
            crate::arena::classify_region_ownership(other),
            other_ownership,
            "premise: the cell belongs to another heap"
        );

        let before = sabotage::hits();
        assert_eq!(
            answers(eden),
            (
                Some(CopyingPointerKind::Eden),
                Some(CopyingPointerKind::Eden)
            )
        );
        assert_eq!(
            answers(survivor),
            (
                Some(CopyingPointerKind::FromSurvivor),
                Some(CopyingPointerKind::FromSurvivor)
            )
        );
        assert_eq!(sabotage::hits(), before + 2);
        let (exact, full) = answers(old as usize);
        assert!(
            exact.is_none()
                && matches!(
                    full,
                    Some(CopyingPointerKind::Old | CopyingPointerKind::Longlived)
                ),
            "an old object is the full classifier's: {exact:?} {full:?}"
        );
        assert_eq!(
            answers(large),
            (None, Some(CopyingPointerKind::YoungLarge)),
            "a large extent published as eden is not an eden block"
        );
        assert_eq!(answers(other), (None, None), "a cell of another heap");
        assert_eq!(
            answers(no_arena),
            (None, None),
            "a header without the ARENA flag inside an eden block"
        );
        assert_eq!(sabotage::hits(), before + 2, "no other word was answered");

        done_tx.send(()).unwrap();
        other_thread.join().unwrap();
    })
    .join()
    .expect("exact-edge answers test thread must not panic")
}

/// A rooted young object whose one slot holds `word`; one minor under
/// `sabotage_mode`. Returns the slot's word after the minor and how many
/// exact classifications the minor answered.
unsafe fn slot_through_a_minor(word: u64, sabotage_mode: u8) -> (u64, u64) {
    let (parent, fields) = alloc_nursery_test_object(1);
    fields.write(word);
    js_shadow_slot_set(0, ptr_bits(parent as usize));
    let before = sabotage::hits();
    {
        let _sabotage = Guard::arm(sabotage_mode);
        let _ = gc_collect_minor();
    }
    let parent_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(
        parent_after, parent as usize,
        "premise: the rooted parent moved"
    );
    let after = *((parent_after as *const u8)
        .add(std::mem::size_of::<crate::object::ObjectHeader>()) as *const u64);
    (after, sabotage::hits() - before)
}

fn in_fixture<R: Send + 'static>(
    panics: bool,
    f: impl FnOnce() -> R + Send + 'static,
) -> Result<R, String> {
    crate::test_support::thread_outcome(panics, move || {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _tenuring = crate::gc::tenuring::set_survivals_for_test(
            crate::gc::tenuring::GC_TENURING_SURVIVALS_MAX,
        );
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;
        f()
    })
    .map_err(message)
}

#[test]
fn a_tagged_edge_to_eden_then_to_the_from_survivor_is_moved_by_the_exact_answer() {
    in_fixture(false, || unsafe {
        let child = young_leaf();
        let expected = string_bytes(child);
        let (first, hits) = slot_through_a_minor(string_bits(child), 0);
        let first_child = (first & POINTER_MASK) as usize;
        assert_eq!(first & TAG_MASK, STRING_TAG, "the tag is kept");
        assert_ne!(first_child, child, "the eden child was moved");
        assert_eq!(string_bytes(first_child), expected);
        assert_eq!(hits, 1, "the one tagged young edge took the exact answer");
        assert_eq!(
            crate::arena::classify_heap_space(first_child),
            crate::arena::active_survivor_space(),
            "premise: the child is in the space the next minor evacuates"
        );

        // The parent and its child are both from-survivor objects now; the
        // parent is still the shadow root, so the second minor reaches the
        // child through the same slot.
        let before = sabotage::hits();
        let _ = gc_collect_minor();
        let parent = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        let second = *((parent as *const u8).add(std::mem::size_of::<crate::object::ObjectHeader>())
            as *const u64);
        let second_child = (second & POINTER_MASK) as usize;
        assert_ne!(second_child, first_child, "the survivor child was moved");
        assert_eq!(string_bytes(second_child), expected);
        assert_eq!(sabotage::hits() - before, 1);
    })
    .unwrap()
}

#[test]
fn a_tagged_edge_to_an_old_object_takes_the_full_classifier() {
    in_fixture(false, || unsafe {
        let (old, _) = alloc_old_test_object(0);
        let word = ptr_bits(old as usize);
        assert_eq!(slot_through_a_minor(word, 0), (word, 0));
    })
    .unwrap()
}

/// A tagged edge to a young large extent, through one minor: whether the
/// word changed, and the exact answers given.
fn large_extent_edge(sabotage_mode: u8) -> Result<(bool, u64), String> {
    in_fixture(sabotage_mode != 0, move || unsafe {
        let large = leaf(LARGE_OBJECT_THRESHOLD_BYTES + 8);
        assert!(
            crate::arena::is_large_storage(large) && crate::arena::pointer_in_nursery(large),
            "premise: a young large extent"
        );
        let word = string_bits(large);
        let (after, hits) = slot_through_a_minor(word, sabotage_mode);
        (after != word, hits)
    })
}

#[test]
fn a_tagged_edge_to_a_large_extent_takes_the_full_classifier() {
    assert_eq!(
        large_extent_edge(0),
        Ok((false, 0)),
        "a large extent is marked in place, by the full classifier"
    );
}

#[test]
fn sabotaged_large_extent_as_eden_is_refused_by_the_cross_check() {
    let outcome = large_extent_edge(LARGE_AS_EDEN);
    assert!(
        matches!(&outcome, Err(message) if message.contains(CROSS_CHECK)),
        "with a large extent answered as an eden block the full classifier \
         must disagree; got {outcome:?}"
    );
}

/// A tagged edge to a cell inside an eden block whose header has no ARENA
/// flag, through one minor: whether the word changed, and the exact answers.
fn non_arena_edge(sabotage_mode: u8, panics: bool) -> Result<(bool, u64), String> {
    in_fixture(panics, move || unsafe {
        let cell = cell_inside_a_young_leaf(GC_TYPE_STRING, 0);
        let word = string_bits(cell);
        let (after, hits) = slot_through_a_minor(word, sabotage_mode);
        (after != word, hits)
    })
}

#[test]
fn a_tagged_edge_to_a_cell_without_the_arena_flag_takes_the_full_classifier() {
    assert_eq!(
        non_arena_edge(0, false),
        Ok((false, 0)),
        "the heap does not own the cell: it is neither moved nor answered exactly"
    );
}

#[test]
fn sabotaged_arena_test_is_refused_by_the_cross_check() {
    let outcome = non_arena_edge(SKIP_ARENA, true);
    assert!(
        matches!(&outcome, Err(message) if message.contains(CROSS_CHECK)),
        "with the ARENA flag not asked the full classifier must disagree; got {outcome:?}"
    );
}

/// Without the cross-check the sabotaged answer reaches the mark, which
/// copies a cell the heap does not own.
#[test]
fn sabotaged_arena_test_moves_a_cell_the_heap_does_not_own() {
    assert_eq!(
        non_arena_edge(SKIP_ARENA | UNCHECKED, false),
        Ok((true, 1)),
        "with the ARENA flag not asked, the cell is evacuated as an eden object"
    );
}

/// `PERRY_GC_VERIFY_EVACUATION` makes the diagnostic collector re-derive every
/// exact answer. The built-in cross-check is off here, as it is in a release
/// build, so the refusal is the knob's.
#[test]
fn sabotaged_arena_test_is_refused_under_the_evacuation_verify_knob() {
    let outcome = in_fixture(true, || unsafe {
        let _verify = knob_overrides::VerifyEvacuationTestGuard::on();
        let cell = cell_inside_a_young_leaf(GC_TYPE_STRING, 0);
        let word = string_bits(cell);
        slot_through_a_minor(word, SKIP_ARENA | UNCHECKED).0 != word
    });
    assert!(
        matches!(&outcome, Err(message) if message.contains(CROSS_CHECK)),
        "under the verify knob the full classifier must disagree; got {outcome:?}"
    );
}

/// A RAW word in a traced slot, through one minor: whether the word changed,
/// and the exact answers given. `interior` makes it an address inside a young
/// string whose preceding bytes carry the ARENA flag and no known type;
/// otherwise it is the address of a young string.
fn raw_word(interior: bool, sabotage_mode: u8) -> Result<(bool, u64), String> {
    in_fixture(sabotage_mode != 0, move || unsafe {
        let addr = if interior {
            assert!(gc_type_info(0xFF).is_none(), "premise: no such object type");
            cell_inside_a_young_leaf(0xFF, GC_FLAG_ARENA)
        } else {
            young_leaf()
        };
        let (after, hits) = slot_through_a_minor(addr as u64, sabotage_mode);
        (after != addr as u64, hits)
    })
}

#[test]
fn a_raw_word_equal_to_a_young_address_takes_the_full_classifier() {
    assert_eq!(
        raw_word(false, 0),
        Ok((true, 0)),
        "a raw word naming a young object is moved, and never answered exactly"
    );
    assert_eq!(
        raw_word(true, 0),
        Ok((false, 0)),
        "a raw word naming the inside of a young object is no reference"
    );
}

#[test]
fn sabotaged_raw_words_on_the_exact_path_are_refused_by_the_cross_check() {
    let outcome = raw_word(true, RAW_FAST);
    assert!(
        matches!(&outcome, Err(message) if message.contains(CROSS_CHECK)),
        "an interior raw word answered exactly must be refused by the full \
         classifier; got {outcome:?}"
    );
}
