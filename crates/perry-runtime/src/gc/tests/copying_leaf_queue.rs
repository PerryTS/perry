//! Leaf admission removes drain work, never mark clearing or forwarding.
use super::super::*;
use super::support::*;

#[test]
fn copied_leaves_are_not_queued_but_keep_their_survivor_and_clear_marks() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _heap_change = crate::gc::heap_generation::HeapChange::begin(
            crate::gc::heap_generation::HeapChangeKind::CopyingMinor,
        );
        let leaf = young_leaf();
        let mut collector =
            CopyingNurseryCollector::new::<{ cfg!(test) }>(CopyingPointerSet::new());
        let moved = collector.mark_addr::<{ cfg!(test) }>(leaf).unwrap();
        assert_ne!(leaf, moved, "premise: the leaf really moved");
        let header = header_from_user_ptr(moved as *const u8);
        assert_eq!(collector.moved_headers, vec![header]);
        assert!(collector.worklist.is_empty(), "a leaf owes no child scan");
        assert_ne!(u8::from(crate::gc::mark_state::is_marked(header)), 0);
        collector.clear_marks();
        assert_eq!(u8::from(crate::gc::mark_state::is_marked(header)), 0);
        assert_eq!((*header).obj_type, GC_TYPE_STRING);
    })
    .join()
    .unwrap();
}

#[test]
fn promoted_leaves_are_not_queued_but_keep_survival_accounting() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let leaf = young_leaf();
        let promotion = crate::arena::retag_young_for_in_place_promotion(true);
        let mut collector =
            CopyingNurseryCollector::new::<{ cfg!(test) }>(CopyingPointerSet::new());
        let ptr = collector.heap.ptrs.classify(leaf).unwrap();
        assert_eq!(ptr.kind, CopyingPointerKind::PromotedYoung);
        // As `run_copied_minor_attempt`: a traced in-place promotion hands
        // its blocks to the range clear.
        collector.in_place_blocks = promotion.block_ranges().collect();
        assert_eq!(collector.mark_classified_addr::<true>(leaf, ptr), leaf);
        assert_eq!(collector.moved_headers, vec![ptr.header]);
        assert_eq!(collector.stats.in_place_promoted_objects, 1);
        assert!(collector.worklist.is_empty());
        collector.clear_marks();
        assert_eq!(crate::gc::mark_state::flags(ptr.header) & GC_FLAG_MARKED, 0);
        crate::arena::undo_in_place_promotion_retag(&promotion);
    })
    .join()
    .unwrap();
}

#[test]
fn nonmoving_leaves_are_marked_and_cleared_without_a_drain_entry() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let leaf = crate::arena::arena_alloc_gc_longlived(32, 8, GC_TYPE_STRING) as usize;
        let mut collector =
            CopyingNurseryCollector::new::<{ cfg!(test) }>(CopyingPointerSet::new());
        let ptr = collector.heap.ptrs.classify(leaf).unwrap();
        assert_eq!(ptr.kind, CopyingPointerKind::Longlived);
        assert_eq!(collector.mark_addr::<true>(leaf), Some(leaf));
        assert_eq!(collector.marked_headers, vec![ptr.header]);
        assert!(collector.worklist.is_empty());
        collector.clear_marks();
        assert_eq!(crate::gc::mark_state::flags(ptr.header) & GC_FLAG_MARKED, 0);
    })
    .join()
    .unwrap();
}

#[test]
fn a_forwarded_leaf_still_marks_and_scans_its_nonleaf_target() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _heap_change = crate::gc::heap_generation::HeapChange::begin(
            crate::gc::heap_generation::HeapChangeKind::CopyingMinor,
        );
        let stub = young_leaf();
        let (target, fields) = alloc_nursery_test_object(1);
        let child = young_leaf();
        *fields = string_bits(child);
        set_forwarding_address(header_from_user_ptr(stub as *const u8), target.cast());
        let mut collector =
            CopyingNurseryCollector::new::<{ cfg!(test) }>(CopyingPointerSet::new());
        let moved = collector.mark_addr::<{ cfg!(test) }>(stub).unwrap();
        assert_ne!(moved, target as usize);
        let header = header_from_user_ptr(moved as *const u8);
        assert!(
            collector.worklist.contains(&header),
            "the target has real edges"
        );
        collector.drain::<{ cfg!(test) }>();
        let moved_fields = (moved as *const u8)
            .add(std::mem::size_of::<crate::object::ObjectHeader>())
            as *const u64;
        let moved_child = (*moved_fields & POINTER_MASK) as usize;
        assert_ne!(moved_child, child, "the target's child really moved");
        assert_eq!(
            (*header_from_user_ptr(moved_child as *const u8)).obj_type,
            GC_TYPE_STRING
        );
        collector.clear_marks();
    })
    .join()
    .unwrap();
}

