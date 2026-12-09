//! MINORPAUSE1 R3: a copying minor's promotions bump through whole old-gen
//! holes (the promotion extent) instead of taking a hole per object.
//!
//! The case it is for: a full has left the old generation fragmented (many
//! holes of every size), and the next nursery is nearly fully live, so the
//! minor evacuates it into those holes. Before R3 each promoted object took
//! the smallest listed hole that held it: a segregated-fit search, a chain pop
//! and a split per object, and consecutive survivors scattered over the heap.
//! Now the largest listed hole is taken whole and the survivors are laid out
//! in it back to back; the small holes stay listed.

use super::super::*;
use super::support::*;

const SMALL_PAYLOAD: usize = 40;
const YOUNG_PAYLOAD: usize = 1000;
const YOUNG_STRINGS: usize = 20;
/// 90% of the nursery's strings stay reachable.
const YOUNG_LIVE: usize = 18;
const MEDIUM_HOLES: usize = 16;
/// Each large hole takes this many survivors.
const LARGE_HOLE_STRINGS: usize = 11;

fn old_string(payload: usize) -> usize {
    crate::arena::arena_alloc_gc_old(payload, 8, GC_TYPE_STRING) as usize
}

fn total_of(user: usize) -> usize {
    unsafe { (*header_from_user_ptr(user as *const u8)).size as usize }
}

fn header_of(user: usize) -> usize {
    user - GC_HEADER_SIZE
}

/// Every listed hole is listed once, reads dead, and the byte counter is the
/// listed total.
fn listed_consistent() -> Vec<(usize, usize)> {
    let listed = old_free_listed_for_test();
    let mut seen = std::collections::HashSet::new();
    let mut bytes = 0usize;
    for &(user, size) in &listed {
        assert!(seen.insert(user), "hole {user:#x} is listed twice");
        let (header, header_size) = old_test_header_and_size(user);
        assert_eq!(
            unsafe { (*header).obj_type },
            0,
            "a listed hole must read dead"
        );
        assert_eq!(header_size, size, "a hole must sit on its own size's chain");
        bytes += size;
    }
    assert_eq!(
        old_free_bytes(),
        bytes,
        "the byte counter follows the chains"
    );
    listed
}

