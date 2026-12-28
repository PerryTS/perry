//! Fast bump allocator for short-lived objects
//!
//! Uses thread-local bump allocation for fast object creation.
//! Objects allocated here are not individually freed - the entire arena
//! can be reset at once (e.g., at end of program or during GC).

pub(crate) use std::cell::{Cell, RefCell, UnsafeCell};
pub(crate) use std::collections::hash_map::Entry;

#[cfg(perry_gc_instruments)]
pub(crate) mod alloc_life;
pub(crate) mod alloc_sample;
mod allocators;
mod block;
mod copy_bump;
pub(crate) use block::discard_dead_payload_pages;
mod construction;
mod from_space;
#[cfg(test)]
pub(crate) fn young_in_use_bytes() -> usize {
    from_space::copying_from_space_in_use_bytes() + young_large::young_large_in_use_bytes()
}
/// Dead strings until the young generation holds one block: what a nursery
/// minor needs before the whole-arena trigger will schedule one (#9839).
/// Headed objects, because heap walks read every cell of a young block.
#[cfg(test)]
pub(crate) fn fill_one_young_block() {
    const BYTES: usize = 8 * 1024;
    while from_space::copying_from_space_in_use_bytes() < BLOCK_SIZE {
        let p = arena_alloc_gc(BYTES, 8, crate::gc::GC_TYPE_STRING);
        // SAFETY: a fresh `BYTES`-byte payload; zero is an empty string.
        unsafe { p.write_bytes(0, BYTES) };
    }
}
mod young_large;
pub(crate) use from_space::copying_from_space_in_use_bytes_and_leaf_free;
pub(crate) use young_large::{
    copying_capacity_bytes, exact_young_leaf_header, finish_copied_young_large,
    finish_swept_young_large, for_each_young_small_header, is_large_storage, is_young_large_owner,
    moving_from_space_in_use_bytes, young_large_containers_exist, young_large_in_use_bytes,
    young_leaf_headers,
};
mod region;
pub(crate) use construction::ConstructionBatch;
mod inline;
pub(crate) mod layarea;
mod page_meta;
pub(crate) use page_meta::GENERATION_PAGE_SIZE;
mod pinned;
pub(crate) use pinned::{collect_pinned_arena_headers, note_pinned_arena_header};
/// #11842: record, poison and protect what the non-moving sweeps free.
mod old_sweep_quarantine;
mod owned_stores;
pub(crate) use owned_stores::{
    finalize_dead_copied_minor_from_space_owned_stores, note_owned_store_copied,
    note_young_owned_store, young_owned_stores_may_exist,
};
/// #7742: whole-block in-place promotion of a (near-)fully-live young
/// generation, in place of object-by-object evacuation.
mod promote;
/// #7154 tooling: from-space quarantine + poison + `mprotect` so a stale
/// pointer faults at the instruction that used it. Default-off.
mod quarantine;
pub(crate) use old_sweep_quarantine::{
    note_sweep_started, old_sweep_quarantine_enabled, retire_swept_object, RetiredKind,
};
#[cfg(test)]
pub(crate) use old_sweep_quarantine::{old_sweep_quarantine_stats, OldSweepProtectionGuard};
mod remembered_slots;
pub(crate) use remembered_slots::*;
mod mark_bits;
pub(crate) use mark_bits::*;
mod reset;
mod stats;
/// #11471: thread-exit release of process-global address-keyed tables.
pub mod thread_exit;
mod walk;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_alloc_fast;
#[cfg(all(test, perry_gc_instruments))]
mod tests_alloc_sample;
#[cfg(test)]
mod tests_batch_unregister;
#[cfg(test)]
mod tests_inline_state;
#[cfg(test)]
mod tests_page_meta_audit;
#[cfg(test)]
mod tests_page_walk;
#[cfg(test)]
mod tests_promoted_runs;

#[cfg(test)]
pub(crate) use copy_bump::sabotage as copy_bump_sabotage;
pub(crate) use copy_bump::{
    old_arena_cell, old_bump, old_note_extent_copy, SurvivorCursor, COPY_BUMP_LARGE,
};

