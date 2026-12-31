//! Young allocations with individually owned, non-moving backing: size picks
//! the storage, age picks the collection. A pointer-free leaf and a
//! pointer-bearing container share it; a minor traces a container's declared
//! slots like any young cell, and promotion re-remembers its young children.
//! Ownership lives in the existing Eden/old block vectors, never in a root list.
use super::region::Kind;
use super::*;

fn install(arena: &mut Arena, block: ArenaBlock) {
    // A leaf must never occupy the ordinary allocator's current tombstone.
    let current = arena.current;
    if let Some((_, slot)) = arena
        .blocks
        .iter_mut()
        .enumerate()
        .find(|(i, b)| *i != current && b.data.is_null())
    {
        *slot = block;
    } else {
        arena.blocks.push(block);
    }
}

#[cfg(debug_assertions)]
fn young_large_in_use_bytes_walked() -> usize {
    ARENA.with(|arena| unsafe {
        (&*arena.get())
            .blocks
            .iter()
            .filter(|b| !b.data.is_null() && b.extent_kind == Kind::LargeObject)
            .map(|b| b.offset)
            .sum()
    })
}

#[inline]
pub(crate) fn young_large_in_use_bytes() -> usize {
    // SAFETY: this thread's own nursery arena, read only.
    let bytes = unsafe { (*hot_arena()).young_large_bytes };
    #[cfg(debug_assertions)]
    debug_assert_eq!(
        bytes,
        young_large_in_use_bytes_walked(),
        "young leaf accounting drifted from the block walk"
    );
    bytes
}

/// The nursery budget includes large ownership. The copying/reset quantity
/// excludes it, so it cannot skew small-object survival or survivor influx.
pub(crate) fn moving_from_space_in_use_bytes() -> usize {
    super::stats::copying_from_space_in_use_bytes()
}

/// The one exact test that `addr` is the user address of a live dedicated
/// young leaf: a young-large extent holds exactly one cell whose header sits
/// at the extent base, so the address must be `base + GC_HEADER_SIZE`. An
/// interior address of a leaf (payload bytes that merely look like a pointer)
/// is rejected, so no payload byte is ever mistaken for a header.
#[inline]
pub(crate) fn exact_young_leaf_header(addr: usize) -> Option<*mut crate::gc::GcHeader> {
    let (space, base, _, large) = classify_heap_storage_in_range(addr)?;
    (large
        && matches!(space, HeapSpace::NurseryEden)
        && base.checked_add(crate::gc::GC_HEADER_SIZE) == Some(addr))
    .then_some(base as *mut crate::gc::GcHeader)
}

/// Is `addr` the user address of a young large owner (leaf or container)?
/// The value test runs first, so an ordinary address pays no lookup.
#[inline]
pub(crate) fn is_young_large_owner(addr: usize) -> bool {
    addr & (GENERATION_PAGE_SIZE - 1) == crate::gc::GC_HEADER_SIZE
        && exact_young_leaf_header(addr).is_some()
}

#[inline]
#[cfg(test)]
pub(crate) fn is_large_storage(addr: usize) -> bool {
    classify_heap_storage_in_range(addr).is_some_and(|(_, _, _, large)| large)
}

unsafe fn header_is_leaf(header: *const crate::gc::GcHeader) -> bool {
    crate::gc::gc_type_info((*header).obj_type).is_some_and(|i| {
        i.pointer_free && i.rewrite_descriptor_kind == crate::gc::GcRewriteDescriptorKind::Leaf
    })
}

/// A sliced/non-moving sweep has already finalized its dead headers and cleared
/// survivor marks. Its snapshot and live verdict, never current arena contents,
/// select eligible owners; post-snapshot births remain young for the next cycle.
/// A sweep keeps the remembered set, so a promoted container's old->young
/// slots (a child born after the snapshot, a small child the full left young)
/// are remembered here directly.
pub(crate) fn finish_swept_young_large(
    snapshots: &[ArenaBlockSnapshot],
    live: &[bool],
) -> ArenaResetStats {
    if !crate::arena::BLOCKS {
        return Default::default();
    }
    // No young large block storage is published any more (`allocate` has no
    // caller), so no container reaches this visit.
    finish(Some(snapshots), Some(live), |_header| {})
}