// ---- R-LEAF-NO-SCAN (MINORCOST1 S1): ordinary objects with no edge ----
//
// Each fixture uses its own slot count, so its shape record (interned by
// facts) and that record's carrier flags are its own.

use crate::gc::copying_parent_facts::leaf_cross_check;
use crate::object::shapes::shapes_store::leaf_sabotage;

/// A young object of `n` slots, every lane `F64` except `any_lanes` (Any,
/// holding a young string each); the slot words and the young strings.
unsafe fn f64_object(
    n: u32,
    any_lanes: &[u32],
) -> (*mut crate::object::ObjectHeader, Vec<u64>, Vec<usize>) {
    let (obj, fields) = alloc_nursery_test_object(n);
    let mut words = Vec::new();
    let mut strings = Vec::new();
    for i in 0..n {
        let word = if any_lanes.contains(&i) {
            let s = young_leaf();
            strings.push(s);
            string_bits(s)
        } else {
            (1.5 + f64::from(i)).to_bits()
        };
        *fields.add(i as usize) = word;
        words.push(word);
    }
    restamp_with_rep(obj, f64_lanes((0..n).filter(|i| !any_lanes.contains(i))));
    (obj, words, strings)
}

unsafe fn record_of(
    obj: *const crate::object::ObjectHeader,
) -> crate::object::shapes::ShapeRecordRef {
    crate::object::shapes::object_shape_record(obj).expect("fixture has a record")
}

unsafe fn note_external(obj: *const crate::object::ObjectHeader) {
    crate::object::shapes::note_external_carrier_of_word(
        crate::object::shapes::object_shape_stamp(obj).0,
    );
}

unsafe fn fields_of(user: usize) -> *const u64 {
    (user as *const u8).add(std::mem::size_of::<crate::object::ObjectHeader>()) as *const u64
}

/// Copy `obj` with one mark, as the drain's first visit would: whether the
/// copy was queued for a scan, and its address.
unsafe fn copy_and_queued(obj: *mut crate::object::ObjectHeader) -> (bool, usize) {
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::CopyingMinor,
    );
    let mut collector = CopyingNurseryCollector::new::<{ cfg!(test) }>(CopyingPointerSet::new());
    let moved = collector.mark_addr::<{ cfg!(test) }>(obj as usize).unwrap();
    assert_ne!(moved, obj as usize, "premise: the object moved");
    assert!(
        crate::arena::pointer_in_nursery(moved),
        "premise: the copy stayed young"
    );
    let queued = collector
        .worklist
        .contains(&header_from_user_ptr(moved as *const u8));
    collector.clear_marks();
    (queued, moved)
}

#[test]
fn a_young_f64_object_whose_keys_the_table_roots_is_copied_but_not_queued() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let (obj, words, _) = f64_object(13, &[]);
        note_external(obj);
        let (queued, moved) = copy_and_queued(obj);
        assert!(!queued, "an F64 object with a rooted shape owes no scan");
        for (i, word) in words.iter().enumerate() {
            assert_eq!(*fields_of(moved).add(i), *word, "slot {i} copied");
        }
    })
    .join()
    .unwrap();
}