/// A full leaves fragmented holes (medium holes that each fit one survivor,
/// and two large ones), then a 90%-live nursery is evacuated by a copying
/// minor. Every survivor must land in the large holes, back to back, and the
/// medium holes must still be listed.
#[test]
fn a_fully_live_minor_promotes_into_whole_extents_not_per_object_holes() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _no_native_roots = ConservativeScanDisabledGuard::new();
    let _age = super::super::tenuring::set_survivals_for_test(1);
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    clear_marks();
    clear_mark_seeds();
    old_free_reset_for_test();
    crate::arena::old_pages_begin_gc_cycle();

    // The survivor size, from a probe string of the same shape.
    let payload = vec![b'x'; YOUNG_PAYLOAD];
    let young_total = {
        let probe = crate::string::js_string_from_bytes(payload.as_ptr(), payload.len() as u32);
        total_of(probe as usize)
    };
    let medium_payload = young_total + 64 - GC_HEADER_SIZE;
    let large_payload = LARGE_HOLE_STRINGS * young_total + 64 - GC_HEADER_SIZE;

    // Old generation: live anchors between dead objects, so the full sweeps
    // them hole by hole.
    let mut live = vec![old_string(SMALL_PAYLOAD)];
    let mut medium_dead = Vec::new();
    let mut large_dead = Vec::new();
    for i in 0..MEDIUM_HOLES + 2 {
        if i % 9 == 4 {
            large_dead.push(old_string(large_payload));
        } else {
            medium_dead.push(old_string(medium_payload));
        }
        live.push(old_string(SMALL_PAYLOAD));
    }
    assert_eq!(large_dead.len(), 2);
    for &user in &live {
        unsafe {
            crate::gc::mark_state::set_marked(
                header_from_user_ptr(user as *const u8) as *mut GcHeader
            )
        };
    }
    crate::arena::old_pages_begin_gc_cycle();
    let _ = sweep_with_age_bump_and_old_reclaim(false, true);
    let listed = listed_consistent();
    let large_holes: Vec<(usize, usize)> = large_dead
        .iter()
        .map(|&u| (header_of(u), header_of(u) + total_of(u)))
        .collect();
    for &dead in medium_dead.iter().chain(&large_dead) {
        assert!(
            listed.iter().any(|&(user, _)| user == dead),
            "premise: the full listed hole {dead:#x}"
        );
    }

    // A 90%-live nursery: YOUNG_LIVE of YOUNG_STRINGS strings stay reachable
    // from a young array rooted in shadow slot 0.
    unsafe {
        let mut array = crate::array::js_array_alloc(YOUNG_STRINGS as u32);
        js_shadow_slot_set(0, ptr_bits(array as usize));
        for i in 0..YOUNG_STRINGS {
            let s = crate::string::js_string_from_bytes(payload.as_ptr(), payload.len() as u32);
            assert!(crate::arena::pointer_in_nursery(s as usize));
            if i < YOUNG_LIVE {
                array = (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::array::ArrayHeader;
                array =
                    crate::array::js_array_push_f64(array, f64::from_bits(ptr_bits(s as usize)));
                js_shadow_slot_set(0, ptr_bits(array as usize));
            }
        }
    }

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    assert!(
        !trace.copying_nursery.in_place_promotion,
        "premise: the minor evacuates"
    );
    assert!(trace.copying_nursery.promoted_objects as usize >= YOUNG_LIVE);
    assert_eq!(
        promotion_extent_for_test().0,
        promotion_extent_for_test().1,
        "the extent closes with the minor"
    );

    let survivors: Vec<usize> = unsafe {
        let array = (js_shadow_slot_get(0) & POINTER_MASK) as *const crate::array::ArrayHeader;
        assert_eq!(crate::array::js_array_length(array) as usize, YOUNG_LIVE);
        (0..YOUNG_LIVE as u32)
            .map(|i| (crate::array::js_array_get_f64(array, i).to_bits() & POINTER_MASK) as usize)
            .collect()
    };
    let in_large = |header: usize| {
        large_holes
            .iter()
            .position(|&(lo, hi)| header >= lo && header < hi)
    };
    let mut placed: Vec<usize> = Vec::new();
    for &s in &survivors {
        assert!(
            !crate::arena::pointer_in_nursery(s),
            "survivor {s:#x} was promoted"
        );
        let header = header_of(s);
        assert!(
            in_large(header).is_some(),
            "survivor {s:#x} must be bumped into a whole large hole, not take a per-object hole"
        );
        placed.push(header);
    }
    // Back to back: within each large hole the survivors (and whatever else
    // this minor promoted there) form one run from the hole's start.
    placed.sort_unstable();
    for (idx, &(lo, hi)) in large_holes.iter().enumerate() {
        let mut cursor = lo;
        while cursor < hi {
            let size = unsafe { (*(cursor as *const GcHeader)).size as usize };
            assert!(size >= GC_HEADER_SIZE, "the hole parses at {cursor:#x}");
            let obj_type = unsafe { (*(cursor as *const GcHeader)).obj_type };
            if obj_type == 0 {
                assert_eq!(cursor + size, hi, "large hole {idx}: only its tail is free");
                break;
            }
            cursor += size;
        }
        let in_this = placed.iter().filter(|&&h| in_large(h) == Some(idx)).count();
        assert!(in_this > 0, "large hole {idx} took survivors");
    }

    // The medium holes were not touched; the list matches the heap.
    let listed = listed_consistent();
    for &dead in &medium_dead {
        assert!(
            listed.iter().any(|&(user, _)| user == dead),
            "medium hole {dead:#x} must stay listed: survivors go to whole extents"
        );
    }
    old_free_reset_for_test();
}

