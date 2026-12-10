//! Tombstoned ordered deletes (#2831 semantics, O(1) cost).
//!
//! A delete no longer shifts survivors: the entry is holed in place, raw
//! entry indices stay stable, and compaction runs only when tombstones
//! outnumber live entries or the array must grow. These tests pin the
//! observable contract — insertion order, delete-then-re-add, lookup
//! correctness across holes, iterator hole-skips, the no-compaction
//! contract of the raw-indexed readers, and the exact epoch-based cursor
//! rebase across squeezes (single-hole, multi-hole, successive, and `clear`).

use super::*;

crate::perry_thread_local! {
    static FOREACH_DELETE_VISITS: std::cell::RefCell<Vec<(u64, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

extern "C" fn delete_current_map_entry(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    key: f64,
    collection: f64,
) -> f64 {
    FOREACH_DELETE_VISITS.with(|visits| visits.borrow_mut().push((key.to_bits(), value.to_bits())));
    let map = crate::value::js_nanbox_get_pointer(collection) as *mut MapHeader;
    js_map_delete(map, key);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

extern "C" fn delete_earlier_map_entry(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    key: f64,
    collection: f64,
) -> f64 {
    FOREACH_DELETE_VISITS.with(|visits| visits.borrow_mut().push((key.to_bits(), value.to_bits())));
    if key > 0.0 {
        let map = crate::value::js_nanbox_get_pointer(collection) as *mut MapHeader;
        js_map_delete(map, key - 1.0);
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn take_foreach_delete_visits() -> Vec<(f64, f64)> {
    FOREACH_DELETE_VISITS.with(|visits| {
        visits
            .borrow_mut()
            .drain(..)
            .map(|(key, value)| (f64::from_bits(key), f64::from_bits(value)))
            .collect()
    })
}

fn foreach_callback(info: *const crate::closure::JsFunctionInfo) -> f64 {
    FOREACH_DELETE_VISITS.with(|visits| visits.borrow_mut().clear());
    let callback = crate::closure::js_closure_alloc(info, 0);
    crate::value::js_nanbox_pointer(callback as i64)
}

#[test]
fn foreach_survives_delete_compaction_threshold() {
    let map = js_map_alloc(4);
    let expected = (0..20)
        .map(|key| (key as f64, (key * 10) as f64))
        .collect::<Vec<_>>();
    for &(key, value) in &expected {
        js_map_set(map, key, value);
    }
    js_map_foreach(
        map,
        foreach_callback(crate::fn_info!(delete_current_map_entry, 3)),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    assert_eq!(take_foreach_delete_visits(), expected);
    assert_eq!(js_map_size(map), 0);
    unsafe {
        assert_eq!(
            (*map).used,
            0,
            "the completed walk runs deferred compaction"
        )
    };

    let map = js_map_alloc(4);
    for &(key, value) in &expected {
        js_map_set(map, key, value);
    }
    js_map_foreach(
        map,
        foreach_callback(crate::fn_info!(delete_earlier_map_entry, 3)),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    assert_eq!(take_foreach_delete_visits(), expected);
    assert_eq!(js_map_size(map), 1);
}

#[test]
fn caught_throw_restores_map_foreach_compaction_state() {
    let map = js_map_alloc(4);
    let base = map_foreach_depth();
    let here = crate::exception::frame_mark();
    map_foreach_enter(map);
    assert!(map_foreach_is_active(map));
    // The restore of a landing pad in this frame's caller.
    map_foreach_unwind_to(here + 1);
    assert_eq!(map_foreach_depth(), base);
    assert!(!map_foreach_is_active(map));
}

#[test]
fn ordered_delete_preserves_order_and_lookup_across_holes() {
    let map = js_map_alloc(8);
    for k in [10.0f64, 20.0, 30.0, 40.0, 50.0] {
        js_map_set(map, k, k * 10.0);
    }

    assert_eq!(js_map_delete(map, 30.0), 1, "middle");
    assert_eq!(js_map_delete(map, 10.0), 1, "front");
    assert_eq!(js_map_delete(map, 50.0), 1, "back");
    unsafe {
        assert_eq!((*map).size, 2);
        assert!((*map).used >= 2, "holes may remain before compaction");
    }

    // Survivors resolve, deleted keys do not — through every lookup lane.
    assert_eq!(js_map_get(map, 20.0), 200.0);
    assert_eq!(js_map_get(map, 40.0), 400.0);
    for gone in [10.0f64, 30.0, 50.0] {
        assert_eq!(js_map_has(map, gone), 0, "{gone} was deleted");
    }

    // Delete-then-re-add appends at the end (#2831): iteration order is
    // 20, 40, 30 after re-adding 30.
    js_map_set(map, 30.0, 999.0);
    unsafe { compact_if_holey(map) };
    unsafe {
        let entries = entries_ptr(map);
        assert_eq!(ptr::read(entries), 20.0);
        assert_eq!(ptr::read(entries.add(2)), 40.0);
        assert_eq!(ptr::read(entries.add(4)), 30.0);
    }
    assert_eq!(js_map_get(map, 30.0), 999.0);
}

#[test]
fn emptying_a_map_stays_consistent_and_compacts() {
    let map = js_map_alloc(16);
    for i in 0..64 {
        js_map_set(map, i as f64, (i * 2) as f64);
    }
    for i in 0..64 {
        assert_eq!(js_map_delete(map, i as f64), 1, "key {i} deletes once");
        assert_eq!(js_map_delete(map, i as f64), 0, "and only once");
    }
    unsafe {
        assert_eq!((*map).size, 0);
        assert!(
            (*map).used < 64,
            "the tombstone threshold must have compacted at least once (used = {})",
            (*map).used
        );
    }
    for i in 0..64 {
        assert_eq!(js_map_has(map, i as f64), 0);
    }
    js_map_set(map, 7.0, 70.0);
    assert_eq!(
        js_map_get(map, 7.0),
        70.0,
        "the emptied map still accepts inserts"
    );
}

#[test]
fn raw_indexed_reads_never_compact_and_the_cursor_steps_over_holes() {
    let map = js_map_alloc(8);
    for k in [1.0f64, 2.0, 3.0] {
        js_map_set(map, k, k);
    }
    assert_eq!(js_map_delete(map, 2.0), 1);
    unsafe {
        assert_ne!((*map).used, (*map).size, "a hole is present");
    }
    // The RAW twins the for-of walkers use are plain bounded reads: raw
    // index 2 is still the THIRD key, the hole at 1 stays, and the layout is
    // untouched — the walkers' reads used to compact the whole map once per
    // observed hole.
    assert_eq!(js_map_entry_key_raw_at(map, 2), 3.0);
    assert_eq!(js_map_entry_value_raw_at(map, 2), 3.0);
    assert_eq!(
        js_map_entry_key_raw_at(map, 1).to_bits(),
        MAP_HOLE_KEY_BITS,
        "the raw twin exposes the hole — only the cursor ever reads it"
    );
    unsafe {
        assert_ne!(
            (*map).used,
            (*map).size,
            "the raw read left the layout alone"
        );
        assert_eq!(
            crate::map::map_compaction_epoch(map),
            0,
            "no squeeze happened"
        );
        // The hole is visible only to the cursor walker, which steps over it.
        assert_eq!(crate::map::map_cursor_next_raw(map, 0, 0), Some(0));
        assert_eq!(
            crate::map::map_cursor_next_raw(map, 1, 0),
            Some(2),
            "hole at 1 skipped"
        );
        assert_eq!(
            crate::map::map_cursor_next_raw(map, 3, 0),
            None,
            "extent exhausted"
        );
    }
    // The LIVE-index accessors (#9462 / #9504 — the array-like `map[i]` read,
    // console.table, collection equality) squeeze first so that live index 1
    // IS the third key and never a hole…
    assert_eq!(
        js_map_entry_key_at(map, 1),
        3.0,
        "live index 1 is the third key"
    );
    assert_eq!(js_map_entry_value_at(map, 1), 3.0);
    assert_eq!(
        js_map_entry_key_at(map, 2).to_bits(),
        crate::value::TAG_UNDEFINED,
        "past the live size is undefined, not a hole"
    );
    unsafe {
        assert_eq!(
            (*map).used,
            (*map).size,
            "the live accessor squeezed the hole"
        );
        assert_eq!(
            crate::map::map_compaction_epoch(map),
            1,
            "…and recorded it, so a cursor that was past the hole (raw 2, synced \
             at epoch 0) rebases onto the third key's new raw index 1"
        );
        assert_eq!(crate::map::map_cursor_next_raw(map, 2, 0), Some(1));
        assert_eq!(js_map_entry_key_raw_at(map, 1), 3.0);
    }
}

#[test]
fn cursor_rebases_exactly_across_a_multi_hole_compaction() {
    // 40 keys. A walk has yielded k0..k20 (cursor = 21) when the body deletes
    // exactly those 21 — holes now outnumber the 19 live entries, so the
    // delete path squeezes 21 holes below the cursor in ONE compaction. The
    // old key-based recovery read `cursor-1` and skipped 19 entries; the
    // rebase moves the cursor down by the removed count below it: 21 → 0.
    let map = js_map_alloc(64);
    for i in 0..40 {
        js_map_set(map, i as f64, i as f64);
    }
    let epoch0 = crate::map::map_compaction_epoch(map);
    for i in 0..=20 {
        assert_eq!(js_map_delete(map, i as f64), 1);
    }
    unsafe {
        assert_eq!((*map).used, (*map).size, "the delete path compacted");
    }
    assert_ne!(crate::map::map_compaction_epoch(map), epoch0);
    let next = unsafe { crate::map::map_cursor_next_raw(map, 21, epoch0) };
    assert_eq!(
        next,
        Some(0),
        "cursor 21 minus the 21 slots removed below it"
    );
    assert_eq!(
        js_map_entry_key_at(map, 0),
        21.0,
        "which is the true next key"
    );
    // A cursor already synchronised with the new epoch is not rebased again.
    let epoch1 = crate::map::map_compaction_epoch(map);
    assert_eq!(
        unsafe { crate::map::map_cursor_next_raw(map, 3, epoch1) },
        Some(3)
    );
}

#[test]
fn cursor_rebases_through_successive_squeezes_and_clear() {
    let map = js_map_alloc(64);
    for i in 0..40 {
        js_map_set(map, i as f64, i as f64);
    }
    let epoch0 = crate::map::map_compaction_epoch(map);
    // Squeeze 1 at the 21st delete (k0..k20 gone), squeeze 2 at the 32nd
    // (k21..k31 gone from the compacted layout: 8 live < 19 / 2). The cursor,
    // still at raw 21 with epoch0, must rebase through BOTH records in order.
    for i in 0..=31 {
        assert_eq!(js_map_delete(map, i as f64), 1);
    }
    unsafe {
        assert_eq!((*map).used, (*map).size);
        assert_eq!((*map).size, 8);
    }
    assert_eq!(
        unsafe { crate::map::map_cursor_next_raw(map, 21, epoch0) },
        Some(0)
    );
    assert_eq!(js_map_entry_key_at(map, 0), 32.0);
    // clear() during a walk discards the extent; a cursor then resumes at 0
    // and visits whatever is appended afterwards (the spec empties the
    // [[MapData]] list in place, so later adds are visited).
    let epoch1 = crate::map::map_compaction_epoch(map);
    js_map_clear(map);
    js_map_set(map, 100.0, 1.0);
    assert_eq!(
        unsafe { crate::map::map_cursor_next_raw(map, 5, epoch1) },
        Some(0)
    );
    assert_eq!(js_map_entry_key_at(map, 0), 100.0);
}

#[test]
fn a_fresh_map_at_a_reused_address_starts_without_history() {
    // A previous tenant's squeeze log must not rebase a new Map's cursor.
    let map = js_map_alloc(64);
    for i in 0..40 {
        js_map_set(map, i as f64, i as f64);
    }
    for i in 0..=20 {
        js_map_delete(map, i as f64);
    }
    assert_ne!(crate::map::map_compaction_epoch(map), 0);
    // Simulate address reuse: re-run the allocation-time reset on this
    // header and check a stale-epoch cursor is left alone.
    crate::map::test_reset_compaction_log_for(map);
    assert_eq!(
        unsafe { crate::map::map_cursor_next_raw(map, 5, 0) },
        Some(5)
    );
}

#[test]
fn iterator_skips_holes_and_survives_deleting_the_last_returned_key() {
    unsafe {
        let iter = crate::value::js_nanbox_pointer(
            crate::collection_iter_object::js_map_keys_iter_obj(map_with(&[1.0, 2.0, 3.0, 4.0])),
        );
        let key = |r: f64| {
            f64::from_bits(
                crate::object::js_object_get_field(
                    crate::value::js_nanbox_get_pointer(r) as *mut crate::object::ObjectHeader,
                    0,
                )
                .bits(),
            )
        };
        let done = |r: f64| {
            crate::value::JSValue::from_bits(
                crate::object::js_object_get_field(
                    crate::value::js_nanbox_get_pointer(r) as *mut crate::object::ObjectHeader,
                    1,
                )
                .bits(),
            )
            .as_bool()
        };
        let next = |iter: f64| crate::collection_iter_object::js_for_of_next(iter);

        let backing = iter_backing(iter);
        let r = next(iter);
        assert_eq!(key(r), 1.0);
        // Delete the key we just returned, and one ahead of the cursor.
        js_map_delete(backing, 1.0);
        js_map_delete(backing, 3.0);
        let r = next(iter);
        assert_eq!(key(r), 2.0, "hole at the cursor's resume point is skipped");
        let r = next(iter);
        assert_eq!(key(r), 4.0, "hole ahead of the cursor is skipped");
        assert!(done(next(iter)), "then exhausted");
    }
}

#[test]
fn clear_resets_the_extent() {
    let map = js_map_alloc(4);
    js_map_set(map, 1.0, 1.0);
    js_map_set(map, 2.0, 2.0);
    js_map_delete(map, 1.0);
    js_map_clear(map);
    unsafe {
        assert_eq!((*map).size, 0);
        assert_eq!((*map).used, 0);
    }
    js_map_set(map, 9.0, 90.0);
    assert_eq!(js_map_get(map, 9.0), 90.0);
}

fn map_with(keys: &[f64]) -> *mut MapHeader {
    let map = js_map_alloc(8);
    for &k in keys {
        js_map_set(map, k, k * 100.0);
    }
    map
}

unsafe fn iter_backing(iter: f64) -> *mut MapHeader {
    let obj = crate::value::js_nanbox_get_pointer(iter) as *mut crate::object::ObjectHeader;
    crate::value::js_nanbox_get_pointer(f64::from_bits(
        crate::object::js_object_get_field(obj, 0).bits(),
    )) as *mut MapHeader
}

#[test]
fn cursor_stays_exact_across_forty_squeezes_in_one_body() {
    // One loop body can force dozens of squeezes between two reads of a
    // cursor: here each delete+re-add pair is followed by an explicit squeeze
    // (the raw-indexed readers' `compact_if_holey`; the grow path itself now
    // squeezes only once a quarter of the buffer is holes).
    // History is budgeted by removed-index count, not record count, so all of
    // them are retained and the rebase stays exact.
    let map = js_map_alloc(64);
    for i in 0..64 {
        js_map_set(map, i as f64, i as f64);
    }
    unsafe {
        assert_eq!((*map).used, (*map).capacity, "premise: at capacity");
    }
    let epoch0 = crate::map::map_compaction_epoch(map);
    // The walk has yielded k0..k9 (cursor = 10). The body then deletes and
    // re-adds k0..k39: ten holes BELOW the cursor, thirty above, forty
    // squeezes in total.
    for i in 0..40 {
        assert_eq!(js_map_delete(map, i as f64), 1);
        js_map_set(map, i as f64, (i * 100) as f64);
        unsafe { compact_if_holey(map) };
    }
    let squeezes = crate::map::map_compaction_epoch(map).wrapping_sub(epoch0);
    assert!(
        squeezes >= 33,
        "premise: {squeezes} squeezes happened, need > 32"
    );
    unsafe {
        assert_eq!((*map).used, (*map).size);
    }
    // Every entry yielded so far (k0..k9) was deleted, so no live entry
    // remains below the old cursor: it rebases to 0, where the first
    // not-yet-visited live entry now sits — k40, because k10..k39 were
    // re-appended behind k40..k63 and behind the re-added k0..k9.
    assert_eq!(
        unsafe { crate::map::map_cursor_next_raw(map, 10, epoch0) },
        Some(0)
    );
    assert_eq!(js_map_entry_key_raw_at(map, 0), 40.0);
    // Live order is k40..k63, k0..k9, k10..k39 — the raw walk from the
    // rebased cursor sees exactly that.
    let mut order = Vec::new();
    let mut idx = 0u32;
    let epoch_now = crate::map::map_compaction_epoch(map);
    while let Some(i) = unsafe { crate::map::map_cursor_next_raw(map, idx, epoch_now) } {
        order.push(js_map_entry_key_raw_at(map, i));
        idx = i + 1;
    }
    let expected: Vec<f64> = (40..64).chain(0..40).map(|k| k as f64).collect();
    assert_eq!(order, expected);
}

#[test]
fn clear_truncates_the_squeeze_history() {
    let map = js_map_alloc(64);
    for i in 0..64 {
        js_map_set(map, i as f64, i as f64);
    }
    let epoch0 = crate::map::map_compaction_epoch(map);
    for i in 0..40 {
        js_map_delete(map, i as f64);
        js_map_set(map, i as f64, 0.0);
    }
    js_map_clear(map);
    js_map_set(map, 7.0, 7.0);
    // Whatever the cursor was, a clear rebases it to 0 — and the log behind
    // the clear record is gone, so this holds however many squeezes preceded
    // it.
    assert_eq!(
        unsafe { crate::map::map_cursor_next_raw(map, 10, epoch0) },
        Some(0)
    );
    assert_eq!(js_map_entry_key_raw_at(map, 0), 7.0);
}

extern "C" fn delete_earlier_then_live_read(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    key: f64,
    collection: f64,
) -> f64 {
    FOREACH_DELETE_VISITS.with(|visits| visits.borrow_mut().push((key.to_bits(), value.to_bits())));
    if key == 5.0 {
        let map = crate::value::js_nanbox_get_pointer(collection) as *mut MapHeader;
        js_map_delete(map, 1.0);
        js_map_delete(map, 2.0);
        // The array-like `map[0]` read: a LIVE-index accessor. It must answer
        // the live element without squeezing the layout under the walk.
        assert_eq!(js_map_entry_key_at(map, 0), 0.0, "live index 0 is key 0");
        assert_eq!(
            js_map_entry_key_at(map, 1),
            3.0,
            "live index 1 skips the two holes"
        );
        assert_eq!(js_map_entry_value_at(map, 1), 30.0);
        unsafe {
            assert_ne!(
                (*map).used,
                (*map).size,
                "the walk's raw layout was left alone"
            );
        }
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[test]
fn a_live_index_read_inside_foreach_defers_the_squeeze_and_skips_nothing() {
    // A callback that deletes already-visited entries and then reads `map[j]`
    // used to compact the entries under forEach's raw counter, shifting the
    // survivors below it: keys 6 and 7 were never visited.
    let map = js_map_alloc(32);
    let expected = (0..20)
        .map(|key| (key as f64, (key * 10) as f64))
        .collect::<Vec<_>>();
    for &(key, value) in &expected {
        js_map_set(map, key, value);
    }
    js_map_foreach(
        map,
        foreach_callback(crate::fn_info!(delete_earlier_then_live_read, 3)),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    assert_eq!(
        take_foreach_delete_visits(),
        expected,
        "every entry visited exactly once"
    );
    assert_eq!(js_map_size(map), 18);
    unsafe {
        assert_eq!(
            (*map).used,
            (*map).size,
            "the outermost walk's completion squeezed"
        );
    }
    // Outside a walk the accessor squeezes as before (#9504 contract).
    js_map_delete(map, 3.0);
    assert_eq!(js_map_entry_key_at(map, 1), 4.0);
    unsafe {
        assert_eq!((*map).used, (*map).size);
    }
}

// ---------------------------------------------------------------------------
// NUMIDX1: R-NUMIDX-HULL (O(1) range-table decision) and
// R-MAP-COMPACT-FRACTION (a squeeze reclaims a quarter of the buffer).
// ---------------------------------------------------------------------------

fn sparse_key(r: u64) -> f64 {
    (r * 7919 + 1_000_000_007) as f64
}

fn numkey(v: f64) -> NumericKey {
    NumericKey(v.to_bits())
}

/// Walk the map's live keys in insertion order through the raw cursor.
fn live_keys(map: *mut MapHeader) -> Vec<f64> {
    let mut out = Vec::new();
    let mut idx = 0u32;
    let epoch = crate::map::map_compaction_epoch(map);
    while let Some(i) = unsafe { crate::map::map_cursor_next_raw(map, idx, epoch) } {
        out.push(js_map_entry_key_raw_at(map, i));
        idx = i + 1;
    }
    out
}

#[test]
fn numidx_hull_widens_on_insert_never_narrows_on_remove_and_clear_resets_it() {
    let mut index = NumericIndex::new();
    assert!(index.int_lo > index.int_hi, "a new index has an empty hull");
    for r in 0..20u64 {
        index.insert(numkey(sparse_key(r)), r as u32);
    }
    assert!(
        index.dense.is_none(),
        "sparse keys never build a range table"
    );
    assert_eq!(
        (index.int_lo as f64, index.int_hi as f64),
        (sparse_key(0), sparse_key(19))
    );
    // Non-integer, negative and > u32 keys stay outside the hull.
    for (i, k) in [
        -3.0,
        4.5,
        f64::NAN,
        u32::MAX as f64 + 1.0,
        2f64.powi(53) + 2.0,
    ]
    .into_iter()
    .enumerate()
    {
        index.insert(numkey(k), 100 + i as u32);
    }
    assert_eq!(index.int_hi as f64, sparse_key(19));
    assert_eq!(index.remove(&numkey(sparse_key(19))), Some(19));
    assert_eq!(
        index.int_hi as f64,
        sparse_key(19),
        "remove keeps a superset hull"
    );
    assert_eq!(index.get(&numkey(sparse_key(19))), None);
    assert_eq!(index.get(&numkey(sparse_key(7))), Some(7));
    assert_eq!(index.get(&numkey(4.5)), Some(101));
    index.clear();
    assert!(index.int_lo > index.int_hi, "clear() resets the hull");
    assert_eq!(index.get(&numkey(sparse_key(7))), None);
}

#[test]
fn numidx_sparse_keys_insert_in_linear_total_time() {
    // Cost law: before the hull every insert of a key set that never forms a
    // range table rescanned every key (O(n^2): ~6e10 instructions here). With
    // the O(1) decision this is a plain hash-insert loop.
    let n = 150_000u64;
    let mut index = NumericIndex::new();
    for r in 0..n {
        index.insert(numkey(sparse_key(r)), r as u32);
    }
    assert!(index.dense.is_none());
    for r in (0..n).step_by(997) {
        assert_eq!(index.get(&numkey(sparse_key(r))), Some(r as u32));
    }
    assert_eq!(index.get(&numkey(sparse_key(n))), None);
}

#[test]
fn numidx_dense_run_builds_the_table_once_from_the_hull() {
    // A run starting at 1e6 builds the table at the 8th key.
    let mut index = NumericIndex::new();
    for k in 0..7u32 {
        index.insert(numkey((1_000_000 + k) as f64), k);
        assert!(index.dense.is_none());
    }
    index.insert(numkey(1_000_007.0), 7);
    let dense = index.dense.as_ref().expect("8 dense keys build the table");
    assert!(dense.base <= 1_000_000 && dense.base as usize + dense.slots.len() > 1_000_007);

    // Keys over [0, 4n) in a scattered order: the table forms once the count
    // reaches a quarter of the hull, and every lookup stays exact after.
    let cap = 5_000u32;
    let mut index = NumericIndex::new();
    let mut keys = Vec::new();
    let mut x = 12345u32;
    while keys.len() < cap as usize {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let k = (x >> 8) % (4 * cap);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    for (i, &k) in keys.iter().enumerate() {
        index.insert(numkey(k as f64), i as u32);
    }
    assert!(
        index.dense.is_some(),
        "a quarter-dense key set builds the table"
    );
    for (i, &k) in keys.iter().enumerate() {
        assert_eq!(index.get(&numkey(k as f64)), Some(i as u32));
    }
    // Remove then re-insert: lookups stay exact through the table.
    for (i, &k) in keys.iter().enumerate().step_by(3) {
        assert_eq!(index.remove(&numkey(k as f64)), Some(i as u32));
        assert_eq!(index.get(&numkey(k as f64)), None);
    }
    for (i, &k) in keys.iter().enumerate().step_by(3) {
        index.insert(numkey(k as f64), 50_000 + i as u32);
    }
    for (i, &k) in keys.iter().enumerate() {
        let want = if i % 3 == 0 {
            50_000 + i as u32
        } else {
            i as u32
        };
        assert_eq!(index.get(&numkey(k as f64)), Some(want));
    }
}

#[test]
fn numidx_stale_hull_only_postpones_a_build_and_rebuild_makes_it_exact() {
    // Delete-all resets the hull: a later dense run builds at 8 keys.
    let mut index = NumericIndex::new();
    index.insert(numkey(3_000_000_000.0), 0);
    assert_eq!(index.remove(&numkey(3_000_000_000.0)), Some(0));
    for k in 0..8u32 {
        index.insert(numkey(k as f64), k + 1);
    }
    assert!(
        index.dense.is_some(),
        "an emptied index starts a fresh hull"
    );

    // A far key removed while others remain keeps the hull wide: no table,
    // but every lookup is exact. The compaction rebuild (clear + re-insert of
    // the live keys) makes the hull exact again and the table forms.
    let mut index = NumericIndex::new();
    index.insert(numkey(5.0), 0);
    index.insert(numkey(3_000_000_000.0), 1);
    assert_eq!(index.remove(&numkey(3_000_000_000.0)), Some(1));
    for k in 6..40u32 {
        index.insert(numkey(k as f64), k);
    }
    assert!(
        index.dense.is_none(),
        "a stale-wide hull postpones the build"
    );
    assert_eq!(index.get(&numkey(5.0)), Some(0));
    assert_eq!(index.get(&numkey(3_000_000_000.0)), None);
    for k in 6..40u32 {
        assert_eq!(index.get(&numkey(k as f64)), Some(k));
    }
    let live: Vec<(f64, u32)> = std::iter::once((5.0, 0))
        .chain((6..40u32).map(|k| (k as f64, k)))
        .collect();
    index.clear();
    for &(k, e) in &live {
        index.insert(numkey(k), e);
    }
    assert!(
        index.dense.is_some(),
        "the rebuild's exact hull builds the table"
    );
    for &(k, e) in &live {
        assert_eq!(index.get(&numkey(k)), Some(e));
    }
}

#[test]
fn map_churn_at_fixed_cap_squeezes_a_constant_fraction() {
    // LRU churn just under a power of two (1000 of 1024) for 10x the cap:
    // the old law squeezed every 24 inserts (~415 squeezes); each squeeze must
    // now reclaim a quarter of the buffer, so the count is O(ops / capacity).
    for &(cap, sparse) in &[(1000u64, false), (1000, true), (16_000, false)] {
        let map = js_map_alloc(4);
        let key = |r: u64| if sparse { sparse_key(r) } else { r as f64 };
        let mut model = std::collections::VecDeque::new();
        for r in 0..cap {
            js_map_set(map, key(r), r as f64);
            model.push_back(r);
        }
        let epoch0 = crate::map::map_compaction_epoch(map);
        let ops = 10 * cap;
        let mut max_capacity = 0;
        for r in cap..cap + ops {
            let old = model.pop_front().unwrap();
            assert_eq!(js_map_delete(map, key(old)), 1);
            js_map_set(map, key(r), r as f64);
            model.push_back(r);
            max_capacity = max_capacity.max(unsafe { (*map).capacity });
        }
        let squeezes = crate::map::map_compaction_epoch(map).wrapping_sub(epoch0) as u64;
        assert!(
            squeezes <= 4 * ops / max_capacity as u64 + 2,
            "cap {cap} sparse {sparse}: {squeezes} squeezes for {ops} ops at capacity {max_capacity}"
        );
        assert!(
            (max_capacity as u64) <= 2 * (4 * cap / 3).next_power_of_two(),
            "cap {cap}: buffer grew to {max_capacity}"
        );
        assert_eq!(js_map_size(map), cap as u32);
        let want: Vec<f64> = model.iter().map(|&r| key(r)).collect();
        assert_eq!(live_keys(map), want, "insertion order survives the churn");
        for &r in model.iter().step_by(97) {
            assert_eq!(js_map_get(map, key(r)), r as f64);
        }
        assert_eq!(js_map_has(map, key(cap - 1)), 0);
    }
}

#[test]
fn map_set_delete_reset_order_across_growth_through_many_powers_of_two() {
    // Interleaved set / delete / re-set of the same key: a re-set after a
    // delete appends at the end; an overwrite keeps its place. Grows from 4
    // to 2^17 slots.
    let map = js_map_alloc(4);
    let mut model: Vec<(f64, f64)> = Vec::new();
    for k in 0..100_000u32 {
        let key = k as f64;
        js_map_set(map, key, 1.0);
        model.push((key, 1.0));
        if k % 7 == 3 {
            // delete then re-set: moves to the end
            assert_eq!(js_map_delete(map, key), 1);
            js_map_set(map, key, 2.0);
            model.retain(|e| e.0 != key);
            model.push((key, 2.0));
        }
        if k % 11 == 5 && k > 20 {
            // overwrite an older key: keeps its place
            let old = (k - 20) as f64;
            js_map_set(map, old, 3.0);
            if let Some(e) = model.iter_mut().find(|e| e.0 == old) {
                e.1 = 3.0;
            }
        }
    }
    let want: Vec<f64> = model.iter().map(|e| e.0).collect();
    assert_eq!(live_keys(map), want);
    for &(k, v) in model.iter().step_by(31) {
        assert_eq!(js_map_get(map, k), v);
    }
}

#[test]
fn live_cursor_sees_later_adds_and_skips_deletes_across_doubling_and_squeeze() {
    let map = js_map_alloc(64);
    for i in 0..64 {
        js_map_set(map, i as f64, i as f64);
    }
    // The walk has yielded k0..k9 (cursor 10).
    let epoch0 = crate::map::map_compaction_epoch(map);
    let cap0 = unsafe { (*map).capacity };
    for i in 0..20 {
        assert_eq!(js_map_delete(map, i as f64), 1);
    }
    for i in 30..33 {
        assert_eq!(js_map_delete(map, i as f64), 1);
    }
    for i in 100..200 {
        js_map_set(map, i as f64, i as f64);
    }
    assert!(
        unsafe { (*map).capacity } > cap0,
        "premise: the buffer doubled"
    );
    let mut seen = Vec::new();
    let mut idx = unsafe { crate::map::map_cursor_next_raw(map, 10, epoch0) };
    let epoch_now = crate::map::map_compaction_epoch(map);
    while let Some(i) = idx {
        seen.push(js_map_entry_key_raw_at(map, i));
        idx = unsafe { crate::map::map_cursor_next_raw(map, i + 1, epoch_now) };
    }
    let want: Vec<f64> = (20..30)
        .chain(33..64)
        .chain(100..200)
        .map(|k| k as f64)
        .collect();
    assert_eq!(seen, want);
}

// ---- R-ITER-FIRST-LIVE: raw-index walks start past the leading tombstones.

/// Live keys in raw order, walked the way the iterator objects walk.
fn raw_walk_keys(map: *mut MapHeader) -> Vec<f64> {
    let epoch = crate::map::map_compaction_epoch(map);
    let mut out = Vec::new();
    let mut idx = 0u32;
    while let Some(i) = unsafe { crate::map::map_cursor_next_raw(map, idx, epoch) } {
        out.push(js_map_entry_key_raw_at(map, i));
        idx = i + 1;
    }
    out
}

#[test]
fn first_live_steps_over_front_tombstones_only() {
    let map = js_map_alloc(64);
    for i in 0..64 {
        js_map_set(map, i as f64, i as f64);
    }
    let epoch0 = crate::map::map_compaction_epoch(map);
    for i in 0..10 {
        js_map_delete(map, i as f64);
    }
    unsafe {
        assert_eq!((*map).first_live, 10);
        assert_eq!((*map).used, 64, "premise: no squeeze yet");
    }
    // A hole behind the first live entry does not move it.
    js_map_delete(map, 20.0);
    unsafe { assert_eq!((*map).first_live, 10) };
    // Deleting 10..19 reaches the hole at 20: first_live lands on 21.
    for i in 10..20 {
        js_map_delete(map, i as f64);
    }
    unsafe {
        assert_eq!((*map).first_live, 21);
        assert_eq!((*map).used, 64, "premise: no squeeze yet");
        assert_eq!(crate::map::map_compaction_epoch(map), epoch0);
    }
    // A fresh cursor at 0 lands on the first live entry; one that started
    // earlier (cursor 3, same epoch) does too.
    assert_eq!(
        unsafe { crate::map::map_cursor_next_raw(map, 0, epoch0) },
        Some(21)
    );
    assert_eq!(
        unsafe { crate::map::map_cursor_next_raw(map, 3, epoch0) },
        Some(21)
    );
    // delete-then-re-add goes to the end; order is insertion order.
    js_map_set(map, 5.0, 55.0);
    let expected: Vec<f64> = (21..64)
        .chain(std::iter::once(5))
        .map(|k| k as f64)
        .collect();
    assert_eq!(raw_walk_keys(map), expected);
    // A squeeze resets first_live: everything is live again from raw 0.
    unsafe { compact_if_holey(map) };
    unsafe { assert_eq!((*map).first_live, 0) };
    assert_eq!(raw_walk_keys(map), expected);
    // Delete everything: first_live runs to the extent; an append is found.
    js_map_clear(map);
    unsafe { assert_eq!((*map).first_live, 0) };
    js_map_set(map, 7.0, 7.0);
    assert_eq!(raw_walk_keys(map), vec![7.0]);
}

#[test]
fn first_live_delete_oldest_churn_yields_insertion_order() {
    // m.set(k, v); if (m.size > C) m.delete(m.keys().next().value)
    let map = js_map_alloc(8);
    const C: usize = 1000;
    let mut oldest = 0usize;
    for i in 0..20 * C {
        js_map_set(map, i as f64, i as f64);
        if unsafe { (*map).size } as usize > C {
            let epoch = crate::map::map_compaction_epoch(map);
            let idx = unsafe { crate::map::map_cursor_next_raw(map, 0, epoch) }.unwrap();
            // The first live entry is where the walk starts: no rescan.
            assert_eq!(idx, unsafe { (*map).first_live });
            let key = js_map_entry_key_raw_at(map, idx);
            assert_eq!(key, oldest as f64, "step {i}");
            assert_eq!(js_map_delete(map, key), 1);
            oldest += 1;
        }
    }
    assert_eq!(unsafe { (*map).size } as usize, C);
    let expected: Vec<f64> = (19 * C..20 * C).map(|k| k as f64).collect();
    assert_eq!(raw_walk_keys(map), expected);
}

#[test]
fn first_live_with_a_live_iterator_across_a_squeeze() {
    let map = js_map_alloc(64);
    for i in 0..64 {
        js_map_set(map, i as f64, i as f64);
    }
    // An iterator has yielded k0..k29: cursor 30 at epoch0.
    let epoch0 = crate::map::map_compaction_epoch(map);
    for i in 0..30 {
        js_map_delete(map, i as f64);
    }
    unsafe {
        assert_eq!((*map).first_live, 30);
        assert_eq!((*map).used, 64, "premise: no squeeze yet");
    }
    assert_eq!(
        unsafe { crate::map::map_cursor_next_raw(map, 30, epoch0) },
        Some(30)
    );
    // Deleting k30..k32 crosses size < used/2 and squeezes.
    for i in 30..33 {
        js_map_delete(map, i as f64);
    }
    unsafe {
        assert_eq!((*map).used, (*map).size, "premise: squeezed");
        assert_eq!((*map).first_live, 0);
    }
    // The old cursor rebases onto k33, the first entry it has not visited.
    let idx = unsafe { crate::map::map_cursor_next_raw(map, 30, epoch0) }.unwrap();
    assert_eq!(js_map_entry_key_raw_at(map, idx), 33.0);
}

#[test]
fn first_live_delete_during_walk_visits_each_live_entry_once() {
    let map = js_map_alloc(64);
    for i in 0..48 {
        js_map_set(map, i as f64, i as f64);
    }
    // Walk; at each yielded key delete it and the key after it, and append
    // one new key while the extent is small: appended keys are visited.
    // Iterator protocol: next() syncs the epoch, records cursor = idx + 1;
    // the user code then mutates.
    let mut seen = Vec::new();
    let mut cursor = 0u32;
    let mut epoch = crate::map::map_compaction_epoch(map);
    let mut next_new = 1000.0;
    while let Some(i) = unsafe { crate::map::map_cursor_next_raw(map, cursor, epoch) } {
        epoch = crate::map::map_compaction_epoch(map);
        cursor = i + 1;
        let key = js_map_entry_key_raw_at(map, i);
        seen.push(key);
        js_map_delete(map, key);
        js_map_delete(map, key + 1.0);
        if next_new < 1004.0 {
            js_map_set(map, next_new, 0.0);
            next_new += 1.0;
        }
    }
    let mut expected: Vec<f64> = (0..48).step_by(2).map(|k| k as f64).collect();
    // 1000 deletes 1001, 1002 deletes 1003.
    expected.extend([1000.0, 1002.0]);
    assert_eq!(seen, expected);
    assert_eq!(unsafe { (*map).size }, 0);
}