/// Each leaf condition alone forces the scan: an Any lane, a meta record, a
/// weak holder, an arguments object, a shape nothing roots.
#[test]
fn each_leaf_condition_alone_forces_a_queue() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        // The control: the same fixture shape with every condition holding.
        let (control, _, _) = f64_object(15, &[]);
        note_external(control);
        assert!(
            !copy_and_queued(control).0,
            "premise: the control is a leaf"
        );
        let (any_lane, _, _) = f64_object(15, &[14]);
        note_external(any_lane);
        assert!(
            copy_and_queued(any_lane).0,
            "(3) an Any lane is a pointer slot"
        );
        let (with_meta, _, _) = f64_object(15, &[]);
        crate::object::object_meta_ensure(
            crate::meta_obj_runtime_born!(with_meta),
            crate::object::MetaReason::RuntimeHandle,
        );
        assert!(copy_and_queued(with_meta).0, "(1) a meta record is an edge");
        let (weak, _, _) = f64_object(15, &[]);
        (*weak).class_id = crate::weakref::CLASS_ID_WEAKREF;
        assert!(copy_and_queued(weak).0, "(1) a weak holder is scanned");
        let (arguments, _, _) = f64_object(15, &[]);
        (*header_from_user_ptr(arguments.cast()))._reserved |= crate::gc::OBJ_FLAG_ARGUMENTS;
        assert!(
            copy_and_queued(arguments).0,
            "(2) an arguments tail is counted by size"
        );
        let (unrooted, _, _) = f64_object(17, &[]);
        assert!(
            !record_of(unrooted).keys_rooted_by_minor_table(),
            "premise: a fresh record nobody owns"
        );
        assert!(
            copy_and_queued(unrooted).0,
            "(5) nothing roots its keys edge"
        );
    })
    .join()
    .unwrap();
}

/// A receiver that does not stay young is a leaf only once its shape is noted
/// as old-carried: the first carrier is scanned and makes the note.
#[test]
fn a_promoted_f64_object_is_a_leaf_only_once_its_shape_is_noted() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let (first, _, _) = f64_object(19, &[]);
        let (second, _, _) = f64_object(19, &[]);
        note_external(first);
        let promotion = crate::arena::retag_young_for_in_place_promotion(true);
        let mut collector =
            CopyingNurseryCollector::new::<{ cfg!(test) }>(CopyingPointerSet::new());
        collector.in_place_blocks = promotion.block_ranges().collect();
        let queued = |collector: &mut CopyingNurseryCollector, obj: usize| {
            let ptr = collector.heap.ptrs.classify(obj).unwrap();
            assert_eq!(ptr.kind, CopyingPointerKind::PromotedYoung);
            assert_eq!(collector.mark_classified_addr::<true>(obj, ptr), obj);
            collector.worklist.contains(&ptr.header)
        };
        assert!(
            queued(&mut collector, first as usize),
            "an external shape not yet noted old-carried: the scan owes the note"
        );
        crate::object::shapes::note_old_generation_carrier(Some(record_of(first)));
        assert!(
            !queued(&mut collector, second as usize),
            "once noted, a promoted F64 carrier owes nothing"
        );
        collector.clear_marks();
        crate::arena::undo_in_place_promotion_retag(&promotion);
    })
    .join()
    .unwrap();
}

/// End to end: a young parent holds an F64 leaf; a whole minor copies both,
/// rewrites the parent's slot and keeps the leaf's numbers (the per-leaf
/// cross-check runs on the way).
#[test]
fn a_minor_copies_an_unqueued_leaf_and_rewrites_its_parent() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;
        let (leaf, words, _) = f64_object(21, &[]);
        note_external(leaf);
        let (parent, fields) = alloc_nursery_test_object(1);
        *fields = ptr_bits(leaf as usize);
        js_shadow_slot_set(0, ptr_bits(parent as usize));
        let _ = gc_collect_minor();
        let parent_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        let leaf_after = (*fields_of(parent_after) & POINTER_MASK) as usize;
        assert_ne!(
            leaf_after, leaf as usize,
            "the leaf moved and the slot was rewritten"
        );
        for (i, word) in words.iter().enumerate() {
            assert_eq!(*fields_of(leaf_after).add(i), *word, "slot {i} copied");
        }
    })
    .join()
    .unwrap();
}

fn panic_text(outcome: std::thread::Result<()>) -> Result<(), String> {
    outcome.map_err(|payload| {
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default()
    })
}

