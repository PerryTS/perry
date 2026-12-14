//! R-COPY-BUMP (MINORCOST3): the copying minor's bump cursors put every copy
//! where the old allocators put it, with the same header word and the same
//! counters, over a mixed graph: plain objects, strings that fill a survivor
//! block (a block change), a Map, a Set, a lazy array with a tape, a
//! never-move object, an oversized copy, and promotions into the promotion
//! extent and past it into the old arena.
//!
//! Each case runs twice on fresh threads, once with the old allocators forced
//! (`copy_place::reference`) and once with the cursors, and the two outcomes
//! must be equal. The sabotage twins (a skipped move hook, a cursor left on
//! the old block after a block change) must make the cursor run differ.

use super::super::*;
use super::support::*;

/// Where one copy landed: its space, the block's index in its arena, the
/// offset in the block, and the header word written there.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Placement {
    space: &'static str,
    block: usize,
    offset: usize,
    word: u64,
}

#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    placements: Vec<Placement>,
    survivor_allocated: usize,
    old_allocated: usize,
    old_large_allocated: usize,
    old_in_use: usize,
    survivor_blocks: usize,
    copied: (usize, usize, usize, usize),
    extent_rest: (usize, usize),
    tape_followed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Arm {
    OldAllocators,
    Cursors,
    SkipMoveHook,
    StaleCursor,
}

const BIG_STRING: usize = 15_000;
const BIG_STRINGS: usize = 150;
const HOLES: usize = 4;
const HOLE_PAYLOAD: usize = 40_000;

unsafe fn locate(user: usize) -> Placement {
    let header = user - GC_HEADER_SIZE;
    let word = *(header as *const u64);
    let find = |arena: &crate::arena::Arena| {
        arena
            .blocks
            .iter()
            .position(|b| {
                !b.data.is_null() && header >= b.data as usize && header < b.data as usize + b.size
            })
            .map(|i| (i, header - arena.blocks[i].data as usize))
    };
    let idx = crate::arena::inactive_survivor_index();
    if let Some((block, offset)) = crate::arena::with_survivor_arena(idx, find) {
        return Placement {
            space: "survivor",
            block,
            offset,
            word,
        };
    }
    if let Some((block, offset)) = find(&*crate::arena::old_arena_cell()) {
        return Placement {
            space: "old",
            block,
            offset,
            word,
        };
    }
    panic!("copy {user:#x} is in neither the survivor nor the old arena");
}

fn young_string(len: usize, fill: u8) -> usize {
    let bytes = vec![fill; len];
    let s = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32) as usize;
    assert!(
        crate::arena::pointer_in_nursery(s),
        "premise: the string is young"
    );
    s
}

/// A young lazy array with a registered one-entry tape.
unsafe fn young_lazy_array() -> usize {
    let lazy = crate::arena::arena_alloc_gc(
        std::mem::size_of::<crate::json_tape::LazyArrayHeader>(),
        8,
        GC_TYPE_LAZY_ARRAY,
    ) as *mut crate::json_tape::LazyArrayHeader;
    assert!(crate::arena::pointer_in_nursery(lazy as usize));
    let (tape, allocation) = crate::json_tape_store::allocate(&[crate::json_tape::TapeEntry {
        offset: 0,
        kind: crate::json_tape::KIND_NUMBER,
        link: 0,
    }]);
    (*lazy).cached_length = 0;
    (*lazy).capacity = 0;
    (*lazy).named = std::ptr::null_mut();
    (*lazy).ek_prefix = 0;
    (*lazy).ek_kind = 0;
    (*lazy).magic = crate::json_tape::LAZY_ARRAY_MAGIC;
    (*lazy).root_idx = 0;
    (*lazy).tape_len = 1;
    (*lazy).tape = tape;
    (*lazy).blob_str = std::ptr::null();
    (*lazy).walk_idx = u32::MAX;
    (*lazy).walk_tape_pos = 0;
    (*lazy).cumulative_walk_steps = 0;
    (*lazy).sequential_streak = 0;
    (*lazy).cached_count = 0;
    crate::json_tape_store::register(lazy as usize, allocation);
    lazy as usize
}