// Cross-sibling shared types/thread-locals (used by sibling modules via
// `use super::*;`). These are not part of the crate-public surface
// individually; the public re-exports below are explicit and named.
pub(crate) use allocators::{
    inactive_survivor_index, with_survivor_arena, with_survivor_arena_mut,
};
#[cfg(test)]
pub(crate) use block::old_gen_in_use_bytes_slot_index;
pub(crate) use block::{
    advance_block_pool_reuse_window, arena_cell_alloc, arena_cell_try_alloc_current, bump_end_for,
    drain_block_pool_if_requested, new_object_start_bitmap, old_gen_in_use_bytes_sub,
    release_arena_block, request_block_pool_drain, Arena, ArenaBlock, ArenaBlockRelease,
    ACTIVE_SURVIVOR, ARENA, ARENA_TOTAL_BYTES, BLOCK_SIZE, FRESH_GENERAL_BLOCK_MIN_USED_BYTES,
    INLINE_STATE, LONGLIVED_ARENA, OBJECT_START_SHIFT, OLD_ARENA, OLD_GEN_IN_USE_BYTES,
    SURVIVOR_ARENA_0, SURVIVOR_ARENA_1,
};
/// #7469 hot-TLS plumbing — see `crate::tls_hot`. The `*_hot_addr` half is
/// consumed by `tls_hot::fill`; the `hot_*` half is the cached accessor the
/// allocation path uses instead of a per-access `_tlv_get_addr`.
pub(crate) use block::{arena_hot_addr, hot_arena, hot_inline_state, inline_state_hot_addr};
#[cfg(test)]
#[cfg(test)]
pub(crate) use block::{
    block_pool_bytes_for_test, block_pool_explicit_drained_bytes_for_test, block_pool_put,
    force_next_block_alloc_failure, gc_trigger_arena_borrow_depth, gc_trigger_arena_calls,
    reset_gc_trigger_arena_probe,
};
#[cfg(test)]
pub(crate) use page_meta::unregister_old_block_pages;
pub(crate) use page_meta::{
    address_span_overlaps_pages, defer_old_object_page_registration,
    defer_promoted_old_object_page_registration, page_class_table_report,
    register_block_space_with_object_starts, register_old_object_pages, shrink_page_tables,
    unregister_block_generation, unregister_old_block_range, OLD_GEN_RECLAIM_POOLED_BYTES,
    OLD_GEN_RECLAIM_RETURNED_BYTES, OLD_GEN_RECLAIM_REUSABLE_BYTES,
};
pub(crate) use page_meta::{page_generation_cache_hot_addr, page_generations_hot_addr};
// `PERRY_GC_CENSUS` accessors (gc/census.rs).
pub(crate) use block::block_pool_bytes;
pub(crate) use page_meta::page_meta_census;
pub(crate) use region::contains as region_contains;
#[cfg(target_os = "linux")]
pub(crate) use region::reservation::classify as region_classify;
#[cfg(target_os = "linux")]
pub(crate) use region::reservation::cell_extent_end as region_cell_extent_end;
#[cfg(target_os = "linux")]
pub(crate) use region::reservation::{map_paged, paged_span, unmap_paged};
pub(crate) use stats::arena_free_list_bytes;
pub(crate) use walk::arena_space_census;

// --- Public API (explicit named re-exports) ---

// inline.rs
pub use inline::{
    arena_start_fresh_general_block, js_inline_arena_slow_alloc, js_inline_arena_state,
    sync_inline_arena_state, InlineArenaState,
};

// allocators.rs
pub use allocators::{
    arena_alloc, arena_alloc_gc, arena_alloc_gc_longlived, arena_alloc_gc_old,
    arena_alloc_longlived, arena_alloc_old, js_arena_alloc,
};
pub(crate) use allocators::{
    arena_alloc_gc_collecting_holder, arena_alloc_gc_large_young_no_collect,
    arena_alloc_gc_no_collect, arena_alloc_gc_object_word_offering,
    arena_alloc_gc_old_born_tenured, arena_alloc_gc_old_excluding_pages, arena_alloc_gc_promoted,
    arena_alloc_gc_realmless, arena_alloc_gc_survivor, try_bump_young_object,
};

// walk.rs
#[cfg(test)]
pub(crate) use allocators::YOUNG_LARGE_BIRTH_COLOUR_SABOTAGED;
#[cfg(any(perry_diagnostics, test))]
pub(crate) use walk::ArenaRegionTelemetry;
#[cfg(test)]
pub(crate) use walk::LARGE_EXTENT_HOLES_SABOTAGED;
pub use walk::{
    arena_block_count, arena_in_use_bytes, arena_total_bytes, arena_walk_objects,
    arena_walk_objects_addr_sorted, arena_walk_objects_filtered,
    arena_walk_objects_with_block_index, general_block_count, longlived_end,
    old_arena_walk_objects, ArenaResetStats,
};
pub(crate) use walk::{
    arena_block_snapshots, arena_index_bases, arena_telemetry_snapshot, clear_cycle_tams,
    for_each_header_born_after, for_each_young_region_header, general_block_in_recent_window,
    general_block_sizes, nursery_tenured_bytes, old_arena_walk_all_headers_listing_holes,
    old_bytes_above_tams, young_allocation_census, young_into_minor, young_out_of_cycle,
    young_turned_old_live, ArenaBlockSnapshot, ArenaIndexBases, ArenaObjectCursor,
    ArenaObjectCursorBuilder, ArenaTelemetrySnapshot, ArenaWalkOrder,
};
#[cfg(test)]
pub(crate) use walk::{old_arena_block_for_test, old_arena_note_listed_hole_for_test};
#[cfg(test)]
pub(crate) use walk::{young_judged_for_tests, YOUNG_CLEAN_END_SABOTAGED};