/// Sabotage twin: a predicate that ignores the top lane calls an object
/// whose last slot holds a young string a leaf. The generic-walk cross-check
/// must refuse it.
#[test]
fn ignoring_the_top_lane_is_refused_by_the_leaf_cross_check() {
    let outcome = panic_text(crate::test_support::thread_outcome(true, || unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let (obj, _, _) = f64_object(23, &[22]);
        note_external(obj);
        let _sabotage = leaf_sabotage::IgnoreTopLane::arm();
        let _ = copy_and_queued(obj);
    }));
    assert!(
        matches!(&outcome, Err(m) if m.contains("copying_leaf") && m.contains("edges the minor would not visit")),
        "a non-leaf called a leaf must be caught; got {outcome:?}"
    );
}

/// The same sabotage without the cross-check loses the child: after a whole
/// minor the copy's last slot still names the string's from-space address
/// (or a verifier stops the cycle first).
#[test]
fn ignoring_the_top_lane_loses_the_child() {
    let outcome = panic_text(crate::test_support::thread_outcome(true, || unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _roots = ShadowAndGlobalRootResetGuard;
        let (obj, _, strings) = f64_object(25, &[24]);
        note_external(obj);
        js_shadow_slot_set(0, ptr_bits(obj as usize));
        {
            let _off = leaf_cross_check::Off::arm();
            let _sabotage = leaf_sabotage::IgnoreTopLane::arm();
            let _ = gc_collect_minor();
        }
        let after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        let child = (*fields_of(after).add(24) & POINTER_MASK) as usize;
        assert_ne!(child, strings[0], "control: a scanned slot is rewritten");
    }));
    assert!(
        outcome.is_err(),
        "the sabotaged leaf must lose its child; got {outcome:?}"
    );
}

/// Promote `obj`'s block in place in a whole minor and report whether its
/// shape is noted as old-carried, `(before, after)`.
fn promoted_f64_receiver_notes_its_shape(n: u32, claim_rooted: bool, cross_check: bool) {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::enabled(1000);
    let _scan = ConservativeScanDisabledGuard::new();
    // The post-collection verifier walks old parents through the generic
    // walk, which makes the note itself.
    let _verify_off = crate::gc::verify::PostCollectionVerifyOff::new();
    unsafe {
        let (obj, _, _) = f64_object(n, &[]);
        js_shadow_slot_set(0, ptr_bits(obj as usize));
        let noted =
            || crate::object::shapes::old_generation_carrier_already_noted(Some(record_of(obj)));
        assert!(!noted(), "premise: a fresh shape starts un-noted");
        {
            let _off = (!cross_check).then(leaf_cross_check::Off::arm);
            let _sabotage = claim_rooted.then(leaf_sabotage::ClaimRooted::arm);
            let _ = gc_collect_minor();
        }
        assert!(
            (js_shadow_slot_get(0) & POINTER_MASK) as usize == obj as usize
                && crate::arena::pointer_in_old_gen(obj as usize),
            "premise: the receiver was promoted where it stood"
        );
        assert!(noted(), "the promoted F64 receiver must note its shape");
    }
}

#[test]
fn a_promoted_f64_receiver_still_notes_its_shape() {
    std::thread::spawn(|| promoted_f64_receiver_notes_its_shape(27, false, true))
        .join()
        .expect("a promoted leaf candidate must be scanned and note its shape");
}

/// Sabotage twin: claiming every record rooted and noted skips the first
/// promoted carrier, so its shape is never noted old-carried.
#[test]
fn claiming_every_shape_rooted_loses_the_old_carrier_note() {
    let outcome = panic_text(crate::test_support::thread_outcome(true, || {
        promoted_f64_receiver_notes_its_shape(29, true, false)
    }));
    assert!(
        matches!(&outcome, Err(m) if m.contains("must note its shape")),
        "the sabotaged skip must lose the note; got {outcome:?}"
    );
    let outcome = panic_text(crate::test_support::thread_outcome(true, || {
        promoted_f64_receiver_notes_its_shape(31, true, true)
    }));
    assert!(
        matches!(&outcome, Err(m) if m.contains("loses its old-carrier note")),
        "the cross-check must refuse the sabotaged skip; got {outcome:?}"
    );
}