/// The graph, in the order the collector reaches it. Indices of the lazy
/// array in the returned list: `.1`.
unsafe fn build_graph() -> (Vec<usize>, usize) {
    let mut roots = Vec::new();
    roots.push(crate::object::js_object_alloc(0, 2) as usize);
    // Oversized: a pointer-bearing young array past the bump's 16 KiB bound.
    let oversized = crate::array::js_array_alloc(2_200) as usize;
    assert!(
        crate::arena::pointer_in_nursery(oversized),
        "premise: oversized is young"
    );
    assert!(
        (*header_from_user_ptr(oversized as *const u8)).size as usize
            >= crate::arena::COPY_BUMP_LARGE
    );
    roots.push(oversized);
    roots.push(crate::map::js_map_alloc(4) as usize);
    roots.push(crate::set::js_set_alloc(4) as usize);
    let lazy = young_lazy_array();
    let lazy_index = roots.len();
    roots.push(lazy);
    let never_move = crate::object::js_object_alloc(0, 2) as usize;
    crate::gc::never_move::request_never_move(never_move);
    assert!(crate::gc::never_move::is_never_move(header_from_user_ptr(
        never_move as *const u8
    )));
    roots.push(never_move);
    // Big strings with small ones between them fill more than one survivor
    // block: after the block change the old block's rest still takes a small
    // string, so a cursor left on it lands somewhere the old allocator never
    // put anything.
    for i in 0..BIG_STRINGS {
        roots.push(young_string(
            BIG_STRING + (i % 7) * 8,
            b'a' + (i % 26) as u8,
        ));
        roots.push(young_string(24 + (i % 5) * 8, b'z'));
        if i % 40 == 0 {
            roots.push(crate::object::js_object_alloc(0, 4) as usize);
        }
    }
    for &root in &roots {
        assert!(
            crate::arena::pointer_in_nursery(root),
            "premise: every root is young"
        );
    }
    (roots, lazy_index)
}

fn run(arm: Arm, survivals: u8) -> Outcome {
    std::thread::spawn(move || unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _no_native_roots = ConservativeScanDisabledGuard::new();
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _age = super::super::tenuring::set_survivals_for_test(survivals);
        clear_marks();
        super::super::old_free::old_free_reset_for_test();
        // Old holes for the promotion extent, each between live anchors.
        let mut anchors = vec![crate::arena::arena_alloc_gc_old(64, 8, GC_TYPE_STRING) as usize];
        for _ in 0..HOLES {
            let hole = crate::arena::arena_alloc_gc_old(HOLE_PAYLOAD, 8, GC_TYPE_STRING) as usize;
            anchors.push(crate::arena::arena_alloc_gc_old(64, 8, GC_TYPE_STRING) as usize);
            let header = header_from_user_ptr(hole as *const u8);
            let total = (*header).size as usize;
            (*header).obj_type = 0;
            (*header).gc_flags = 0;
            super::super::old_free::old_free_push_for_test(hole, total);
        }
        let (roots, lazy_index) = build_graph();

        let _heap_change = crate::gc::heap_generation::HeapChange::begin(
            crate::gc::heap_generation::HeapChangeKind::CopyingMinor,
        );
        let extent = super::super::old_free::PromotionExtentScope::open();
        super::super::copy_place::reference::set_old_allocators(arm == Arm::OldAllocators);
        super::super::copy_place::sabotage::set_skip_move_hook(arm == Arm::SkipMoveHook);
        crate::arena::copy_bump_sabotage::set_stale_cursor(arm == Arm::StaleCursor);
        let mut collector =
            CopyingNurseryCollector::new::<{ cfg!(test) }>(CopyingPointerSet::new());
        let mut placements = Vec::new();
        let mut moved = Vec::new();
        for &root in &roots {
            let to = collector.mark_addr::<{ cfg!(test) }>(root).unwrap();
            assert_ne!(to, root, "premise: every root moves");
            placements.push(locate(to));
            moved.push(to);
        }
        super::super::copy_place::reference::set_old_allocators(false);
        super::super::copy_place::sabotage::set_skip_move_hook(false);
        crate::arena::copy_bump_sabotage::set_stale_cursor(false);
        let survivor_idx = crate::arena::inactive_survivor_index();
        let (survivor_allocated, survivor_blocks) =
            crate::arena::with_survivor_arena(survivor_idx, |a| {
                (
                    a.allocated_bytes,
                    a.blocks.iter().filter(|b| !b.data.is_null()).count(),
                )
            });
        let old = &*crate::arena::old_arena_cell();
        let extent_rest = super::super::old_free::promotion_extent_for_test();
        let extent_rest = (
            extent_rest.1.saturating_sub(extent_rest.0),
            usize::from(extent_rest.1 != 0),
        );
        drop(extent);
        let lazy_to = moved[lazy_index];
        let tape_followed =
            crate::json_tape_store::collect_owners(&|addr| addr == lazy_to) == vec![lazy_to];
        let stats = &collector.stats;
        let outcome = Outcome {
            placements,
            survivor_allocated,
            old_allocated: old.allocated_bytes,
            old_large_allocated: old.large_allocated_bytes,
            old_in_use: crate::arena::OLD_GEN_IN_USE_BYTES.with(|c| c.get()),
            survivor_blocks,
            copied: (
                stats.copied_objects,
                stats.copied_bytes,
                stats.promoted_objects,
                stats.promoted_bytes,
            ),
            extent_rest,
            tape_followed,
        };
        collector.clear_marks();
        crate::json_tape_store::release(lazy_to);
        drop(anchors);
        outcome
    })
    .join()
    .unwrap()
}