fn finish(
    snapshots: Option<&[ArenaBlockSnapshot]>,
    live: Option<&[bool]>,
    mut promoted: impl FnMut(*mut crate::gc::GcHeader),
) -> ArenaResetStats {
    crate::gc::heap_generation::debug_assert_heap_change_open();
    let mut stats = ArenaResetStats::default();
    let mut containers: Vec<*mut crate::gc::GcHeader> = Vec::new();
    ARENA.with(|arena| unsafe {
        let arena = &mut *arena.get();
        for index in 0..arena.blocks.len() {
            let block = &arena.blocks[index];
            if block.data.is_null() || block.extent_kind != Kind::LargeObject {
                continue;
            }
            if let Some(snapshots) = snapshots
                && !snapshots.get(index).is_some_and(|s| {
                    s.data == block.data as usize
                        && s.size == block.size
                        && s.offset == block.offset
                })
            {
                continue;
            }
            let header = block.data.cast::<crate::gc::GcHeader>();
            let alive = live.map_or_else(
                || crate::gc::mark_state::is_marked_or_pinned(header),
                |v| v.get(index).copied().unwrap_or(false),
            );
            let mut block = std::mem::replace(
                &mut arena.blocks[index],
                ArenaBlock {
                    extent_kind: Kind::NurseryBlock,
                    data: std::ptr::null_mut(),
                    size: 0,
                    bump_end: 0,
                    offset: 0,
                    object_starts: super::BlockMeta::default(),
                    dead_cycles: 0,
                    old_free_holes: false,
                    pinned_summary: false,
                    idle_pages_discarded: false,
                },
            );
            let (base, size, used) = (block.data as usize, block.size, block.offset);
            arena.young_large_bytes = arena.young_large_bytes.saturating_sub(used);
            if alive {
                // The escape bit shares HAS_SURVIVED (0x40); it never outlives
                // the young generation of its leaf.
                (*header).gc_flags = ((*header).gc_flags | crate::gc::GC_FLAG_TENURED)
                    & !crate::gc::GC_FLAG_HAS_SURVIVED;
                super::page_meta::retag_block_space(
                    base,
                    size,
                    HeapGeneration::Old,
                    HeapSpace::Old,
                );
                super::page_meta::register_old_object_pages(base, used);
                super::block::old_gen_in_use_bytes_add(used);
                OLD_ARENA.with(|old| install(&mut *old.get(), block));
                if !header_is_leaf(header) {
                    containers.push(header);
                }
            } else {
                // A growth stub owns nothing: its layout and payload moved on.
                if live.is_none() && (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED == 0 {
                    crate::gc::finalize_dead_arena_payload(
                        header,
                        block.data.add(crate::gc::GC_HEADER_SIZE),
                        false,
                    );
                }
                // No old-page facts were invented for a young allocation.
                unregister_block_generation(base, size);
                block.clear_object_starts();
                let disposition = release_arena_block(block.data, size);
                ARENA_TOTAL_BYTES.with(|bytes| bytes.set(bytes.get().saturating_sub(size)));
                stats.reusable_bytes = stats.reusable_bytes.saturating_add(used);
                stats.record_block_release(size, disposition);
            }
        }
    });

    // No arena borrow is held while the promoted containers are visited.
    for header in containers {
        promoted(header);
    }
    stats
}

/// Capacity of a young dedicated whole-cell extent is not small-copying
/// runway. Old large extents, packed or whole-cell, are old data and stay
/// included. Membership and layout, rather than storage kind alone, prove that
/// one cell the young large space admits owns the whole block.
pub(crate) fn copying_capacity_bytes() -> usize {
    fn dedicated(blocks: &[ArenaBlock]) -> usize {
        blocks
            .iter()
            .filter(|b| {
                if b.data.is_null() || b.extent_kind != Kind::LargeObject || b.offset == 0 {
                    return false;
                }
                unsafe {
                    let h = &*b.data.cast::<crate::gc::GcHeader>();
                    h.size as usize == b.offset && crate::gc::young_large_storage_admits(h.obj_type)
                }
            })
            .map(|b| b.size)
            .sum()
    }
    // Young leaves only. The arena trigger's base is armed from the gross
    // total right after a nursery collection, when no young leaf remains
    // (each one has died or been promoted), so subtracting the young ones
    // leaves the base and this figure on one basis. A promoted leaf is old
    // data like any other old cell; excluding it too would postpone the
    // trigger by the whole standing large old set on every step.
    let leaves = ARENA.with(|a| unsafe { dedicated(&(*a.get()).blocks) });
    arena_total_bytes().saturating_sub(leaves)
}
