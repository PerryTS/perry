//! The batched old-object page unregister must be indistinguishable from the
//! per-object remover it replaces on the full sweep's hot path.
//!
//! Both are driven over the SAME population in one fresh arena: remove a subset
//! one object at a time and snapshot, restore the subset, remove it again in
//! one batch and snapshot, then require the two snapshots to be identical --
//! page membership as walked, and every touched page's metadata. The subset
//! mixes page-spanning objects, fully emptied pages and partial pages, because
//! those are the three shapes the grouping and the per-page reset/refresh
//! have to get right.

use super::page_meta::{
    GENERATION_PAGE_SIZE, OldPageMeta, old_arena_walk_objects_on_pages, old_object_page_overlaps,
    old_page_meta_for_tests, register_old_object_pages, unregister_old_object_pages,
    unregister_old_objects_batch,
};
use super::tests::old_header_and_size as header_and_size;
use super::*;
use crate::gc::GC_TYPE_STRING;

type Snapshot = (Vec<usize>, Vec<(usize, Option<OldPageMeta>)>);

fn snapshot(pages: &[usize]) -> Snapshot {
    let mut set = crate::fast_hash::new_ptr_hash_set();
    for &page in pages {
        set.insert(page);
    }
    let mut members = Vec::new();
    old_arena_walk_objects_on_pages(&set, |header| members.push(header as usize));
    members.sort_unstable();
    let metas = pages
        .iter()
        .map(|&page| (page, old_page_meta_for_tests(page)))
        .collect();
    (members, metas)
}