fn spaces(outcome: &Outcome) -> (usize, usize, usize) {
    let survivor = outcome
        .placements
        .iter()
        .filter(|p| p.space == "survivor")
        .count();
    let blocks = outcome
        .placements
        .iter()
        .filter(|p| p.space == "survivor")
        .map(|p| p.block)
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    (survivor, outcome.placements.len() - survivor, blocks)
}

/// Survivor copies (age threshold 2): the never-move object is promoted, the
/// rest bump the survivor cursor across a block change.
#[test]
fn survivor_copies_land_where_the_old_allocator_put_them() {
    // A first run settles process-wide state (shapes, interned keys) so both
    // compared runs start from the same heap.
    let _ = run(Arm::Cursors, 2);
    let reference = run(Arm::OldAllocators, 2);
    let cursors = run(Arm::Cursors, 2);
    let (survivor, promoted, blocks) = spaces(&reference);
    assert!(
        survivor > BIG_STRINGS && promoted >= 1,
        "premise: both spaces"
    );
    assert!(
        blocks >= 2,
        "premise: the survivor copies change block ({blocks})"
    );
    assert!(
        reference.tape_followed,
        "premise: the lazy array's tape follows it"
    );
    assert_eq!(cursors, reference);
}

/// Promoted copies (age threshold 1): the promotion extent, its change to the
/// next hole, then the old arena's current block.
#[test]
fn promoted_copies_land_where_the_old_allocator_put_them() {
    let _ = run(Arm::Cursors, 1);
    let reference = run(Arm::OldAllocators, 1);
    let cursors = run(Arm::Cursors, 1);
    let (survivor, promoted, _) = spaces(&reference);
    assert_eq!(survivor, 0, "premise: everything is promoted");
    assert!(promoted > BIG_STRINGS);
    assert_ne!(reference.old_in_use, 0);
    assert!(reference.tape_followed);
    assert_eq!(cursors, reference);
}

/// Twin: a copy that skips the move hook loses the lazy array's tape.
#[test]
fn sabotage_skipping_the_move_hook_loses_the_tape() {
    let _ = run(Arm::Cursors, 2);
    let reference = run(Arm::OldAllocators, 2);
    let sabotaged = run(Arm::SkipMoveHook, 2);
    assert!(reference.tape_followed);
    assert!(!sabotaged.tape_followed, "the twin must lose the tape");
    assert_ne!(sabotaged, reference);
}

/// Twin: a cursor that stays on the old block after a block change puts the
/// next small copy at an address the old allocator never used.
#[test]
fn sabotage_stale_cursor_after_a_block_change_moves_copies() {
    let _ = run(Arm::Cursors, 2);
    let reference = run(Arm::OldAllocators, 2);
    let sabotaged = run(Arm::StaleCursor, 2);
    assert_ne!(
        sabotaged.placements, reference.placements,
        "the twin must place copies elsewhere"
    );
}