// reset.rs
pub(crate) use reset::{
    active_survivor_block_index_range, block_in_copying_from_space,
    copying_active_survivor_in_use_bytes, copying_from_space_in_use_bytes,
    copying_prepare_to_space, copying_reset_from_spaces_and_flip,
    discard_previously_idle_eden_pages, old_arena_reclaim_dead_blocks,
    old_arena_reclaim_selected_dead_blocks, survivor_arena_reclaim_dead_blocks,
    survivor_block_index_range, ArenaResetEmptyBlocksState, OldArenaReclaimDeadBlocksState,
    SurvivorArenaReclaimDeadBlocksState,
};
pub use reset::{arena_reset_all_blocks_to_zero, arena_reset_empty_blocks};

// promote.rs (#7742 whole-block in-place promotion)
#[cfg(debug_assertions)]
pub(crate) use promote::young_in_use_bytes_after_retag;
pub(crate) use promote::{
    finish_in_place_promotion, mip_report_at_exit, mip_verify_note,
    retag_young_for_in_place_promotion, undo_in_place_promotion_retag,
    InPlacePromotion, InPlacePromotionStats, PromotionLiveness,
};

// quarantine.rs (#7154 from-space protection; default-off)
#[cfg(feature = "gc-test-hooks")]
pub use quarantine::gc_collect_minor_poisoning_from_space;
pub(crate) use quarantine::{copying_quarantine_from_spaces_and_flip, protect_fromspace_enabled};
#[cfg(test)]
pub(crate) use quarantine::{
    parse_protection_mode, parse_quarantine_depth, quarantine_depth, FromSpaceProtection,
    ProtectionModeGuard, QUARANTINE_POISON_OBJ_TYPE, QUARANTINE_POISON_WORD,
};
pub use quarantine::{quarantine_stats, QuarantineStats};

// stats.rs
#[cfg(perry_gc_instruments)]
pub(crate) use stats::allocation_totals_by_arena;
pub(crate) use stats::{active_survivor_space, allocation_totals, inactive_survivor_space};
pub use stats::{
    arena_live_allocated_bytes, js_arena_stats, longlived_in_use_bytes, old_gen_in_use_bytes,
    pointer_in_nursery, pointer_in_old_gen,
};
pub(crate) use stats::{arena_live_from_space_bytes, record_arena_live_census};
#[cfg(test)]
pub(crate) use stats::{old_gen_in_use_bytes_recomputed, old_gen_in_use_bytes_resync};

// page_meta.rs (public + pub(crate) classification/page-meta API)
pub(crate) use page_meta::{
    arena_header_is_object_start, arena_object_start_at_or_below, classify_heap_generation,
    classify_heap_space, classify_heap_space_in_range, classify_heap_storage_in_range,
    classify_heap_storage_in_range_by, classify_region_ownership, classify_small_block_space_by,
    generation_page_for_addr, materialize_promoted_page_runs_for_object,
    old_arena_block_range_index, old_arena_movable_block_ranges,
    old_arena_page_index_remove_object, old_arena_source_blocks_for_pages,
    old_arena_walk_objects_on_pages, old_object_page_overlaps, old_object_single_page,
    old_page_account_became_never_move, old_page_account_swept_object,
    old_page_account_swept_tally, old_page_meta_snapshot, old_page_summary,
    old_pages_begin_gc_cycle, old_pages_begin_minor_in_open_full, old_pages_reset_sweep_accounting,
    record_arena_object_start, uniform_heap_generation, unregister_old_object_pages,
    unregister_old_objects_batch, HeapGeneration, HeapSpace, OldArenaSourceBlockSelection,
    OldPageMeta, OldPageSummary, OldPageSweepTally, RegionOwnership,
};

#[cfg(test)]
pub(crate) use page_meta::{
    deferred_old_page_registrations_len, generation_page_base,
    old_arena_page_index_clear_for_tests, old_page_meta_for_tests,
    old_page_meta_snapshot_calls_for_tests, pending_promoted_page_runs, promoted_page_run_pending,
    register_block_space, register_promoted_page_run, reset_old_page_meta_snapshot_calls_for_tests,
    DEFERRED_OLD_PAGE_REGISTRATION_CAP, GENERATION_CLASS_SHIFT,
};

#[cfg(test)]
pub(crate) use page_meta::old_arena_block_ranges;

#[cfg(test)]
pub(crate) use region::new_test_block_backing;
#[cfg(test)]
pub(crate) use region::release_test_block_backing;

pub(crate) use inline::refresh_inline_allocation_limit;
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) use region::reservation::{
    for_each_mapped as snap_reservation_regions, payload_bounds as snap_reservation_bounds,
};