/// The extent's rest goes back on the list when the scope closes, and a block
/// filter over its range forgets it (it was never counted as free).
#[test]
fn the_promotion_extent_lists_its_rest_and_yields_to_block_filters() {
    let _guard = CopyingNurseryTestGuard::new(1);
    clear_marks();
    old_free_reset_for_test();
    crate::arena::old_pages_begin_gc_cycle();
    let anchor = old_string(SMALL_PAYLOAD);
    let hole = old_string(12_000);
    let tail = old_string(SMALL_PAYLOAD);
    for user in [anchor, tail] {
        unsafe {
            crate::gc::mark_state::set_marked(
                header_from_user_ptr(user as *const u8) as *mut GcHeader
            )
        };
    }
    let _ = sweep_with_age_bump_and_old_reclaim(false, true);
    let before = listed_consistent();
    let bytes_before = old_free_bytes();
    assert!(
        before
            .iter()
            .any(|&(user, size)| user == hole && before.iter().all(|&(_, s)| s <= size)),
        "premise: the swept hole is the largest listed"
    );

    let hole_total = total_of(hole);
    let mut promoted = 0usize;
    {
        let _heap_change = crate::gc::heap_generation::HeapChange::begin(
            crate::gc::heap_generation::HeapChangeKind::CopyingMinor,
        );
        let _scope = super::super::old_free::PromotionExtentScope::open();
        let a = crate::arena::arena_alloc_gc_promoted(100, 8, GC_TYPE_STRING, false) as usize;
        let b = crate::arena::arena_alloc_gc_promoted(100, 8, GC_TYPE_STRING, false) as usize;
        assert_eq!(a, hole, "the extent starts at the largest hole");
        assert_eq!(
            header_of(b),
            header_of(a) + total_of(a),
            "promotions are bumps"
        );
        assert_eq!(
            old_free_bytes(),
            bytes_before - hole_total,
            "the extent's hole is taken whole"
        );
        promoted += total_of(a) + total_of(b);
        let (cursor, end) = promotion_extent_for_test();
        assert_eq!(
            unsafe { (*(cursor as *const GcHeader)).obj_type },
            0,
            "the rest parses as a hole"
        );
        assert_eq!(
            unsafe { (*(cursor as *const GcHeader)).size } as usize,
            end - cursor
        );
    }
    let (cursor, end) = promotion_extent_for_test();
    assert_eq!(cursor, end, "closed");
    let listed = listed_consistent();
    assert_eq!(listed.len(), before.len(), "the rest is listed again");
    assert_eq!(old_free_bytes(), bytes_before - promoted);

    // A filter over the extent's block drops an open extent.
    {
        let _heap_change = crate::gc::heap_generation::HeapChange::begin(
            crate::gc::heap_generation::HeapChangeKind::CopyingMinor,
        );
        let _scope = super::super::old_free::PromotionExtentScope::open();
        let c = crate::arena::arena_alloc_gc_promoted(100, 8, GC_TYPE_STRING, false) as usize;
        let (cursor, end) = promotion_extent_for_test();
        assert!(end > cursor && header_of(c) < cursor);
        crate::gc::old_free_filter_range(cursor, end - cursor);
        assert_eq!(
            promotion_extent_for_test(),
            (0, 0),
            "the filter forgets the extent"
        );
        let listed = listed_consistent();
        assert!(
            listed
                .iter()
                .all(|&(user, _)| user != cursor + GC_HEADER_SIZE),
            "a filtered extent's rest is not listed"
        );
    }
    let listed = listed_consistent();
    assert_eq!(
        listed.len(),
        before.len() - 1,
        "nothing is listed twice or stale"
    );
    old_free_reset_for_test();
}
