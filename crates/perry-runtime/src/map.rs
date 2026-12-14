//! Map representation for Perry
//!
//! Maps are arena-allocated GC objects.
//! The entries array is separately allocated and can be reallocated
//! without changing the MapHeader address between GC moves.

use crate::string::StringHeader;
use std::alloc::Layout;
use std::hash::{Hash, Hasher};
use std::ptr;

/// Must match value.rs TAG_UNDEFINED
const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

/// Backing Maps whose `forEach` raw-entry walk is currently active. A
/// compaction would move entries behind those cursors (#9082).
///
/// A field of the per-thread record of frame-marked stacks
/// ([`crate::exception::marks::CatchStacks`]).
static MAP_FOREACH_STACK: crate::exception::marks::CatchStackKey<usize> =
    crate::exception::marks::CatchStackKey::new(|stacks| &stacks.map_foreach);

#[inline]
fn map_foreach_is_active(map: *const MapHeader) -> bool {
    let addr = map as usize;
    MAP_FOREACH_STACK.with(|stack| stack.borrow().contains(&addr))
}

/// Open a walk owned by the calling frame (`#[inline(always)]`: the frame
/// mark must be read in the walk's owner).
#[inline(always)]
fn map_foreach_enter(map: *const MapHeader) {
    map_foreach_enter_at(crate::exception::frame_mark(), map);
}

fn map_foreach_enter_at(mark: usize, map: *const MapHeader) {
    MAP_FOREACH_STACK.with(|stack| stack.borrow_mut().push(mark, map as usize));
}

/// Pop one completed walk. Returns true when this was the outermost walk of
/// this Map, at which point deferred compaction is safe again.
fn map_foreach_leave(map: *const MapHeader) -> bool {
    let addr = map as usize;
    MAP_FOREACH_STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        let popped = stack.pop();
        debug_assert_eq!(popped, Some(addr));
        !stack.contains(&addr)
    })
}

/// Landing pad at stack pointer `sp`: abandoned walks no longer inhibit
/// compaction (#9082).
pub(crate) fn map_foreach_unwind_to(sp: usize) {
    MAP_FOREACH_STACK.with(|stack| {
        stack.borrow_mut().unwind_to(sp);
    });
}

#[cfg(any(test, target_os = "wasi"))]
pub(crate) fn map_foreach_restore_depth(depth: usize) {
    MAP_FOREACH_STACK.with(|stack| {
        stack.borrow_mut().restore_depth(depth);
    });
}

pub(crate) fn map_foreach_check_marks(sp: usize) {
    MAP_FOREACH_STACK.with(|stack| {
        crate::exception::marks::check_marks(stack.borrow().marks(), sp, "map_foreach")
    });
}

#[cfg(test)]
pub(crate) fn map_foreach_depth() -> usize {
    MAP_FOREACH_STACK.with(|stack| stack.borrow().len())
}

/// One squeeze of the entries buffer, as a raw-index cursor needs to see it:
/// which raw indices below the cursor disappeared, so it can move down by
/// exactly that many.
enum RemovedSlots {
    /// `clear()` discarded the whole extent `0..n`.
    Prefix(u32),
    /// Compaction squeezed out these tombstoned raw indices (ascending).
    Indices(Vec<u32>),
}

impl RemovedSlots {
    fn count_below(&self, cursor: u32) -> u32 {
        match self {
            RemovedSlots::Prefix(n) => cursor.min(*n),
            RemovedSlots::Indices(v) => v.partition_point(|&i| i < cursor) as u32,
        }
    }
}

struct CompactionRecord {
    /// The header's `compaction_epoch` AFTER this squeeze.
    epoch: u32,
    removed: RemovedSlots,
}

/// Retention budget for a map's squeeze history, in removed raw indices.
///
/// A cursor rebases exactly only through records it has not been trimmed out
/// of, so the budget is what bounds the exactness window: exceeding it needs
/// ONE loop body to delete more than `max(MAP_COMPACTION_LOG_MIN_BUDGET,
/// capacity)` entries (deletes plus re-adds count separately) between two of
/// its own reads. Record COUNT is not the bound — a delete+re-add pair on a
/// collection at full capacity squeezes one hole per pair, so counting
/// records would make the window a few dozen pairs.
///
/// Bounded in memory by construction: at most `budget` indices (4 bytes each)
/// plus a record header per squeeze; a `clear()` record supersedes everything
/// before it and truncates them.
const MAP_COMPACTION_LOG_MIN_BUDGET: usize = 4096;

struct MapCompactionLog {
    records: std::collections::VecDeque<CompactionRecord>,
    /// Sum of `records[..].removed.retained_len()`.
    retained: usize,
}

impl RemovedSlots {
    /// Budget cost of this record.
    fn retained_len(&self) -> usize {
        match self {
            RemovedSlots::Prefix(_) => 1,
            RemovedSlots::Indices(v) => v.len(),
        }
    }
}

/// Append a squeeze record and advance the header epoch. Every operation
/// that moves entries to lower raw indices or discards the extent calls
/// this — it is what lets a live cursor find its entry again.
unsafe fn note_map_compaction(map: *mut MapHeader, removed: RemovedSlots) {
    let epoch = (*map).compaction_epoch.wrapping_add(1);
    (*map).compaction_epoch = epoch;
    let budget = std::cmp::max(MAP_COMPACTION_LOG_MIN_BUDGET, (*map).capacity as usize);
    {
        let entry = (*(*map).store).compaction.get_or_insert_with(|| {
            Box::new(MapCompactionLog {
                records: std::collections::VecDeque::new(),
                retained: 0,
            })
        });
        if matches!(removed, RemovedSlots::Prefix(_)) {
            // The extent was discarded: every cursor rebases to 0 through
            // this record whatever came before, so older history is dead.
            entry.records.clear();
            entry.retained = 0;
        }
        entry.retained += removed.retained_len();
        entry.records.push_back(CompactionRecord { epoch, removed });
        while entry.retained > budget && entry.records.len() > 1 {
            if let Some(oldest) = entry.records.pop_front() {
                entry.retained -= oldest.removed.retained_len();
            }
        }
    }
}

/// Rebase a raw-index cursor that last synchronised at `loop_epoch` onto the
/// current raw layout: each squeeze since then removed some raw indices
/// below it, and the cursor moves down by exactly that count, in order.
///
/// Exact by the walk's own invariant: the entries a raw-index walk has
/// yielded are precisely the LIVE entries below its cursor (deletes
/// tombstone in place, adds append at the end, compaction preserves order),
/// so after a squeeze the cursor belongs at "old cursor minus removed slots
/// below it" — no key lookup, no guess about how many holes were squeezed.
unsafe fn rebase_map_cursor(map: *const MapHeader, cursor: u32, loop_epoch: u32) -> u32 {
    if (*map).compaction_epoch == loop_epoch {
        return cursor;
    }
    {
        let Some(entry) = (*(*map).store).compaction.as_ref() else {
            return cursor;
        };
        let mut c = cursor;
        for rec in entry
            .records
            .iter()
            .filter(|r| r.epoch.wrapping_sub(loop_epoch) as i32 > 0)
        {
            c -= rec.removed.count_below(c);
        }
        c
    }
}

/// The next live raw index at or after `cursor` (itself rebased through any
/// squeezes since `loop_epoch`), or `None` when the extent is exhausted.
///
/// The raw-index walkers — the `for…of` fast path and the iterator objects —
/// call this once per step. It is O(holes stepped over) and NEVER compacts:
/// the reader-side "self-heal" compaction it replaces ran once per hole
/// observed, which made a delete-during-`for…of` loop O(n) per delete, and
/// the single-hole cursor arithmetic that went with it skipped entries when
/// several holes were squeezed at once.
pub(crate) unsafe fn map_cursor_next_raw(
    map: *const MapHeader,
    cursor: u32,
    loop_epoch: u32,
) -> Option<u32> {
    // R-ITER-FIRST-LIVE: everything below `first_live` is a hole.
    let mut idx = rebase_map_cursor(map, cursor, loop_epoch).max((*map).first_live);
    let used = (*map).used;
    let entries = entries_ptr(map);
    while idx < used && ptr::read(entries.add(idx as usize * 2)).to_bits() == MAP_HOLE_KEY_BITS {
        idx += 1;
    }
    (idx < used).then_some(idx)
}

#[inline]
pub(crate) fn map_compaction_epoch(map: *const MapHeader) -> u32 {
    unsafe { (*map).compaction_epoch }
}

pub fn is_registered_map_iterator(addr: usize) -> bool {
    crate::array::has_materialized_iterator_brand(addr, 1)
}

/// Test-only: the allocation-time reset a fresh Map performs on a reused
/// address (a new owned store has no history and starts at epoch zero),
/// applied to an existing header so a test can prove a cursor from a previous
/// tenant's history is not rebased.
#[cfg(test)]
pub(crate) fn test_reset_compaction_log_for(map: *mut MapHeader) {
    unsafe {
        (*(*map).store).compaction = None;
    }
    unsafe { (*map).compaction_epoch = 0 };
}

#[cfg(test)]
crate::perry_thread_local! {
    static TEST_FORCE_HELPER_GC: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn test_force_next_map_helper_gc() {
    TEST_FORCE_HELPER_GC.with(|force| force.set(force.get().saturating_add(1)));
}

#[cfg(test)]
fn maybe_force_helper_gc_for_test() {
    let should_collect = TEST_FORCE_HELPER_GC.with(|force| {
        let remaining = force.get();
        if remaining > 0 {
            force.set(remaining - 1);
            true
        } else {
            false
        }
    });
    if should_collect {
        let _ = crate::gc::gc_collect_minor();
    }
}

#[cfg(not(test))]
#[inline(always)]
fn maybe_force_helper_gc_for_test() {}

#[cfg(test)]
static TEST_MAP_SIDE_DEALLOCATIONS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
#[cfg(test)]
static TEST_MAP_SIDE_DEALLOCATED_BYTES: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

// The same counts for the current thread only. Map heaps are per-thread, so a
// test that collects on its own thread can assert exact deltas here while
// other test threads free Maps in parallel.
#[cfg(test)]
std::thread_local! {
    static TEST_THREAD_MAP_SIDE_DEALLOCATIONS: std::cell::Cell<(u64, u64)> =
        const { std::cell::Cell::new((0, 0)) };
}

#[cfg(test)]
fn note_test_map_side_deallocation(bytes: usize) {
    use std::sync::atomic::Ordering;

    TEST_MAP_SIDE_DEALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    TEST_MAP_SIDE_DEALLOCATED_BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
    // `try_with`: a store can drop during thread-exit TLS teardown.
    let _ = TEST_THREAD_MAP_SIDE_DEALLOCATIONS.try_with(|count| {
        let (frees, freed) = count.get();
        count.set((frees + 1, freed + bytes as u64));
    });
}

/// (frees, bytes) of Map side storage released on the current thread.
#[cfg(test)]
pub(crate) fn test_thread_map_side_deallocation_snapshot() -> (u64, u64) {
    TEST_THREAD_MAP_SIDE_DEALLOCATIONS.with(std::cell::Cell::get)
}

#[cfg(not(test))]
#[inline]
fn note_test_map_side_deallocation(_bytes: usize) {}

#[cfg(test)]
pub(crate) fn test_map_side_deallocation_snapshot() -> (u64, u64) {
    use std::sync::atomic::Ordering;

    (
        TEST_MAP_SIDE_DEALLOCATIONS.load(Ordering::Relaxed),
        TEST_MAP_SIDE_DEALLOCATED_BYTES.load(Ordering::Relaxed),
    )
}

mod entry;
pub(crate) use entry::{js_map_get_proven, js_map_has_proven, js_map_set_proven};
mod store;
mod string_key;

use store::*;
#[cfg(test)]
pub(crate) use store::{
    finalize_map_side_allocation_for_gc, test_init_owned_map_store, test_map_index_bytes,
    test_map_side_allocation, test_map_store_word,
};
pub(crate) use store::{
    finalize_owned_store, map_header_moved_for_gc, owned_entry_slot_range,
    owned_store_moved_for_gc, refresh_entries_alias,
};
use string_key::StrKey;

#[cfg(test)]
thread_local! {
/// Every entry into [`is_registered_map`], i.e. every caller that could not
/// rule a `Map` out more cheaply. The `js_array_get_f64` / `js_array_length`
/// receiver-tag gates (#7765) are asserted against this: a plain-array element
/// read must not move it. Remove those gates and the assertion fails, which is
/// the point — a fast path nobody can prove ran is not a fast path.
///
/// Per THREAD, not per process: the registries themselves are thread-local, and
/// `cargo test` runs every case on its own thread in one process, so a global
/// counter would be moved by whatever else happens to be running.
    static TEST_MAP_REGISTRY_PROBES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn test_map_registry_probe_count() -> u64 {
    TEST_MAP_REGISTRY_PROBES.with(|c| c.get())
}

pub fn is_registered_map(addr: usize) -> bool {
    #[cfg(test)]
    TEST_MAP_REGISTRY_PROBES.with(|c| c.set(c.get().wrapping_add(1)));
    store::is_live_map(addr)
}

/// Resolve a NaN-boxed `this` receiver to a registered `Map` pointer, or
/// `None` if the receiver is not a `Map`. Backs the reflective
/// `Map.prototype.*` thunks so they can perform the spec brand check
/// (`TypeError` on a non-`Map` receiver) before dispatching. Decodes by the
/// tag alone, like `set::set_ptr_from_receiver_bits`.
pub fn map_ptr_from_receiver_bits(bits: u64) -> Option<*mut MapHeader> {
    if !crate::value::JSValue::from_bits(bits).is_pointer() {
        return None;
    }
    let addr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    if is_registered_map(addr) {
        Some(addr as *mut MapHeader)
    } else {
        None
    }
}

/// Numeric-key index entry: hashed/compared by raw f64 bits only.
/// Strings/object-pointer keys are NOT inserted here — those still go
/// through the linear-scan fallback in `find_key_index`. The reason is
/// that gen-GC may forward a string/object behind a Map.entries slot,
/// and the entries-array gets rewritten via `rewrite_map_fields`, but
/// the side-table's stored f64 bits for that key go stale. A subsequent
/// lookup that triggers `jsvalue_eq` on the stale bits would deref
/// freed memory (string content compare). Numeric f64 values have no
/// pointers, so they're safe to index by bits.
#[derive(Clone, Copy)]
struct NumericKey(u64);

impl Hash for NumericKey {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl PartialEq for NumericKey {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl Eq for NumericKey {}

const DENSE_NUMERIC_EMPTY: u32 = u32::MAX;
const DENSE_NUMERIC_MIN_KEYS: usize = 8;
const DENSE_NUMERIC_SPAN_FACTOR: usize = 4;
const DENSE_NUMERIC_MAX_SLOTS: usize = 1 << 20;

/// A full Map/Set buffer is squeezed only when at least `capacity / 4` of its
/// raw slots are tombstones; otherwise it doubles (R-MAP-COMPACT-FRACTION).
/// The buffer then holds at most 4/3 of the live entries before it doubles.
pub(crate) const MAP_COMPACT_TOMBSTONE_FRACTION: u32 = 4;

struct DenseNumericIndex {
    base: u32,
    slots: Vec<u32>,
}

/// Numeric Map keys always retain the hash index for complete semantics, but
/// exact nonnegative integers also acquire a bounded range table once their
/// observed density justifies it. Sequential IDs are common outside ECS too
/// (database rows, handles, protocol sequence numbers), and a range lookup is
/// just bounds-check + load instead of a hash and Swiss-table control probe.
///
/// The dense table is deliberately adaptive rather than key-magnitude based:
/// a run beginning at 1_000_000 costs the same as a run beginning at zero.
/// Sparse, fractional, negative, tagged, and very wide key sets continue to
/// use `hashed` without allocating a range proportional to their values.
///
/// Building the table is decided in O(1) per insert from the index's own
/// integer hull `int_lo..=int_hi` (R-NUMIDX-HULL): a superset of the span of
/// the integer keys in `hashed`, widened on every hashed integer insert, never
/// narrowed by a remove (a stale-wide hull can only postpone a build, never
/// admit a wrong one, because `rebuild_dense` copies the real keys), and exact
/// again after `clear()` and every compaction rebuild. An empty hull is
/// `int_lo > int_hi`.
struct NumericIndex {
    hashed: crate::fast_hash::PtrHashMap<NumericKey, u32>,
    dense: Option<DenseNumericIndex>,
    dense_key_count: usize,
    int_lo: u32,
    int_hi: u32,
}

#[inline]
fn dense_integer_key(key: NumericKey) -> Option<u32> {
    let value = f64::from_bits(key.0);
    // `as u32` saturates (NaN → 0, negatives → 0, > u32::MAX and +inf →
    // u32::MAX), so the round trip alone decides every case the three range
    // tests used to pre-screen: a value that is not a finite integer in
    // 0..=u32::MAX never converts back to itself. One conversion pair instead
    // of three compares and a conversion pair, on every dense Map lookup.
    let integer = value as u32;
    (integer as f64 == value).then_some(integer)
}

impl NumericIndex {
    fn byte_len(&self) -> usize {
        hash_index_bytes(&self.hashed)
            + self.dense.as_ref().map_or(0, |dense| {
                dense.slots.capacity() * std::mem::size_of::<u32>()
            })
    }

    fn new() -> Self {
        Self {
            hashed: crate::fast_hash::new_ptr_hash_map(),
            dense: None,
            dense_key_count: 0,
            int_lo: u32::MAX,
            int_hi: 0,
        }
    }

    #[inline]
    fn widen_hull(&mut self, integer: u32) {
        self.int_lo = self.int_lo.min(integer);
        self.int_hi = self.int_hi.max(integer);
    }

    #[inline]
    fn reset_hull(&mut self) {
        self.int_lo = u32::MAX;
        self.int_hi = 0;
    }

    #[inline]
    fn get(&self, key: &NumericKey) -> Option<u32> {
        if let (Some(integer), Some(dense)) = (dense_integer_key(*key), self.dense.as_ref()) {
            if integer >= dense.base {
                let offset = integer as usize - dense.base as usize;
                if offset < dense.slots.len() {
                    // Authoritative for its span: a key inside the range was
                    // either copied here when the table was (re)built or
                    // inserted directly, so a miss is a definitive miss.
                    let entry = dense.slots[offset];
                    return (entry != DENSE_NUMERIC_EMPTY).then_some(entry);
                }
            }
        }
        self.hashed.get(key).copied()
    }

    #[cfg(test)]
    fn contains_key(&self, key: &NumericKey) -> bool {
        self.get(key).is_some()
    }

    fn insert(&mut self, key: NumericKey, entry_index: u32) {
        let integer = dense_integer_key(key);
        // An integer inside the range table's span lives only there: the hash
        // insert would be pure overhead on the sequential-id workloads the
        // table exists for (`entityCommands.set(entityId, …)` per command).
        // `rebuild_dense` carries these dense-only keys into a widened span
        // and `remove` clears them here, so the hash index never needs them.
        if let (Some(integer), Some(dense)) = (integer, self.dense.as_mut()) {
            if integer >= dense.base {
                let offset = integer as usize - dense.base as usize;
                if offset < dense.slots.len() {
                    if dense.slots[offset] == DENSE_NUMERIC_EMPTY {
                        self.dense_key_count += 1;
                    }
                    dense.slots[offset] = entry_index;
                    return;
                }
            }
        }
        let before = hash_index_bytes(&self.hashed);
        let is_new = self.hashed.insert(key, entry_index).is_none();
        note_index_bytes_changed(before, hash_index_bytes(&self.hashed));
        if is_new && integer.is_some() {
            self.dense_key_count += 1;
        }

        let Some(integer) = integer else {
            return;
        };
        self.widen_hull(integer);
        if self.dense.is_some() {
            self.maybe_expand_dense(integer);
        } else {
            self.maybe_initialize_dense();
        }
    }

    fn remove(&mut self, key: &NumericKey) -> Option<u32> {
        let integer = dense_integer_key(*key);
        let before = hash_index_bytes(&self.hashed);
        let mut removed = self.hashed.remove(key);
        note_index_bytes_changed(before, hash_index_bytes(&self.hashed));
        if let (Some(integer), Some(dense)) = (integer, self.dense.as_mut()) {
            if integer >= dense.base {
                let offset = integer as usize - dense.base as usize;
                if offset < dense.slots.len() {
                    let entry = dense.slots[offset];
                    if entry != DENSE_NUMERIC_EMPTY {
                        dense.slots[offset] = DENSE_NUMERIC_EMPTY;
                        // A key copied into the span at rebuild time is still
                        // in the hash index too; count it once either way.
                        removed = removed.or(Some(entry));
                    }
                }
            }
        }
        if removed.is_some() && integer.is_some() {
            self.dense_key_count = self.dense_key_count.saturating_sub(1);
            if self.dense_key_count == 0 {
                // No integer key is left anywhere: the empty hull is exact.
                self.reset_hull();
            }
        }
        removed
    }

    fn clear(&mut self) {
        let before = hash_index_bytes(&self.hashed);
        self.hashed.clear();
        note_index_bytes_changed(before, hash_index_bytes(&self.hashed));
        // Keep the allocated span: `Map.clear()` followed by the same id
        // population (a per-frame grouping map) would otherwise rebuild the
        // table from scratch every cycle. The slots are reset, and the span
        // still only widens through `maybe_expand_dense`'s density budget.
        if let Some(dense) = self.dense.as_mut() {
            dense.slots.fill(DENSE_NUMERIC_EMPTY);
        }
        self.dense_key_count = 0;
        self.reset_hull();
    }
    fn allowed_dense_span(&self) -> usize {
        self.dense_key_count
            .saturating_mul(DENSE_NUMERIC_SPAN_FACTOR)
            .clamp(32, DENSE_NUMERIC_MAX_SLOTS)
    }

    fn maybe_initialize_dense(&mut self) {
        if self.dense_key_count < DENSE_NUMERIC_MIN_KEYS {
            return;
        }

        // O(1): the hull covers every integer key in `hashed` (no scan).
        let (min_key, max_key) = (self.int_lo, self.int_hi);
        if min_key > max_key {
            return;
        }
        let span = max_key as u64 - min_key as u64 + 1;
        let allowed = self.allowed_dense_span();
        if span > allowed as u64 {
            return;
        }

        let target_len = (span as usize)
            .next_power_of_two()
            .min(allowed)
            .max(span as usize);
        self.rebuild_dense(min_key, target_len);
    }

    fn maybe_expand_dense(&mut self, integer: u32) {
        let Some(dense) = self.dense.as_ref() else {
            return;
        };
        let current_base = dense.base as u64;
        let current_end = current_base + dense.slots.len() as u64;
        let new_base = current_base.min(integer as u64);
        let new_end = current_end.max(integer as u64 + 1);
        let needed = (new_end - new_base) as usize;
        let allowed = self.allowed_dense_span();
        if needed > allowed {
            return;
        }

        let addressable = (u32::MAX as u64 + 1 - new_base) as usize;
        let target_len = needed
            .max(dense.slots.len().saturating_mul(2))
            .min(allowed)
            .min(addressable);
        if target_len >= needed {
            self.rebuild_dense(new_base as u32, target_len);
        }
    }

    fn rebuild_dense(&mut self, base: u32, len: usize) {
        let before = self.byte_len();
        let mut slots = vec![DENSE_NUMERIC_EMPTY; len];
        for (&key, &entry_index) in &self.hashed {
            let Some(integer) = dense_integer_key(key) else {
                continue;
            };
            if integer >= base {
                let offset = integer as usize - base as usize;
                if offset < slots.len() {
                    slots[offset] = entry_index;
                }
            }
        }
        // Keys inserted straight into the previous span are not in the hash
        // index; the new span always covers the old one, and the range table
        // is authoritative, so its entries win over any stale hash copy.
        if let Some(old) = self.dense.take() {
            for (offset, &entry_index) in old.slots.iter().enumerate() {
                if entry_index == DENSE_NUMERIC_EMPTY {
                    continue;
                }
                let integer = old.base as u64 + offset as u64;
                if integer >= base as u64 {
                    let new_offset = (integer - base as u64) as usize;
                    if new_offset < slots.len() {
                        slots[new_offset] = entry_index;
                        continue;
                    }
                }
                // Outside the new span (cannot happen by construction, but a
                // key must never be silently dropped): keep it in the hash.
                self.hashed
                    .insert(NumericKey((integer as f64).to_bits()), entry_index);
                self.widen_hull(integer as u32);
            }
        }
        self.dense = Some(DenseNumericIndex { base, slots });
        note_index_bytes_changed(before, self.byte_len());
    }
}

/// `true` for an ordinary IEEE double that is neither NaN nor `±0`. Every
/// NaN-box tag shares the quiet-NaN prefix, so one mask separates a plain
/// number from every tagged value; the zero test removes the one pair of
/// distinct bit patterns (`+0`/`-0`) that SameValueZero identifies.
#[inline]
pub(crate) fn is_plain_nonzero_number_bits(bits: u64) -> bool {
    const QNAN_PREFIX: u64 = 0x7FF8_0000_0000_0000;
    (bits & QNAN_PREFIX) != QNAN_PREFIX && (bits & !(1u64 << 63)) != 0
}

/// `true` if `bits` is a non-pointer JSValue (number, bool, undefined,
/// null, or any NaN-tagged value that is NOT a string/heap pointer).
/// We index only these in the side-table.
#[inline]
fn is_safe_numeric_key(bits: u64) -> bool {
    let upper = bits >> 48;
    // STRING_TAG (0x7FFF), POINTER_TAG (0x7FFD), INTERNAL_WORD_TAG (0x7FFE) carry
    // heap pointers or need numeric normalization before reaching here.
    if upper == 0x7FFF || upper == 0x7FFD || upper == 0x7FFE {
        return false;
    }
    // BIGINT_TAG (0x7FFA) carries a heap pointer AND compares by content
    // (SameValueZero: `1n` equals a different `1n` allocation). Bits-keying
    // would both miss content-equal keys and go stale when gen-GC moves the
    // pointee — route bigints through the pointer-key index (#6084).
    if upper == (crate::value::BIGINT_TAG >> 48) {
        return false;
    }
    // SHORT_STRING_TAG (0x7FF9) inline SSO strings need content-based
    // comparison against heap STRING_TAG keys (issue #434). Routing them
    // through the bits-keyed side-table would mask cross-representation
    // matches: a Map populated with heap-string keys has no side-table
    // slot, so an SSO lookup would short-circuit to -1 and skip the
    // linear-scan fallback that calls `jsvalue_eq`. Force SSO keys onto
    // the linear path so content equality kicks in.
    if upper == (crate::value::SHORT_STRING_TAG >> 48) {
        return false;
    }
    // A word whose top 16 bits are clear is a Number (a denormal, or +0):
    // it keys by its bits like every other Number.
    true
}

// Numeric, string-content and pointer-key indexes live in the owned MapStore.
// Numeric bits and string entry offsets survive moves. Pointer-key bits are
// refreshed after GC rewrites; no header-address lookup is needed.

/// Map-local word digest for any string-like JSValue.
/// Returns `None` for non-strings. SSO and heap STRING_TAG hash into the same space because both
/// representations decode through `string_view_from_bits`.
#[inline]
fn string_content_hash(value_bits: u64) -> Option<u64> {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let (ptr, len) = string_view_from_bits(value_bits, &mut scratch)?;
    // SAFETY: a view that is not `scratch` is a validated heap string's payload.
    Some(unsafe { string_key::map_content_hash(ptr, len) })
}

#[inline]
fn boxed_heap_string_key(key: *const StringHeader) -> f64 {
    f64::from_bits(crate::value::STRING_TAG | ((key as u64) & crate::value::POINTER_MASK))
}

/// Recover a validated `*const BigIntHeader` from key bits, or null.
/// Accepts the canonical BIGINT_TAG NaN-box plus defensive POINTER_TAG /
/// raw-pointer encodings; the pointee's GC header must identify a real
/// BigInt allocation before we ever read limbs through it.
#[inline]
pub(crate) fn bigint_ptr_from_bits(bits: u64) -> *const crate::bigint::BigIntHeader {
    let upper = bits >> 48;
    let addr = if upper == (crate::value::BIGINT_TAG >> 48) || upper == 0x7FFD {
        (bits & crate::value::POINTER_MASK) as usize
    } else {
        return std::ptr::null();
    };
    match unsafe { crate::value::addr_class::try_read_gc_header(addr) } {
        Some(header) if header.obj_type == crate::gc::GC_TYPE_BIGINT => {
            addr as *const crate::bigint::BigIntHeader
        }
        _ => std::ptr::null(),
    }
}

/// Pointer-key index entry (#6084): object / symbol / function keys hash and
/// compare by their raw NaN-box bits (identity — matching the linear scan's
/// `jsvalue_eq` bit-equality for non-string pointers); BigInt keys hash and
/// compare by CONTENT (limbs) per SameValueZero. The stored bits go stale
/// whenever gen-GC evacuates a pointee, so this key type may only live in
/// `MapStore::pointers`, which is rebuilt from the (already rewritten) entries
/// buffer by `rebuild_map_ptr_index_for_gc`.
#[derive(Clone, Copy)]
struct MapPtrKey(f64);

impl Hash for MapPtrKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let bits = self.0.to_bits();
        let big = bigint_ptr_from_bits(bits);
        if !big.is_null() {
            // Distinct domain tag so bigint content hashes never collide
            // with raw pointer-bit patterns of other key kinds.
            0xB16_1247u32.hash(state);
            unsafe {
                crate::bigint::BigIntHeader::all_limbs(big).hash(state);
            }
            return;
        }
        bits.hash(state);
    }
}

impl PartialEq for MapPtrKey {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        // A probe that hits matches on bits; only a candidate that differs in
        // bits (a BigInt by value, a hash-slot neighbour) pays the general
        // comparison, so the hit path makes no call (#13792).
        self.0.to_bits() == other.0.to_bits() || jsvalue_eq(self.0, other.0)
    }
}
impl Eq for MapPtrKey {}

/// `true` if this key belongs in `MapStore::pointers`: not a bits-stable numeric
/// key and not a content-hashed string key. Covers objects, symbols,
/// closures, BigInts, and raw heap pointers.
#[inline]
fn is_ptr_index_key(bits: u64) -> bool {
    !is_safe_numeric_key(bits) && !is_string_like(bits)
}

#[cfg(test)]
pub(crate) fn test_map_numeric_index_contains(map: *const MapHeader, key: f64) -> bool {
    let key = normalize_zero(key);
    let bits = key.to_bits();
    if !is_safe_numeric_key(bits) {
        return false;
    }
    unsafe {
        (*map)
            .store
            .as_ref()
            .map(|store| &store.numeric)
            .is_some_and(|index| index.contains_key(&NumericKey(bits)))
    }
}

#[cfg(test)]
fn test_map_dense_numeric_index_range(map: *const MapHeader) -> Option<(u32, usize)> {
    unsafe {
        (*map)
            .store
            .as_ref()
            .map(|store| &store.numeric)
            .and_then(|index| index.dense.as_ref())
            .map(|dense| (dense.base, dense.slots.len()))
    }
}

#[cfg(test)]
pub(crate) fn test_map_string_index_contains(map: *const MapHeader, key: f64) -> bool {
    let bits = key.to_bits();
    let Some(hash) = string_content_hash(bits) else {
        return false;
    };
    unsafe {
        (*map)
            .store
            .as_ref()
            .map(|store| &store.strings)
            .is_some_and(|slot| slot.candidates(hash).next().is_some())
    }
}

#[cfg(test)]
pub(crate) fn test_map_ptr_index_contains(map: *const MapHeader, key: f64) -> bool {
    if !is_ptr_index_key(key.to_bits()) {
        return false;
    }
    unsafe {
        (*map)
            .store
            .as_ref()
            .map(|store| &store.pointers)
            .is_some_and(|slot| slot.contains_key(&MapPtrKey(key)))
    }
}

/// Strip NaN-boxing tags from a map pointer (defensive guard).
/// If the pointer has NaN-boxing tags in the upper 16 bits, strip them.
/// Returns null for undefined/null NaN-boxing tags.
///
/// This is *identity* only — it answers "what value did the caller pass?", not
/// "which `MapHeader` does the operation run on". Use [`clean_map_ptr`] for the
/// latter; the two differ for a `class X extends Map` instance (#7570).
#[inline(always)]
fn map_receiver_identity(map: *const MapHeader) -> *const MapHeader {
    let bits = map as u64;
    let top16 = bits >> 48;
    if top16 >= 0x7FF8 {
        if top16 == 0x7FFC || (bits & 0x0000_FFFF_FFFF_FFFF) == 0 {
            return std::ptr::null();
        }
        (bits & 0x0000_FFFF_FFFF_FFFF) as *const MapHeader
    } else {
        map
    }
}

/// Resolve a `Map` receiver to the `MapHeader` the operation must run on.
///
/// Strips the NaN-box tag ([`map_receiver_identity`]) and then **brand-checks**
/// the result. Codegen picks the raw `js_map_*` lowering from the *declared*
/// TypeScript type of the receiver's binding, which is a hint and never a
/// layout fact, so what arrives here can be:
///
/// * a genuine `MapHeader` — the overwhelmingly common case, and the only one
///   that costs anything: one `GcHeader.obj_type` load (the 8 bytes
///   immediately preceding the header) plus a compare;
/// * a `class X extends Map` INSTANCE, which perry models as a plain
///   `ObjectHeader` carrying the real collection under a hidden field —
///   redirected onto that backing (#7570);
/// * a plain object that was merely *annotated* `Map<K, V>` — resolved to
///   null, so every entry point degrades through its existing null branch
///   instead of reading `ObjectHeader.keys_array` as `entries` (#8113 moved
///   which word lands there; the hazard is unchanged).
///
/// Anything with no readable `GcHeader` (handle-band ids, tag remnants,
/// non-pointer garbage) is passed through unchanged: that is exactly the
/// pre-#7570 behaviour, and narrowing it is a separate, riskier change.
#[inline(always)]
fn clean_map_ptr(map: *const MapHeader) -> *const MapHeader {
    let map = map_receiver_identity(map);
    let addr = map as usize;
    match unsafe { crate::value::addr_class::try_read_gc_header(addr) } {
        // Genuine Map: `js_map_alloc` allocates the header with GC_TYPE_MAP.
        Some(header) if header.obj_type == crate::gc::GC_TYPE_MAP => map,
        // Only a plain object can be a Map subclass instance.
        Some(header) if crate::gc_type_is_object!(header.obj_type) => {
            crate::object::map_set_subclass::redirect_collection_receiver(
                addr,
                crate::object::map_set_subclass::CollectionKind::Map,
            ) as *const MapHeader
        }
        // Any other cell (an Array, a Date, a closure, a Set, ...) or a word
        // with no readable header (a primitive's payload behind the
        // annotation): no `MapHeader` lives there, and the operation would read
        // or WRITE that cell as one. Null is the "not a Map" answer every
        // entry already gives a plain object.
        _ => std::ptr::null(),
    }
}

#[inline(always)]
fn clean_map_ptr_mut(map: *mut MapHeader) -> *mut MapHeader {
    clean_map_ptr(map as *const MapHeader) as *mut MapHeader
}

#[inline(always)]
fn map_receiver_identity_mut(map: *mut MapHeader) -> *mut MapHeader {
    map_receiver_identity(map as *const MapHeader) as *mut MapHeader
}

/// [`clean_map_ptr`] for entry points OUTSIDE this module that take a raw
/// receiver and must not deref it as a `MapHeader` on faith — currently the
/// iterator-object constructors in `collection_iter_object`, which STORE the
/// pointer instead of using it immediately (#7570).
#[inline(always)]
pub(crate) fn resolve_map_receiver(map: *const MapHeader) -> *const MapHeader {
    clean_map_ptr(map)
}

/// Movable Map header with an owned, movable entry store.
#[repr(C)]
pub struct MapHeader {
    /// Number of key-value pairs in the map
    pub size: u32,
    /// Capacity (allocated space for entries)
    pub capacity: u32,
    /// Alias of the owned store's inline entry payload. Re-derived by the
    /// Map's GC rewrite hook whenever the store moves; never cache it across
    /// a call that can reach a moving safepoint.
    pub entries: *mut f64,
    /// Strong GC edge to the young-born, movable entry/index store.
    pub(crate) store: *mut MapStore,
    /// #6759 phase 1 (header unification): per-object metadata record, or
    /// null — the same `ObjectMeta` cell an `ObjectHeader` hangs off its own
    /// `meta` field. Appended LAST so every preceding field keeps its offset.
    ///
    /// Traced and rewritten by the `GcRewriteDescriptorKind::Map` arm, which
    /// `trace_heap_rewrite_slots` drives, so listing it there makes the edge
    /// marked as well as rewritten (#6812: an edge visited only on the rewrite
    /// path is invisible to marking).
    pub meta: *mut crate::object::ObjectMeta,
    /// Extent of the entries array actually written: raw entry indices run
    /// `0..used`. `size` stays the LIVE count, so `used - size` is the number
    /// of tombstoned entries awaiting compaction. Codegen reads it at offset
    /// 32 on LP64 (pinned below).
    pub used: u32,
    /// Bumped by every operation that moves an entry to a LOWER raw index
    /// (`compact_map_entries`) or discards the extent (`clear`). A raw-index
    /// cursor — the `for…of` fast path, the iterator objects — records the
    /// epoch it last synchronised with; when the header's epoch has moved on,
    /// the cursor rebases itself through the owned compaction log (see
    /// `map_cursor_next_raw`) instead of guessing. Appended last so every
    /// preceding offset is unchanged; fits in the padding after `used`.
    pub compaction_epoch: u32,
    /// Every raw entry index below `first_live` is a tombstone
    /// (R-ITER-FIRST-LIVE). Deleting the entry AT this index advances it over
    /// the holes that follow; a squeeze or an extent discard resets it to 0;
    /// appends never touch it. A raw-index walk starts at
    /// `max(cursor, first_live)`, so delete-oldest churn
    /// (`m.delete(m.keys().next().value)`) does not rescan the leading
    /// tombstones on every step: O(1) amortized, independent of how many
    /// tombstones the compaction fraction lets accumulate.
    pub first_live: u32,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(std::mem::offset_of!(MapHeader, size) == 0);
    assert!(std::mem::offset_of!(MapHeader, capacity) == 4);
    assert!(std::mem::offset_of!(MapHeader, entries) == 8);
    assert!(std::mem::offset_of!(MapHeader, meta) == 24);
    assert!(std::mem::offset_of!(MapHeader, used) == 32);
    assert!(std::mem::offset_of!(MapHeader, compaction_epoch) == 36);
    assert!(std::mem::offset_of!(MapHeader, first_live) == 40);
    assert!(std::mem::size_of::<MapHeader>() == 48);
};

// ILP32 (wasm32, arm64_32): the three pointer fields are 4 bytes. Codegen's
// inline entry read above assumes the LP64 offsets, which is one reason ILP32
// codegen is refused until #11378 makes it target-derived.
#[cfg(target_pointer_width = "32")]
const _: () = {
    assert!(std::mem::offset_of!(MapHeader, size) == 0);
    assert!(std::mem::offset_of!(MapHeader, capacity) == 4);
    assert!(std::mem::offset_of!(MapHeader, entries) == 8);
    assert!(std::mem::offset_of!(MapHeader, meta) == 16);
    assert!(std::mem::offset_of!(MapHeader, used) == 20);
    assert!(std::mem::offset_of!(MapHeader, compaction_epoch) == 24);
    assert!(std::mem::offset_of!(MapHeader, first_live) == 28);
    assert!(std::mem::size_of::<MapHeader>() == 32);
};

/// The tombstone a deleted entry's KEY slot takes. Never a legal stored key:
/// `normalize_zero` canonicalizes a leaked array hole to `undefined` before
/// any key reaches the entries buffer.
pub(crate) const MAP_HOLE_KEY_BITS: u64 = crate::value::TAG_HOLE;

/// Each map entry is 16 bytes (key + value, both as f64/JSValue)
const ENTRY_SIZE: usize = 16;

/// Calculate the layout for an entries array with N entries capacity
fn entries_layout(capacity: usize) -> Layout {
    let entries_size = capacity * ENTRY_SIZE;
    Layout::from_size_align(entries_size.max(8), 8).unwrap()
}

/// Get pointer to entries array
unsafe fn entries_ptr(map: *const MapHeader) -> *const f64 {
    (*map).entries as *const f64
}

/// Get mutable pointer to entries array
unsafe fn entries_ptr_mut(map: *mut MapHeader) -> *mut f64 {
    (*map).entries
}

/// SameValueZero key normalization: -0 → +0.
/// ECMAScript Maps/Sets treat -0 and +0 as the same key (23.1.3.9). Without
/// this, `0` (bits 0x0) and `-0` (bits 0x8000_0000_0000_0000) hash/compare
/// as distinct keys. Non-number JSValues have NaN-box tags in the upper bits
/// so `v == 0.0` stays false for them (NaN-tagged f64 is never equal to 0.0).
#[inline(always)]
fn normalize_zero(key: f64) -> f64 {
    if key.to_bits() == MAP_HOLE_KEY_BITS {
        // An array hole leaking through an untyped path reads as `undefined`
        // at every other boundary; canonicalize here too, so the tombstone
        // marker can never collide with a stored key.
        return f64::from_bits(TAG_UNDEFINED);
    }
    if key == 0.0 {
        0.0
    } else if key.is_nan() && crate::value::JSValue::from_bits(key.to_bits()).is_number() {
        // SameValueZero treats every NaN as the same key (23.1.3.x). The
        // bits-keyed side-table and the bit-equality fast path in `jsvalue_eq`
        // would otherwise bucket distinct NaN payloads separately. Canonicalize
        // genuine number NaNs only — `is_number()` excludes NaN-boxed tagged
        // values (objects/strings/bigints), whose payloads must be preserved.
        f64::NAN
    } else {
        key
    }
}

#[inline(always)]
fn normalize_number_key_from_boxed(key: f64) -> Option<f64> {
    let js_value = crate::value::JSValue::from_bits(key.to_bits());
    if js_value.is_number() {
        Some(normalize_zero(key))
    } else {
        None
    }
}

/// Extract a string pointer from a value that might be NaN-boxed with various tags.
/// Returns the raw pointer if the value looks like it contains a string pointer, or null otherwise.
/// Does NOT handle SHORT_STRING_TAG (SSO) — those don't carry a heap pointer;
/// use `string_view_from_bits` for representation-agnostic content access.
fn extract_string_ptr_from_value(bits: u64) -> *const StringHeader {
    let upper = bits >> 48;
    match upper {
        0x7FFF => (bits & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader, // STRING_TAG
        0x7FFD => (bits & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader, // POINTER_TAG (string stored as generic pointer)
        _ => std::ptr::null(),
    }
}

/// Return a `(ptr, byte_len)` view for any string-like JSValue.
/// Heap pointers point into the `StringHeader`'s inline data; SSO values
/// decode into `scratch`. Returns `None` for non-string values.
///
/// Issue #434: pre-fix, jsvalue_eq only handled heap-pointer string
/// representations, so `Map.get(JSON.parse('"hello"'))` missed the
/// `"hello"` key stored as STRING_TAG.
fn string_view_from_bits(
    bits: u64,
    scratch: &mut [u8; crate::value::SHORT_STRING_MAX_LEN],
) -> Option<(*const u8, u32)> {
    let upper = bits >> 48;
    if upper == (crate::value::SHORT_STRING_TAG >> 48) {
        let len = ((bits & crate::value::SHORT_STRING_LEN_MASK)
            >> crate::value::SHORT_STRING_LEN_SHIFT) as usize;
        let data = bits & crate::value::SHORT_STRING_DATA_MASK;
        for (i, slot) in scratch.iter_mut().enumerate().take(len) {
            *slot = ((data >> (i * 8)) & 0xFF) as u8;
        }
        return Some((scratch.as_ptr(), len as u32));
    }
    let ptr = extract_string_ptr_from_value(bits);
    match unsafe { crate::value::addr_class::try_read_gc_header(ptr as usize) } {
        Some(header) if header.obj_type == crate::gc::GC_TYPE_STRING => unsafe {
            let len = (*ptr).byte_len;
            let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
            Some((data, len))
        },
        _ => None,
    }
}

/// Check if a value looks like it contains a string (heap STRING_TAG / inline
/// SHORT_STRING_TAG SSO, or POINTER_TAG / raw pointer that *actually* points at a
/// `GC_TYPE_STRING` allocation).
///
/// Issue #549: pre-fix, this returned `true` for any POINTER_TAG value because
/// `extract_string_ptr_from_value` accepts the tag without validating the GC
/// type at the pointee. That made `jsvalue_eq` content-compare two distinct
/// objects (or an object and a string, etc.) by reinterpreting the
/// `ObjectHeader` as a `StringHeader` — `class_id` showed up as `byte_len`,
/// the comparison read raw memory past the header as "string bytes", and two
/// empty `{}` literals (same class_id, both empty) ended up colliding inside
/// `Set.add` / `Map.set`. Validate the GC header here so only real string
/// pointees enter the content-comparison path; everything else falls back
/// to the bit-identity check that JS Set/Map `SameValueZero` semantics call
/// for on object keys.
fn is_string_like(bits: u64) -> bool {
    let upper = bits >> 48;
    if upper == (crate::value::SHORT_STRING_TAG >> 48) {
        return true;
    }
    // STRING_TAG always identifies a string pointee — accept without GC check.
    if upper == 0x7FFF {
        return !extract_string_ptr_from_value(bits).is_null();
    }
    let ptr = extract_string_ptr_from_value(bits);
    matches!(
        unsafe { crate::value::addr_class::try_read_gc_header(ptr as usize) },
        Some(header) if header.obj_type == crate::gc::GC_TYPE_STRING
    )
}

/// Check if two JSValues are equal (for map key comparison)
/// Handles STRING_TAG (0x7FFF), POINTER_TAG (0x7FFD), SHORT_STRING_TAG (0x7FF9 SSO),
/// raw pointers (0x0000), and cross-tag combinations (e.g., STRING_TAG vs SHORT_STRING_TAG).
fn jsvalue_eq(a: f64, b: f64) -> bool {
    let a_bits = a.to_bits();
    let b_bits = b.to_bits();

    // Fast path: identical bit patterns
    if a_bits == b_bits {
        return true;
    }

    // Symbols are compared by identity only — two distinct symbols are never
    // equal (and a same-symbol match was already caught by the bit-equality
    // fast path). A description-less `Symbol()` exposes a zero-length string
    // view, so without this guard it would content-compare equal to the ""
    // key and collide inside Map/Set. (#4570)
    if unsafe { crate::symbol::js_is_symbol(a) != 0 || crate::symbol::js_is_symbol(b) != 0 } {
        return false;
    }

    // BigInts compare by mathematical value (SameValueZero, 23.1.3.9): two
    // distinct `1n` allocations are the SAME Map key. Pre-#6084 this fell
    // through to `false` (identity), so `m.set(1n); m.get(1n)` missed.
    let a_big = bigint_ptr_from_bits(a_bits);
    let b_big = bigint_ptr_from_bits(b_bits);
    if !a_big.is_null() || !b_big.is_null() {
        if a_big.is_null() || b_big.is_null() {
            // A bigint never equals a non-bigint key.
            return false;
        }
        return crate::bigint_hooks::js_bigint_eq(a_big, b_big) != 0;
    }

    if is_string_like(a_bits) && is_string_like(b_bits) {
        let mut a_scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let mut b_scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        if let (Some((a_ptr, a_len)), Some((b_ptr, b_len))) = (
            string_view_from_bits(a_bits, &mut a_scratch),
            string_view_from_bits(b_bits, &mut b_scratch),
        ) {
            if a_len != b_len {
                return false;
            }
            if a_len == 0 {
                return true;
            }
            unsafe {
                let a_slice = std::slice::from_raw_parts(a_ptr, a_len as usize);
                let b_slice = std::slice::from_raw_parts(b_ptr, b_len as usize);
                return a_slice == b_slice;
            }
        }
    }

    // An array under two addresses (growth forwarding) is not decided here:
    // a lookup that misses asks `array_alias` (#13792), so a compare that
    // hits or misses on bits pays nothing for it.
    false
}

/// Allocate a new empty map with the given initial capacity
#[unsafe(no_mangle)]
pub extern "C" fn js_map_alloc(capacity: u32) -> *mut MapHeader {
    // RULE 3 (`object/shape_rule3.rs`): `capacity` occupies payload `+4`, the
    // word the emitted property-read path compares against a cached ShapeId.
    // Refused before the entry buffer is sized; the bound is 2^31-1 ENTRIES,
    // which is a 32 GiB entries block (two `f64` per entry), so no reachable
    // program loses a Map it could previously build. V8's own ceiling for the
    // same operation is 2^24 entries and raises the same `RangeError`.
    let cap = crate::object::shape_rule3::checked_plus_four_word(
        if capacity == 0 { 4 } else { capacity },
        b"Map maximum size exceeded",
    );
    // The store is the larger young birth, so it is allocated first, while
    // nothing unrooted is live, and keeps the allocation's normal GC pacing.
    // Only the header birth and the publication need the no-move window.
    let store = unsafe { alloc_store(cap as usize) };
    let _no_move = crate::gc::GcSuppressScope::new();
    let ptr =
        crate::arena::arena_alloc_gc(std::mem::size_of::<MapHeader>(), 8, crate::gc::GC_TYPE_MAP)
            .cast::<MapHeader>();
    unsafe {
        // GC_STORE_AUDIT(INIT): native-only birth under no-move; ordinary
        // descriptors trace the store edge and its inline value slots.
        (*ptr).size = 0;
        (*ptr).capacity = cap;
        (*ptr).entries = (*store).entries;
        (*ptr).store = store;
        *crate::object::cell_meta::map_cell_meta_slot(ptr) = ptr::null_mut();
        (*ptr).used = 0;
        (*ptr).compaction_epoch = 0;
        (*ptr).first_live = 0;
        crate::gc::runtime_write_barrier_gc_slot(
            ptr as usize,
            std::ptr::addr_of!((*ptr).store) as usize,
            store as u64,
        );
        ptr
    }
}

/// Get the number of entries in the map
#[unsafe(no_mangle)]
pub extern "C" fn js_map_size(map: *const MapHeader) -> u32 {
    let map = clean_map_ptr(map);
    if map.is_null() {
        return 0;
    }
    map_size_body(map)
}

#[inline(always)]
fn map_size_body(map: *const MapHeader) -> u32 {
    unsafe { (*map).size }
}

crate::entry_contracts::kind_entry! {
    js_map_size__Map, Map, fn(map: *const MapHeader) -> u32 {
        map_size_body(map)
    }
}

/// Find the index of a key in the map, or -1 if not found.
/// Uses the O(1) numeric side index; falls back to a linear scan only
/// when no side-table entry exists (e.g. a Map produced by a path that
/// bypassed `js_map_alloc`).
/// Below this size, linear scan over the entries buffer beats the
/// side-table lookup (RefCell::borrow + HashMap::get is ~100ns per
/// call; a linear scan over <=8 f64 keys is ~10-20ns + better cache
/// locality). Most archetype.componentData / per-entity-relations Maps
/// hold 1-3 entries — paying the side-table cost on them dominates
/// the perf-comprehensive sync-heavy benchmarks.
const SIDE_TABLE_THRESHOLD: u32 = 8;

/// C-ABI: current entries-array index of `key` (SameValueZero), or `-1.0` if
/// absent. Used by the delete-safe `for-of` fast path (#6075) to re-derive the
/// cursor after a mid-iteration delete compacts the entries array. Only invoked
/// from generated IR, so `#[used]` keeps it linked on the default compile path.
#[unsafe(no_mangle)]
pub extern "C" fn js_map_find_key_index(map_boxed: f64, key: f64) -> f64 {
    let map = clean_map_ptr(crate::value::js_nanbox_get_pointer(map_boxed) as *const MapHeader);
    if map.is_null() {
        return -1.0;
    }
    unsafe { find_key_index(map, normalize_zero(key)) as f64 }
}
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_MAP_FIND_KEY_INDEX: extern "C" fn(f64, f64) -> f64 = js_map_find_key_index;

/// C-ABI, for the `for…of` fast path (`perry-hir`'s
/// `map_set_delete_safe_for_of`): the next live raw index at or after
/// `cursor`, after rebasing it through every squeeze since `epoch`, or
/// `-1.0` when the extent is exhausted. Takes the NaN-boxed collection; the
/// cursor and epoch are the loop's Number state temps.
#[unsafe(no_mangle)]
pub extern "C" fn js_map_cursor_next(map_boxed: f64, cursor: f64, epoch: f64) -> f64 {
    let map = clean_map_ptr(crate::value::js_nanbox_get_pointer(map_boxed) as *const MapHeader);
    if map.is_null() {
        return -1.0;
    }
    let cursor = if cursor > 0.0 { cursor as u32 } else { 0 };
    let epoch = if epoch > 0.0 { epoch as u32 } else { 0 };
    match unsafe { map_cursor_next_raw(map, cursor, epoch) } {
        Some(idx) => idx as f64,
        None => -1.0,
    }
}
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_MAP_CURSOR_NEXT: extern "C" fn(f64, f64, f64) -> f64 = js_map_cursor_next;

/// C-ABI companion: the header's compaction epoch, which the loop stores
/// after each step so the next `js_map_cursor_next` knows what it has seen.
#[unsafe(no_mangle)]
pub extern "C" fn js_map_compaction_epoch(map_boxed: f64) -> f64 {
    let map = clean_map_ptr(crate::value::js_nanbox_get_pointer(map_boxed) as *const MapHeader);
    if map.is_null() {
        return 0.0;
    }
    map_compaction_epoch(map) as f64
}
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_MAP_COMPACTION_EPOCH: extern "C" fn(f64) -> f64 = js_map_compaction_epoch;

/// Live-extent accessor for iteration (`0..used` are the raw entry indices).
#[inline(always)]
pub(crate) fn map_used_entries(map: *const MapHeader) -> u32 {
    unsafe { (*map).used }
}

/// Raw-indexed entry reads for the iterator objects: bound by `used`, no
/// compaction — the advance loop skips tombstones itself, so iterating a map
/// that is being emptied stays O(live + holes), not O(n) per element.
#[inline(always)]
pub(crate) unsafe fn map_entry_key_raw(map: *const MapHeader, idx: u32) -> f64 {
    if idx >= (*map).used {
        return f64::from_bits(TAG_UNDEFINED);
    }
    ptr::read(entries_ptr(map).add(idx as usize * 2))
}

#[inline(always)]
pub(crate) unsafe fn map_entry_value_raw(map: *const MapHeader, idx: u32) -> f64 {
    if idx >= (*map).used {
        return f64::from_bits(TAG_UNDEFINED);
    }
    ptr::read(entries_ptr(map).add(idx as usize * 2 + 1))
}

/// Squeeze the tombstones out: shift live pairs down (insertion order is
/// preserved — only holes are removed), then rebuild the three side indexes
/// from the dense buffer. One overlap-safe pass plus one dirty-span barrier,
/// exactly the cost ONE ordered delete used to pay — but amortized over the
/// deletes that created the holes.
unsafe fn compact_map_entries(map: *mut MapHeader) {
    let used = (*map).used as usize;
    let entries = entries_ptr_mut(map);
    let mut out = 0usize;
    // The raw indices squeezed out, for the cursors that were walking them.
    let mut removed: Vec<u32> = Vec::with_capacity(used.saturating_sub((*map).size as usize));
    for i in 0..used {
        let key = ptr::read(entries.add(i * 2));
        if key.to_bits() == MAP_HOLE_KEY_BITS {
            removed.push(i as u32);
            continue;
        }
        if out != i {
            // GC_STORE_AUDIT(EXTERNAL_BARRIERED): the dirty-span barrier below
            // covers every surviving slot this pass writes. Overlap-safe by
            // construction -- `out <= i` always, so a live pair only ever moves
            // DOWN within the one buffer, never onto an unread source.
            ptr::write(entries.add(out * 2), key);
            ptr::write(entries.add(out * 2 + 1), ptr::read(entries.add(i * 2 + 1)));
        }
        out += 1;
    }
    debug_assert_eq!(out as u32, (*map).size);
    (*map).used = out as u32;
    (*map).first_live = 0;
    (*(*map).store).used = (*map).used as usize;
    if out > 0 {
        // GC_STORE_AUDIT(EXTERNAL_BARRIERED): compaction is followed by a dirty-span barrier for every surviving slot.
        crate::gc::replay_old_parent_slot_range_barriers(
            (*map).store as usize,
            entries as *mut u64,
            out * 2,
        );
    }
    // Raw entry indices changed; rebuild the side indexes from the dense
    // buffer. GC separately refreshes pointer keys when their bits move.
    if let Some(index) = (*map).store.as_mut().map(|store| &mut store.numeric) {
        index.clear();
        for i in 0..out {
            let bits = ptr::read(entries.add(i * 2)).to_bits();
            if is_safe_numeric_key(bits) {
                index.insert(NumericKey(bits), i as u32);
            }
        }
    }
    if let Some(slot) = (*map).store.as_mut().map(|store| &mut store.strings) {
        slot.clear();
        for i in 0..out {
            let kb = ptr::read(entries.add(i * 2)).to_bits();
            if is_string_like(kb) {
                if let Some(h) = string_content_hash(kb) {
                    slot.insert(h, i as u32);
                }
            }
        }
    }
    rebuild_map_ptr_index(map);
    // Raw indices moved; array tokens did not (#13792).
    rebuild_array_tokens(map);
    if !removed.is_empty() {
        note_map_compaction(map, RemovedSlots::Indices(removed));
    }
}

pub(crate) unsafe fn compact_if_holey(map: *mut MapHeader) {
    if (*map).used != (*map).size {
        compact_map_entries(map);
    }
}

/// The two lookups every hot `Map` does, with nothing else in the frame.
///
/// `find_key_index` grew the string-hash, pointer-index and generic-compare
/// paths into one body, and the register pressure of those cold paths costs
/// every lookup the full prologue/epilogue (eight callee-saved GPRs and four
/// FP registers on arm64 — the profile put a third of the function's self
/// time there). The lane here answers a small map's lookup by bit identity for
/// any key, a plain (untagged, non-NaN, non-zero) number key's miss there, and
/// a plain number against the dense integer range table, and returns `None`
/// for everything else so [`find_key_index_cold`] decides it. A dense-range miss is definitive for its span (every insert,
/// delete, clear and GC rewrite keeps the table exact), exactly as in the cold
/// path; a key outside the span goes to the hashed index there.
#[inline(always)]
unsafe fn find_key_index_hot(map: *const MapHeader, key: f64) -> Option<i32> {
    let used = (*map).used;
    let key_bits = key.to_bits();
    if used <= SIDE_TABLE_THRESHOLD {
        // A bit-identical entry is THE match for a key of any type: a Map
        // never holds two SameValueZero-equal keys, and both sides are already
        // normalized (see `find_identical_key`). The common string-keyed shape
        // looks a key up with the very value it was inserted with, so it is
        // answered here without the out-of-line call (#10697). A miss is
        // definitive only for a plain number; any other key may still be
        // content-equal to an entry, which the cold path decides.
        let entries = entries_ptr(map);
        if let Some(i) = find_identical_key(entries, used, key_bits) {
            return Some(i);
        }
        return is_plain_nonzero_number_bits(key_bits).then_some(-1);
    }
    if !is_plain_nonzero_number_bits(key_bits) {
        let tag = key_bits >> 48;
        if tag == crate::value::SHORT_STRING_TAG >> 48 || tag == crate::value::STRING_TAG >> 48 {
            // The existing large-Map store owns the string index. Keep this
            // admitted path out of the general numeric/pointer cold frame.
            return Some(string_key::find_indexed(map, key_bits));
        }
        return None;
    }
    let index = (*map).store.as_ref().map(|store| &store.numeric)?;
    let dense = index.dense.as_ref()?;
    let integer = dense_integer_key(NumericKey(key_bits))?;
    let offset = integer.checked_sub(dense.base)? as usize;
    if offset >= dense.slots.len() {
        return None;
    }
    let entry = *dense.slots.get_unchecked(offset);
    if entry == DENSE_NUMERIC_EMPTY || entry >= used {
        return Some(-1);
    }
    Some(entry as i32)
}

#[inline(always)]
pub(crate) unsafe fn find_key_index(map: *const MapHeader, key: f64) -> i32 {
    if let Some(index) = find_key_index_hot(map, key) {
        return index;
    }
    find_key_index_cold(map, key)
}

#[cfg(test)]
crate::perry_thread_local! {
    /// Test-only: lookups [`find_key_index_hot`] handed to the cold path, so a
    /// test can assert which lane answered (#10697).
    pub(crate) static COLD_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Every lookup shape [`find_key_index_hot`] declines: tagged, zero and NaN
/// keys, string content hashing, the pointer-identity index, the hashed
/// numeric index, and the generic linear compare. Out of line on purpose —
/// see the hot lane.
#[inline(never)]
unsafe fn find_key_index_cold(map: *const MapHeader, key: f64) -> i32 {
    #[cfg(test)]
    COLD_LOOKUPS.with(|n| n.set(n.get() + 1));
    let used = (*map).used;
    let key_bits = key.to_bits();

    // Small maps: linear scan beats side-table dispatch.
    if used <= SIDE_TABLE_THRESHOLD {
        let entries = entries_ptr(map);
        // A plain (untagged, non-NaN), non-zero number is SameValueZero-equal
        // to an entry key exactly when the bits match: no tagged value can
        // equal a number, and only `±0` / NaN break bit identity, so those
        // (and every non-number) keep the general comparison below.
        if is_plain_nonzero_number_bits(key_bits) {
            for i in 0..used {
                let entry_bits = ptr::read(entries.add((i as usize) * 2)).to_bits();
                if entry_bits == key_bits {
                    return i as i32;
                }
            }
            return -1;
        }
        // No bit-identity pass here: every caller has already made one
        // (`find_key_index_hot`, or `entry::identical_entry` before
        // `find_entry_after_identity_miss`), and it missed. Running the scan
        // again only repeated the whole extent on every general-path lookup.
        // A string key is decoded once and each entry rejected by tag and
        // length, instead of paying the generic comparison per entry (#10697).
        if let Some(skey) = StrKey::decode(key_bits) {
            for i in 0..used {
                let entry_bits = ptr::read(entries.add((i as usize) * 2)).to_bits();
                if skey.matches(key_bits, entry_bits) {
                    return i as i32;
                }
            }
            return -1;
        }
        for i in 0..used {
            let entry_key = ptr::read(entries.add((i as usize) * 2));
            if entry_key.to_bits() == MAP_HOLE_KEY_BITS {
                continue;
            }
            if jsvalue_eq(entry_key, key) {
                return i as i32;
            }
        }
        return small_map_array_key_miss(map, key_bits);
    }

    // Numeric-key fast path: bits-stable values (numbers, bools,
    // undefined/null) hash by raw bits — no pointers, immune to GC moves.
    if is_safe_numeric_key(key_bits) {
        if let Some(index) = (*map).store.as_ref().map(|store| &store.numeric) {
            if let Some(i) = index.get(&NumericKey(key_bits)) {
                if i < used {
                    return i as i32;
                }
            }
            return -1;
        }
    }

    // String-key fast path: content-hashed side-table bypasses the
    // gen-GC-stale-bits constraint by hashing the bytes (heap-pointer
    // string and SSO collide into the same bucket). Index values are
    // u32 entry offsets — pointer-stable across `rewrite_map_fields`.
    if is_string_like(key_bits) {
        let entries = entries_ptr(map);
        if let Some(slot) = (*map).store.as_ref().map(|store| &store.strings) {
            // Complete digest collisions are possible; validate each
            // candidate by content.
            if let Some(skey) = StrKey::decode(key_bits) {
                return slot
                    .find(skey.content_hash(), |i| {
                        i < used
                            && skey.matches_indexed(
                                key_bits,
                                ptr::read(entries.add(i as usize * 2)).to_bits(),
                            )
                    })
                    .map_or(-1, |i| i as i32);
            }
            // A pointer-tagged string-like key (a symbol among them) keeps
            // the generic comparison and its symbol guard.
            if let Some(h) = string_content_hash(key_bits) {
                for cand_idx in slot.candidates(h) {
                    if cand_idx >= used {
                        continue;
                    }
                    let cand_key = ptr::read(entries.add((cand_idx as usize) * 2));
                    if jsvalue_eq(cand_key, key) {
                        return cand_idx as i32;
                    }
                }
                return -1;
            }
        }
    } else {
        // Pointer-key fast path (#6084): objects/symbols/closures by
        // identity bits, bigints by content. Safe under the moving GC
        // because `GcRewriteHookKind::OwnedMapIndex` rebuilds this table
        // whenever a GC pass changes indexed key bits.
        // A present-but-missing entry is a definitive miss: every insert
        // path (`js_map_set`), delete (`rebuild_map_index`), clear, GC
        // move, and GC rewrite keeps the table exact.
        if let Some(store) = (*map).store.as_ref() {
            if let Some(&i) = store.pointers.get(&MapPtrKey(key)) {
                if i < used {
                    return i as i32;
                }
            }
            // An array key may be stored under its other address (#13792).
            return large_map_array_key_miss(store, map, key_bits);
        }
    }

    // Linear scan for maps with no side-table entry.
    let entries = entries_ptr(map);
    for i in 0..used {
        let entry_key = ptr::read(entries.add((i as usize) * 2));
        if entry_key.to_bits() == MAP_HOLE_KEY_BITS {
            continue;
        }
        if jsvalue_eq(entry_key, key) {
            return i as i32;
        }
    }
    array_key_miss_any(map, key_bits)
}

/// A lookup of `key_bits` missed on bits (#13792): is the key an array that
/// the map holds under its other address? Growth reallocates an array and
/// leaves a forwarding stub at its old head, so one JS array has two addresses
/// until a collection heals the references: a stored key can be the stub while
/// the probe is the live head, or the other way round. Identity is the
/// forwarding-resolved head, as `===` defines it.
///
/// Inline, the miss pays the honest-pointer test and one header load of the
/// probe, and asks [`find_array_alias`] only when an alias is possible:
/// - a forwarded probe always (it is resolved and looked up again);
/// - a small map only when an array grew since it last proved that none of
///   its stored keys is a stub (`MapStore::array_epoch`);
/// - a large map only when it indexes an array key (`MapStore::arrays`).
///
/// Each lookup branch knows its regime, so the gate reads no extent length.
#[inline(always)]
unsafe fn small_map_array_key_miss(map: *const MapHeader, key_bits: u64) -> i32 {
    match probe_array_state(key_bits) {
        ProbeArray::NotArray => -1,
        ProbeArray::Forwarded => find_array_alias(map, key_bits, true),
        ProbeArray::Live => match (*map).store.as_ref() {
            Some(store) if store.array_epoch != crate::array::array_growth_epoch() => {
                find_array_alias(map, key_bits, false)
            }
            _ => -1,
        },
    }
}

/// [`small_map_array_key_miss`] for a large map whose store the caller holds.
#[inline(always)]
unsafe fn large_map_array_key_miss(store: &MapStore, map: *const MapHeader, key_bits: u64) -> i32 {
    match probe_array_state(key_bits) {
        ProbeArray::NotArray => -1,
        ProbeArray::Forwarded => find_array_alias(map, key_bits, true),
        ProbeArray::Live if store.arrays.is_some() => find_array_alias(map, key_bits, false),
        ProbeArray::Live => -1,
    }
}

/// The general lookup tail, which serves both regimes.
#[inline(never)]
unsafe fn array_key_miss_any(map: *const MapHeader, key_bits: u64) -> i32 {
    if (*map).used <= SIDE_TABLE_THRESHOLD {
        return small_map_array_key_miss(map, key_bits);
    }
    match (*map).store.as_ref() {
        Some(store) => large_map_array_key_miss(store, map, key_bits),
        None => match probe_array_state(key_bits) {
            ProbeArray::Forwarded => find_array_alias(map, key_bits, true),
            _ => -1,
        },
    }
}

enum ProbeArray {
    NotArray,
    Live,
    Forwarded,
}

/// Is the probe an array, and is it a growth stub? A `POINTER_TAG` word names
/// a GC-headed object (`pointer_value_header`), so one load of the header's
/// kind and flags answers both.
#[inline(always)]
fn probe_array_state(key_bits: u64) -> ProbeArray {
    match crate::value::addr_class::pointer_value_header(key_bits) {
        Some(h) if crate::gc_type_is_array!(h.obj_type) => {
            if h.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
                ProbeArray::Forwarded
            } else {
                ProbeArray::Live
            }
        }
        _ => ProbeArray::NotArray,
    }
}

/// The out-of-line half of [`small_map_array_key_miss`] and
/// [`large_map_array_key_miss`] (#13792).
///
/// A forwarded probe is looked up again by its live head. Otherwise a stored
/// key can only be a stub of the probe: a large map finds it by the array's
/// identity token, a small one scans its keys for stubs and, finding none,
/// stamps the proof that spares the next miss the scan.
#[cold]
#[inline(never)]
unsafe fn find_array_alias(map: *const MapHeader, key_bits: u64, probe_forwarded: bool) -> i32 {
    let addr = (key_bits & crate::value::POINTER_MASK) as usize;
    let store = (*map).store;
    if probe_forwarded {
        let live = crate::value::resolve_forwarding(addr);
        let found =
            find_key_index_cold(map, f64::from_bits(crate::value::POINTER_TAG | live as u64));
        // A forwarded probe that misses is usually about to be inserted as
        // that stub: withdraw the proof that no stored key is one.
        if found < 0 {
            if let Some(store) = store.as_mut() {
                store.array_epoch = 0;
            }
        }
        return found;
    }
    let Some(store) = store.as_mut() else {
        return -1;
    };
    let used = (*map).used;
    let entries = entries_ptr(map);
    if used > SIDE_TABLE_THRESHOLD {
        // No token: the array was never a key of a large map.
        return match store.arrays.as_ref().and_then(|arrays| {
            crate::set::key_identity(addr, false).and_then(|token| arrays.get(&token).copied())
        }) {
            Some(i)
                if i < used
                    && crate::array::arrays_share_identity(
                        ptr::read(entries.add(i as usize * 2)).to_bits(),
                        key_bits,
                    ) =>
            {
                i as i32
            }
            _ => -1,
        };
    }
    let epoch = crate::array::array_growth_epoch();
    let mut stub_stored = false;
    for i in 0..used {
        let bits = ptr::read(entries.add(i as usize * 2)).to_bits();
        if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG
            || bits == MAP_HOLE_KEY_BITS
        {
            continue;
        }
        let stored = (bits & crate::value::POINTER_MASK) as usize;
        let Some(h) = crate::value::addr_class::try_read_gc_header(stored) else {
            continue;
        };
        if crate::gc_type_is_not_array!(h.obj_type)
            || h.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        {
            continue;
        }
        stub_stored = true;
        if crate::value::resolve_forwarding(stored) == addr {
            return i as i32;
        }
    }
    if !stub_stored {
        store.array_epoch = epoch;
    }
    -1
}

/// Index a large map's newest entry by its array identity token (#13792).
/// At the crossing into the large regime every entry is indexed.
#[inline(never)]
unsafe fn index_large_map_array_key(map: *mut MapHeader, key_bits: u64, index: u32) {
    if index == SIDE_TABLE_THRESHOLD {
        rebuild_array_tokens(map);
        return;
    }
    if !crate::array::is_array_value_bits(key_bits) {
        return;
    }
    if let Some(token) = crate::array::array_identity_token(key_bits, true) {
        let store = &mut *(*map).store;
        let arrays = store
            .arrays
            .get_or_insert_with(|| Box::new(crate::fast_hash::new_ptr_hash_map()));
        let before = hash_index_bytes(arrays);
        arrays.insert(token, index);
        note_index_bytes_changed(before, hash_index_bytes(arrays));
    }
}

/// Rebuild `MapStore::arrays` from the entries: present only when the map is
/// large and holds an array key (#13792). Small maps find array aliases by
/// scanning, so only a large map pays for identity tokens.
unsafe fn rebuild_array_tokens(map: *mut MapHeader) {
    let Some(store) = (*map).store.as_mut() else {
        return;
    };
    let before = store.arrays.as_deref().map_or(0, hash_index_bytes);
    store.arrays = None;
    let used = (*map).used;
    if used > SIDE_TABLE_THRESHOLD {
        let entries = entries_ptr(map);
        for i in 0..used {
            let bits = ptr::read(entries.add(i as usize * 2)).to_bits();
            if crate::array::is_array_value_bits(bits) {
                if let Some(token) = crate::array::array_identity_token(bits, true) {
                    store
                        .arrays
                        .get_or_insert_with(|| Box::new(crate::fast_hash::new_ptr_hash_map()))
                        .insert(token, i);
                }
            }
        }
    }
    note_index_bytes_changed(before, store.arrays.as_deref().map_or(0, hash_index_bytes));
}

/// The entry whose key bits equal `key_bits`, if any, in a small map's
/// `0..used` extent.
///
/// A Map never holds two SameValueZero-equal keys, so a bit-identical entry
/// is THE match, wherever it sits — no earlier entry can be content-equal to
/// it. The common string-keyed shape looks keys up with the very value they
/// were inserted with (`counts.set(k, …)` for a `k` read from the same array
/// or literal), and this pass finds those at a few instructions per entry
/// before any entry pays for a content comparison (#10697). `key_bits` is
/// already SameValueZero-normalized, as every stored key is.
///
/// The scan has no data-dependent exit. Every entry of the `used` extent is
/// compared and the matches are collected as a bit per slot, so the position
/// of the hit never reaches a branch: an early-exit scan over keys that are
/// looked up in no fixed order mispredicts about once per lookup, and a
/// mispredict costs far more than the few extra compares of a map this small.
/// Only the found/missing split remains, and the caller's data decides it,
/// not where the key sits. The lowest set bit is the first match, exactly
/// what the early-exit scan returned.
#[inline(always)]
unsafe fn find_identical_key(entries: *const f64, used: u32, key_bits: u64) -> Option<i32> {
    debug_assert!(used <= SIDE_TABLE_THRESHOLD);
    let mut hit: u32 = 0;
    for i in 0..used {
        hit |= ((ptr::read(entries.add((i as usize) * 2)).to_bits() == key_bits) as u32) << i;
    }
    if hit == 0 {
        None
    } else {
        Some(hit.trailing_zeros() as i32)
    }
}

unsafe fn find_string_key_index(map: *const MapHeader, key: *const StringHeader) -> i32 {
    let used = (*map).used;
    let key_value = boxed_heap_string_key(key);
    let key_bits = key_value.to_bits();

    if let Some(skey) = StrKey::decode(key_bits) {
        let entries = entries_ptr(map);
        if used <= SIDE_TABLE_THRESHOLD {
            if let Some(i) = find_identical_key(entries, used, key_bits) {
                return i;
            }
            for i in 0..used {
                let entry_bits = ptr::read(entries.add((i as usize) * 2)).to_bits();
                if skey.matches(key_bits, entry_bits) {
                    return i as i32;
                }
            }
            return -1;
        }
        if let Some(slot) = (*map).store.as_ref().map(|store| &store.strings) {
            return slot
                .find(skey.content_hash(), |i| {
                    i < used
                        && skey.matches_indexed(
                            key_bits,
                            ptr::read(entries.add(i as usize * 2)).to_bits(),
                        )
                })
                .map_or(-1, |i| i as i32);
        }
    }

    let entries = entries_ptr(map);
    for i in 0..used {
        let entry_key = ptr::read(entries.add((i as usize) * 2));
        if entry_key.to_bits() == MAP_HOLE_KEY_BITS {
            continue;
        }
        if jsvalue_eq(entry_key, key_value) {
            return i as i32;
        }
    }

    -1
}

/// Grow the entries array if needed (header stays at same address)
unsafe fn ensure_capacity(map: *mut MapHeader) -> bool {
    if (*map).used < (*map).capacity {
        return false;
    }
    // Full by EXTENT. Squeeze tombstones out first when they are at least a
    // fixed fraction of the buffer (R-MAP-COMPACT-FRACTION): each squeeze then
    // frees a quarter of the capacity, so its O(capacity) cost (index rebuild,
    // barrier replay) is amortized O(1) per insert whatever the size. Fewer
    // tombstones than that: double instead, or a size just under a power of
    // two would squeeze every `capacity - size` inserts.
    let tombstones = (*map).used - (*map).size;
    if tombstones > 0
        && tombstones >= (*map).capacity / MAP_COMPACT_TOMBSTONE_FRACTION
        && !map_foreach_is_active(map)
    {
        compact_map_entries(map);
        if (*map).used < (*map).capacity {
            return false;
        }
    }
    let capacity = (*map).capacity;

    // Double the capacity. RULE 3: bounded before the realloc is sized, and
    // with `capacity <= 2^31-1` the doubling can no longer wrap a `u32`.
    let new_capacity = crate::object::shape_rule3::checked_plus_four_word(
        capacity * 2,
        b"Map maximum size exceeded",
    );
    let _no_move = crate::gc::GcSuppressScope::new();
    let previous = (*map).store;
    let next = alloc_store(new_capacity as usize);
    ptr::copy_nonoverlapping(
        (*previous).entries,
        (*next).entries,
        (*map).used as usize * 2,
    );
    (*next).used = (*map).used as usize;
    (*next).numeric = std::mem::replace(&mut (*previous).numeric, NumericIndex::new());
    (*next).strings = std::mem::take(&mut (*previous).strings);
    (*next).pointers = std::mem::take(&mut (*previous).pointers);
    (*next).array_epoch = (*previous).array_epoch;
    (*next).arrays = (*previous).arrays.take();
    (*next).compaction = (*previous).compaction.take();
    #[cfg(test)]
    {
        (*next).pointer_rebuilds = (*previous).pointer_rebuilds;
    }
    // GC_STORE_AUDIT(BARRIERED): both published edges and every copied child
    // receive exact heap barriers; retiring the old holder stops its tracing.
    (*map).entries = (*next).entries;
    (*map).capacity = new_capacity;
    crate::gc::runtime_store_gc_ptr_slot(
        map as usize,
        std::ptr::addr_of_mut!((*map).store) as usize,
        next as usize,
    );
    crate::gc::replay_old_parent_slot_range_barriers(
        next as usize,
        (*next).entries as *mut u64,
        (*next).used * 2,
    );
    // GC_STORE_AUDIT(POINTER_FREE): Retired previous Map header entries alias is cleared to null; no new edge is introduced.
    (*previous).entries = ptr::null_mut();
    (*previous).used = 0;
    (*previous).capacity = 0;
    true
}

unsafe fn map_set_string_key_value(
    map: *mut MapHeader,
    key: *const StringHeader,
    value: f64,
) -> *mut MapHeader {
    let idx = find_string_key_index(map, key);

    if idx >= 0 {
        let entries = entries_ptr_mut(map);
        let value_slot = entries.add((idx as usize) * 2 + 1);
        // GC_STORE_AUDIT(BARRIERED): exact heap slot belongs to the owned store.
        crate::gc::runtime_store_gc_jsvalue_slot(
            (*map).store as usize,
            value_slot as usize,
            value.to_bits(),
        );
        return map;
    }

    // See js_map_set: ensure_capacity can fire a MOVING minor; root the key
    // (a heap string, which CAN move) and value across it and re-derive the
    // `*const StringHeader` before boxing. gh #6206.
    let scope = crate::gc::RuntimeHandleScope::new();
    let key_handle = scope.root_string_ptr(key);
    let value_handle = scope.root_nanbox_f64(value);
    let (grew, key) = key_handle.across_const::<StringHeader, _>(|| ensure_capacity(map));
    let value = value_handle.get_nanbox_f64();
    let size = (*map).size;
    let used = (*map).used;
    let entries = entries_ptr_mut(map);
    if grew && used > 0 {
        crate::gc::replay_old_parent_slot_range_barriers(
            (*map).store as usize,
            entries as *mut u64,
            used as usize * 2,
        );
    }

    let key_value = boxed_heap_string_key(key);
    let key_slot = entries.add((used as usize) * 2);
    let value_slot = entries.add((used as usize) * 2 + 1);
    // GC_STORE_AUDIT(EXTERNAL_BARRIERED): map append key/value slots use the shared external-slot helper.
    crate::gc::runtime_store_gc_jsvalue_slot(
        (*map).store as usize,
        key_slot as usize,
        key_value.to_bits(),
    );
    crate::gc::runtime_store_gc_jsvalue_slot(
        (*map).store as usize,
        value_slot as usize,
        value.to_bits(),
    );

    (*map).size = size + 1;
    (*map).used = used + 1;
    (*(*map).store).used = (*map).used as usize;

    if let Some(h) = string_content_hash(key_value.to_bits()) {
        (*(*map).store).strings.insert(h, used);
    }

    map
}

/// Run `op` on the RESOLVED collection and return the RECEIVER.
///
/// `Map.prototype.set` returns its receiver. For a `class X extends Map`
/// instance the two differ (#7570): the entry is written to the hidden backing
/// `MapHeader`, but `m.set(k, v)` must still evaluate to `m` — otherwise
/// chaining hands back the backing and `m.set(…) === m` is false.
///
/// The common case (receiver IS the collection) costs one pointer compare and
/// takes no handle scope. The subclass case roots the receiver, because it is a
/// movable `ObjectHeader` and `op` allocates.
#[inline]
fn map_op_returning_receiver(
    map: *mut MapHeader,
    op: impl FnOnce(*mut MapHeader),
) -> *mut MapHeader {
    let receiver = map_receiver_identity_mut(map);
    let resolved = clean_map_ptr_mut(map);
    if resolved.is_null() {
        return receiver;
    }
    if std::ptr::eq(resolved, receiver) {
        op(resolved);
        return receiver;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_raw_mut_ptr(receiver);
    let ((), receiver) = handle.across_mut::<MapHeader, _>(|| op(resolved));
    receiver
}

/// Set a key-value pair in the map
/// The map pointer is stable (never reallocated)
#[unsafe(no_mangle)]
pub extern "C" fn js_map_set(map: *mut MapHeader, key: f64, value: f64) -> *mut MapHeader {
    entry::set(map, key, value)
}

/// Shared tail for the `js_map_set_string_*` specializations: store into the
/// RESOLVED collection, return the RECEIVER (#7570 — see
/// [`map_op_returning_receiver`]).
#[inline]
fn map_set_string_returning_receiver(
    map: *mut MapHeader,
    key: *const StringHeader,
    value: f64,
) -> *mut MapHeader {
    map_op_returning_receiver(map, |map| unsafe {
        map_set_string_key_value(map, key, value);
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_set_number_key(
    map: *mut MapHeader,
    key: f64,
    value: f64,
) -> *mut MapHeader {
    let Some(key) = normalize_number_key_from_boxed(key) else {
        return js_map_set(map, key, value);
    };
    js_map_set(map, key, value)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_set_string_number(
    map: *mut MapHeader,
    key: *const StringHeader,
    value: f64,
) -> *mut MapHeader {
    map_set_string_returning_receiver(map, key, value)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_set_string_key(
    map: *mut MapHeader,
    key: *const StringHeader,
    value: f64,
) -> *mut MapHeader {
    map_set_string_returning_receiver(map, key, value)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_set_string_i32(
    map: *mut MapHeader,
    key: *const StringHeader,
    value: i32,
) -> *mut MapHeader {
    // A Number has one encoding: the raw double (exact for every i32).
    map_set_string_returning_receiver(map, key, value as f64)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_set_string_u32(
    map: *mut MapHeader,
    key: *const StringHeader,
    value: u32,
) -> *mut MapHeader {
    map_set_string_returning_receiver(map, key, f64::from(value))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_set_string_f32(
    map: *mut MapHeader,
    key: *const StringHeader,
    value: f32,
) -> *mut MapHeader {
    map_set_string_returning_receiver(map, key, f64::from(value))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_set_string_bool(
    map: *mut MapHeader,
    key: *const StringHeader,
    value: i32,
) -> *mut MapHeader {
    let value_bits = if value != 0 {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    };
    map_set_string_returning_receiver(map, key, f64::from_bits(value_bits))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_set_string_string(
    map: *mut MapHeader,
    key: *const StringHeader,
    value: *const StringHeader,
) -> *mut MapHeader {
    map_set_string_returning_receiver(map, key, boxed_heap_string_key(value))
}

/// Get a value from the map by key
/// Returns the value, or TAG_UNDEFINED if not found
#[unsafe(no_mangle)]
pub extern "C" fn js_map_get(map: *const MapHeader, key: f64) -> f64 {
    if let Some(map) = entry::plain_receiver(map) {
        return map_get_resolved(map, key);
    }
    entry::get_receiver_fallback(map, key)
}

/// `m.get(k)` that also reports the entry's value slot (0 when absent) through
/// `slot_out`, so a following `m.set(k, v)` on the same receiver and key bits
/// can store straight into it. See [`entry::get_with_slot`].
#[unsafe(no_mangle)]
pub extern "C" fn js_map_get_entry(map: *const MapHeader, key: f64, slot_out: *mut u64) -> f64 {
    entry::get_with_slot(map, key, slot_out)
}

#[inline(always)]
fn map_get_resolved(map: *const MapHeader, key: f64) -> f64 {
    unsafe { entry::get_resolved(map, key) }
}

#[inline(never)]
fn map_get_resolved_fallback(map: *const MapHeader, key: f64) -> f64 {
    unsafe {
        // `map_get_resolved` reaches here only after `identical_entry`
        // declined or missed, so the extent is not scanned again.
        let index = entry::find_entry_after_identity_miss(map, key);
        if index >= 0 {
            return map_read_entry_value(map, index);
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

#[inline(always)]
unsafe fn map_read_entry_value(map: *const MapHeader, index: i32) -> f64 {
    let slot = entries_ptr(map).add(index as usize * 2 + 1);
    let value = ptr::read(slot);
    if value.to_bits() & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return value;
    }
    heal_forwarded_array_value(map, slot, value)
}

crate::entry_contracts::kind_entry! {
    js_map_get_entry__Map, Map, fn(map: *const MapHeader, key: f64, slot_out: *mut u64) -> f64 {
        entry::get_with_slot_resolved(map, key, slot_out)
    }
}

crate::entry_contracts::kind_entry! {
    js_map_set__Map, Map, fn(map: *mut MapHeader, key: f64, value: f64) -> *mut MapHeader {
        entry::set_resolved(map, key, value)
    }
}

crate::entry_contracts::kind_entry! {
    js_map_has__Map, Map, fn(map: *const MapHeader, key: f64) -> i32 {
        // SAFETY: the kind contract: `map` is a live `GC_TYPE_MAP` cell.
        i32::from(unsafe { entry::js_map_has_proven(map, key) })
    }
}

crate::entry_contracts::kind_entry! {
    js_map_delete__Map, Map, fn(map: *mut MapHeader, key: f64) -> i32 {
        // SAFETY: as `js_map_has__Map`; `js_map_delete`'s plain-receiver arm.
        unsafe {
            let index = match entry::identical_entry(map, key) {
                Some(index) => index,
                None => entry::find_entry_after_identity_miss(map, key),
            };
            delete_entry_at_index(map, index)
        }
    }
}

crate::entry_contracts::kind_entry! {
    js_map_get__Map, Map, fn(map: *const MapHeader, key: f64) -> f64 {
        map_get_resolved(map, key)
    }
}

/// Rewrite a Map value that still names an Array growth stub to the live head.
///
/// `js_array_grow` preserves JavaScript identity by leaving a forwarding stub
/// at the old address, and codegen writes the grown head back only into the
/// binding it pushed through. A container that handed out the array — the
/// `componentData.get(type).push(v)` shape — keeps the stub, so every later
/// `get` returns it and every element access re-runs the tracked forwarding
/// resolver. That was the single largest runtime leaf on the ECS command
/// path. The stub and its target are both arrays the resolver validates, so
/// substituting the live head is unobservable (`===` already resolves
/// forwarding); the slot store goes through the ordinary external-slot
/// barrier. Non-pointers, non-arrays, and anything the cheap generation
/// classifier cannot place are returned untouched.
#[inline]
unsafe fn heal_forwarded_array_value(
    map: *const MapHeader,
    value_slot: *const f64,
    value: f64,
) -> f64 {
    let bits = value.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return value;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if raw < crate::gc::GC_HEADER_SIZE
        || raw % std::mem::align_of::<crate::gc::GcHeader>() != 0
        || !crate::value::addr_class::is_plausible_heap_addr(raw)
    {
        return value;
    }
    // A POINTER_TAG value in a Map entry was stored by the runtime and is kept
    // alive by the entry itself, so its header can be read after the band
    // check, exactly as codegen's inline array guards read it. Only the
    // forwarding bit is decided here; the full resolver validates the target.
    let header = (raw - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_array!((*header).obj_type)
        || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
    {
        return value;
    }
    let live = crate::array::clean_arr_ptr(raw as *const crate::array::ArrayHeader);
    if live.is_null() || live as usize == raw {
        return value;
    }
    let live_value = crate::value::js_nanbox_pointer(live as i64);
    // GC_STORE_AUDIT(BARRIERED): exact heap slot belongs to the owned store.
    crate::gc::runtime_store_gc_jsvalue_slot(
        (*map).store as usize,
        value_slot as usize,
        live_value.to_bits(),
    );
    live_value
}

/// Fast `Map.get`/`ReadonlyMap.get` for a declared structural receiver.
///
/// A TypeScript collection annotation does not prove Perry's native layout.
/// Genuine `GC_TYPE_MAP` receivers bypass generic property/method dispatch;
/// structural objects, proxies, subclasses, primitives, and nullish values
/// retain ordinary `receiver.get(key)` behavior on a brand miss.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_declared_map_get(receiver: f64, key: f64) -> f64 {
    let receiver_value = crate::value::JSValue::from_bits(receiver.to_bits());
    if receiver_value.is_pointer() {
        let raw = receiver_value.as_pointer::<MapHeader>();
        // An own key or an own `[[Prototype]]` (a subclass instance, a
        // relinked receiver) withdraws the builtin; private metadata does not.
        if matches!(
            crate::value::addr_class::try_read_gc_header(raw as usize),
            Some(header) if header.obj_type == crate::gc::GC_TYPE_MAP
        ) && !crate::object::cell_meta::builtin_cell_has_own_key_or_proto(
            raw as usize,
            crate::gc::GC_TYPE_MAP,
        )
            && crate::object::builtin_proto::pristine(
                crate::object::builtin_proto::BuiltinProto::Map,
            )
        {
            return map_get_resolved(raw, key);
        }
    }

    // Generic dispatch can allocate and re-enter generated code. Keep both
    // operands rooted and refresh them before crossing that boundary.
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_handle = scope.root_nanbox_f64(receiver);
    let key_handle = scope.root_nanbox_f64(key);
    let method =
        crate::object::method_call::spec_get_value(receiver_handle.get_nanbox_f64(), b"get");
    // Get may run an accessor that collects. Refresh both operands before
    // calling the selected value, including a borrowed builtin method.
    let refreshed_receiver = receiver_handle.get_nanbox_f64();
    let refreshed_key = key_handle.get_nanbox_f64();
    crate::object::method_call::js_method_call_value(method, refreshed_receiver, &refreshed_key, 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_get_number_key(map: *const MapHeader, key: f64) -> f64 {
    let Some(key) = normalize_number_key_from_boxed(key) else {
        return js_map_get(map, key);
    };
    js_map_get(map, key)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_get_string_key(map: *const MapHeader, key: *const StringHeader) -> f64 {
    let map = clean_map_ptr(map);
    if map.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe {
        let idx = find_string_key_index(map, key);

        if idx >= 0 {
            let entries = entries_ptr(map);
            return ptr::read(entries.add((idx as usize) * 2 + 1));
        }

        f64::from_bits(TAG_UNDEFINED)
    }
}

/// Check if the map has a key
/// Returns 1 if found, 0 if not found
#[unsafe(no_mangle)]
pub extern "C" fn js_map_has(map: *const MapHeader, key: f64) -> i32 {
    if let Some(map) = entry::plain_receiver(map) {
        // Same shape as `js_map_get`: the bit-identity pass answers a hit, and
        // only a miss normalizes the key and decides it, without scanning the
        // small extent again.
        unsafe {
            let index = match entry::identical_entry(map, key) {
                Some(index) => index,
                None => entry::find_entry_after_identity_miss(map, key),
            };
            return (index >= 0) as i32;
        }
    }
    map_has_receiver_fallback(map, key)
}

#[inline(never)]
fn map_has_receiver_fallback(map: *const MapHeader, key: f64) -> i32 {
    let map = clean_map_ptr(map);
    if map.is_null() {
        return 0;
    }
    let key = normalize_zero(key);
    unsafe {
        if find_key_index(map, key) >= 0 {
            1
        } else {
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_has_number_key(map: *const MapHeader, key: f64) -> i32 {
    let Some(key) = normalize_number_key_from_boxed(key) else {
        return js_map_has(map, key);
    };
    js_map_has(map, key)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_has_string_key(map: *const MapHeader, key: *const StringHeader) -> i32 {
    let map = clean_map_ptr(map);
    if map.is_null() {
        return 0;
    }
    unsafe {
        if find_string_key_index(map, key) >= 0 {
            1
        } else {
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_delete_string_key(map: *mut MapHeader, key: *const StringHeader) -> i32 {
    let map = clean_map_ptr_mut(map);
    if map.is_null() {
        return 0;
    }
    unsafe {
        let idx = find_string_key_index(map, key);
        delete_entry_at_index(map, idx)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_map_delete_number_key(map: *mut MapHeader, key: f64) -> i32 {
    let Some(key) = normalize_number_key_from_boxed(key) else {
        return js_map_delete(map, key);
    };
    js_map_delete(map, key)
}

// Codegen emits these string-key typed lowering helpers directly from
// generated LLVM IR. Keep roots prevent whole-program LTO/dead-strip from
// removing the exported symbols when the Rust crate graph has no caller.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_SET_STRING_NUMBER: extern "C" fn(
    *mut MapHeader,
    *const StringHeader,
    f64,
) -> *mut MapHeader = js_map_set_string_number;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_SET_NUMBER_KEY: extern "C" fn(*mut MapHeader, f64, f64) -> *mut MapHeader =
    js_map_set_number_key;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_SET_STRING_KEY: extern "C" fn(
    *mut MapHeader,
    *const StringHeader,
    f64,
) -> *mut MapHeader = js_map_set_string_key;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_SET_STRING_I32: extern "C" fn(
    *mut MapHeader,
    *const StringHeader,
    i32,
) -> *mut MapHeader = js_map_set_string_i32;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_SET_STRING_U32: extern "C" fn(
    *mut MapHeader,
    *const StringHeader,
    u32,
) -> *mut MapHeader = js_map_set_string_u32;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_SET_STRING_F32: extern "C" fn(
    *mut MapHeader,
    *const StringHeader,
    f32,
) -> *mut MapHeader = js_map_set_string_f32;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_SET_STRING_BOOL: extern "C" fn(
    *mut MapHeader,
    *const StringHeader,
    i32,
) -> *mut MapHeader = js_map_set_string_bool;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_SET_STRING_STRING: extern "C" fn(
    *mut MapHeader,
    *const StringHeader,
    *const StringHeader,
) -> *mut MapHeader = js_map_set_string_string;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_GET_STRING_KEY: extern "C" fn(*const MapHeader, *const StringHeader) -> f64 =
    js_map_get_string_key;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_GET_ENTRY: extern "C" fn(*const MapHeader, f64, *mut u64) -> f64 =
    js_map_get_entry;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_GET_NUMBER_KEY: extern "C" fn(*const MapHeader, f64) -> f64 =
    js_map_get_number_key;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_HAS_STRING_KEY: extern "C" fn(*const MapHeader, *const StringHeader) -> i32 =
    js_map_has_string_key;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_HAS_NUMBER_KEY: extern "C" fn(*const MapHeader, f64) -> i32 =
    js_map_has_number_key;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_DELETE_STRING_KEY: extern "C" fn(*mut MapHeader, *const StringHeader) -> i32 =
    js_map_delete_string_key;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_DELETE_NUMBER_KEY: extern "C" fn(*mut MapHeader, f64) -> i32 =
    js_map_delete_number_key;

/// Delete a key from the map
/// Returns 1 if deleted, 0 if key not found
#[unsafe(no_mangle)]
pub extern "C" fn js_map_delete(map: *mut MapHeader, key: f64) -> i32 {
    if let Some(map) = entry::plain_receiver(map as *const MapHeader) {
        let map = map as *mut MapHeader;
        unsafe {
            let index = match entry::identical_entry(map, key) {
                Some(index) => index,
                None => entry::find_entry_after_identity_miss(map, key),
            };
            return delete_entry_at_index(map, index);
        }
    }
    map_delete_receiver_fallback(map, key)
}

#[inline(never)]
fn map_delete_receiver_fallback(map: *mut MapHeader, key: f64) -> i32 {
    let map = clean_map_ptr_mut(map);
    if map.is_null() {
        return 0;
    }
    let key = normalize_zero(key);
    unsafe {
        let idx = find_key_index(map, key);
        delete_entry_at_index(map, idx)
    }
}

unsafe fn delete_entry_at_index(map: *mut MapHeader, idx: i32) -> i32 {
    if idx < 0 {
        return 0;
    }
    let size = (*map).size;
    let idx = idx as usize;
    if idx >= (*map).used as usize {
        return 0;
    }
    let entries = entries_ptr_mut(map);
    let deleted_key = ptr::read(entries.add(idx * 2));

    // O(1) ordered delete (#2831 preserved): survivors keep their RAW entry
    // indices, so nothing shifts, nothing is memmoved, no span barrier over
    // the tail, and no side-index offsets need repairing — the three O(n)
    // costs that made emptying an N-entry map O(N²) (18.7x node on the ECS
    // archetype-migration row). The entry is TOMBSTONED: its key slot takes
    // the reserved hole marker (never a legal stored key — `normalize_zero`
    // canonicalizes a leaked hole to `undefined`), and its value slot is
    // cleared through the barriered store so SATB marking still shades the
    // overwritten child. Iteration walks raw indices and skips holes;
    // delete-then-re-add still appends at the end. Tombstones are squeezed
    // out when they outnumber the live entries, or on growth.
    crate::gc::runtime_store_gc_jsvalue_slot(
        (*map).store as usize,
        entries.add(idx * 2) as usize,
        MAP_HOLE_KEY_BITS,
    );
    crate::gc::runtime_store_gc_jsvalue_slot(
        (*map).store as usize,
        entries.add(idx * 2 + 1) as usize,
        crate::value::TAG_UNDEFINED,
    );

    (*map).size = size - 1;
    forget_map_index_entry(map, deleted_key, idx as u32);
    if idx as u32 == (*map).first_live {
        // R-ITER-FIRST-LIVE: the first live entry died; step over it and
        // the holes behind it. Each raw index is stepped over at most once
        // between squeezes, so this is O(1) amortized per delete.
        let used = (*map).used;
        let entries = entries_ptr(map);
        let mut first = idx as u32 + 1;
        while first < used
            && ptr::read(entries.add(first as usize * 2)).to_bits() == MAP_HOLE_KEY_BITS
        {
            first += 1;
        }
        (*map).first_live = first;
    }

    let used = (*map).used;
    if used >= 16 && (*map).size < used / 2 && !map_foreach_is_active(map) {
        compact_map_entries(map);
    }
    1
}

/// Forget ONE deleted key from whichever side index holds it. Raw entry
/// indices are stable under tombstoned deletes, so — unlike the pre-tombstone
/// repair — no surviving offset is touched.
unsafe fn forget_map_index_entry(map: *mut MapHeader, deleted_key: f64, deleted_idx: u32) {
    let deleted_bits = deleted_key.to_bits();

    if is_safe_numeric_key(deleted_bits) {
        if let Some(index) = (*map).store.as_mut().map(|store| &mut store.numeric) {
            index.remove(&NumericKey(deleted_bits));
        }
        return;
    }
    if is_string_like(deleted_bits) {
        if let Some(h) = string_content_hash(deleted_bits) {
            if let Some(index) = (*map).store.as_mut().map(|store| &mut store.strings) {
                index.remove(h, deleted_idx);
            }
        }
        return;
    }
    if is_ptr_index_key(deleted_bits) {
        if let Some(store) = (*map).store.as_mut() {
            let before = hash_index_bytes(&store.pointers);
            store.pointers.remove(&MapPtrKey(deleted_key));
            note_index_bytes_changed(before, hash_index_bytes(&store.pointers));
            if let Some(arrays) = store.arrays.as_mut() {
                if crate::array::is_array_value_bits(deleted_bits) {
                    if let Some(token) = crate::array::array_identity_token(deleted_bits, false) {
                        arrays.remove(&token);
                    }
                }
            }
        }
    }
}

/// Rebuild ONLY the pointer-key index for `map` from its current entries
/// buffer. The numeric index (raw bits, no pointers) and string index
/// (content hash + u32 entry offsets) are stable across GC moves, so the
/// GC rewrite hook needs to refresh just this table.
unsafe fn rebuild_map_ptr_index(map: *mut MapHeader) {
    rebuild_owned_map_ptr_index((*map).store.cast());
}
#[cfg(test)]
pub(crate) fn rebuild_map_ptr_index_for_gc(map: *mut MapHeader) {
    if !map.is_null() {
        unsafe {
            rebuild_owned_map_ptr_index((*map).store.cast());
        }
    }
}
pub(crate) unsafe fn rebuild_owned_map_ptr_index(store: *mut u8) {
    let Some(store) = store.cast::<MapStore>().as_mut() else {
        return;
    };
    if store.entries.is_null() || store.used > store.capacity {
        return;
    }
    if store.pointers.iter().all(|(key, &index)| {
        (index as usize) < store.used
            && ptr::read(store.entries.add(index as usize * 2)).to_bits() == key.0.to_bits()
    }) {
        return;
    }
    #[cfg(test)]
    {
        store.pointer_rebuilds += 1;
    }
    let slot = &mut store.pointers;
    let before = hash_index_bytes(slot);
    slot.clear();
    for i in 0..store.used {
        let key = ptr::read(store.entries.add(i * 2));
        if is_ptr_index_key(key.to_bits()) {
            slot.insert(MapPtrKey(key), i as u32);
        }
    }
    note_index_bytes_changed(before, hash_index_bytes(slot));
}

/// Clear all entries from the map
#[unsafe(no_mangle)]
pub extern "C" fn js_map_clear(map: *mut MapHeader) {
    let map = clean_map_ptr_mut(map);
    if map.is_null() {
        return;
    }
    // Every index this function resets mirrors the entries exactly (insert,
    // delete, clear and the GC rewrites keep them in step), so an already-empty
    // map has nothing to reset: the per-entity `adds.clear(); removes.clear()`
    // of a change set is this case half the time.
    let size = unsafe { (*map).size };
    let used = unsafe { (*map).used };
    if size == 0 {
        if !map_foreach_is_active(map) && used > 0 {
            unsafe {
                (*map).used = 0;
                (*map).first_live = 0;
                (*(*map).store).used = (*map).used as usize;
                note_map_compaction(map, RemovedSlots::Prefix(used));
            }
        }
        return;
    }
    unsafe {
        (*map).size = 0;
        if map_foreach_is_active(map) {
            // Preserve the raw [[MapData]] extent while a forEach cursor names
            // it. Clearing turns each live pair into a tombstone; entries
            // appended by the callback remain after the old extent and are
            // visited by the continuing walk.
            let entries = entries_ptr_mut(map);
            for i in 0..used as usize {
                if ptr::read(entries.add(i * 2)).to_bits() != MAP_HOLE_KEY_BITS {
                    crate::gc::runtime_store_gc_jsvalue_slot(
                        (*map).store as usize,
                        entries.add(i * 2) as usize,
                        MAP_HOLE_KEY_BITS,
                    );
                    crate::gc::runtime_store_gc_jsvalue_slot(
                        (*map).store as usize,
                        entries.add(i * 2 + 1) as usize,
                        crate::value::TAG_UNDEFINED,
                    );
                }
            }
        } else {
            // Discarding the extent moves nothing, but a live raw-index
            // cursor must restart at 0 to see what is appended next (spec:
            // the [[MapData]] list is emptied in place, later adds are
            // visited), so record it as a squeeze of the whole extent.
            // GCCONC slice 3 (SATB): the whole extent leaves the map.
            crate::gc::satb_log_range(entries_ptr_mut(map) as *const u64, used as usize * 2);
            (*map).used = 0;
            (*map).first_live = 0;
            (*(*map).store).used = (*map).used as usize;
            note_map_compaction(map, RemovedSlots::Prefix(used));
        }
    }
    unsafe {
        if let Some(index) = (*map).store.as_mut().map(|store| &mut store.numeric) {
            index.clear();
        }
    }
    unsafe {
        if let Some(slot) = (*map).store.as_mut().map(|store| &mut store.strings) {
            slot.clear();
        }
    };
    unsafe {
        if let Some(store) = (*map).store.as_mut() {
            let before = hash_index_bytes(&store.pointers);
            store.pointers.clear();
            if let Some(arrays) = store.arrays.as_mut() {
                arrays.clear();
            }
            note_index_bytes_changed(before, hash_index_bytes(&store.pointers));
        }
    };
}

/// Read the key at entry index `idx` of `map`. Used by perry-hir's
/// `for (const [k, v] of mapExpr)` fast path to avoid materializing
/// pair Arrays via `js_map_entries`. Returns `TAG_UNDEFINED` for an
/// out-of-range index or null map; the caller is expected to bound
/// the loop by `js_map_size`.
#[unsafe(no_mangle)]
pub extern "C" fn js_map_entry_key_at(map: *const MapHeader, idx: u32) -> f64 {
    let map = clean_map_ptr(map);
    if map.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe {
        // LIVE-index accessor (#9462 / #9504): `idx` counts live entries, the
        // contract `js_array_length` (== `size`) pairs with for the
        // array-like `map[i]` read, `console.table` and collection equality.
        // Tombstones are squeezed first so raw index == live index — a one-off
        // O(n) on a holey collection for those paths only, and RECORDED in the
        // compaction log, so a `for…of` cursor open on this map rebases
        // exactly. The walkers themselves never come here: they read through
        // `js_map_entry_key_raw_at`, which never compacts (a compaction per
        // observed hole is what made delete-during-`for…of` O(n) per delete).
        //
        // While a `forEach` walk is active the squeeze is DEFERRED instead —
        // that walk's raw counter is not epoch-rebased, so compacting under it
        // (a callback that deletes an earlier entry and then reads `map[j]`)
        // shifted the survivors below its counter and it skipped entries. The
        // live index is translated by stepping over holes, and the outermost
        // walk's completion performs the deferred squeeze as it already does
        // for the delete path.
        let Some(raw) = live_index_to_raw(map, idx) else {
            return f64::from_bits(TAG_UNDEFINED);
        };
        let entries = entries_ptr(map);
        ptr::read(entries.add(raw as usize * 2))
    }
}

/// Resolve a LIVE entry index onto the raw entries buffer for the live-index
/// accessors: squeeze first when no `forEach` walk is active (so raw == live
/// and the read is O(1)), otherwise leave the layout alone and step over the
/// tombstones (O(idx)). `None` past the live size.
unsafe fn live_index_to_raw(map: *const MapHeader, idx: u32) -> Option<u32> {
    if idx >= (*map).size {
        return None;
    }
    if !map_foreach_is_active(map) {
        compact_if_holey(map as *mut MapHeader);
        return Some(idx);
    }
    let used = (*map).used;
    let entries = entries_ptr(map);
    let mut live = 0u32;
    let mut raw = (*map).first_live;
    while raw < used {
        if ptr::read(entries.add(raw as usize * 2)).to_bits() != MAP_HOLE_KEY_BITS {
            if live == idx {
                return Some(raw);
            }
            live += 1;
        }
        raw += 1;
    }
    None
}

/// RAW twin of `js_map_entry_key_at` for the raw-index walkers (the `for…of`
/// fast path's `MapEntryKeyAt` lowering): bounded by the raw extent `used`,
/// never compacts. The index comes from `js_map_cursor_next`, which only
/// ever yields a LIVE raw index, so no hole reaches user code.
#[unsafe(no_mangle)]
pub extern "C" fn js_map_entry_key_raw_at(map: *const MapHeader, idx: u32) -> f64 {
    let map = clean_map_ptr(map);
    if map.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe {
        if idx >= (*map).used {
            return f64::from_bits(TAG_UNDEFINED);
        }
        let entries = entries_ptr(map);
        ptr::read(entries.add(idx as usize * 2))
    }
}
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_MAP_ENTRY_KEY_RAW_AT: extern "C" fn(*const MapHeader, u32) -> f64 =
    js_map_entry_key_raw_at;

/// Companion to `js_map_entry_key_at` — read the value at entry index `idx`.
#[unsafe(no_mangle)]
pub extern "C" fn js_map_entry_value_at(map: *const MapHeader, idx: u32) -> f64 {
    let map = clean_map_ptr(map);
    if map.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe {
        // Live-index accessor — see `js_map_entry_key_at`.
        let Some(raw) = live_index_to_raw(map, idx) else {
            return f64::from_bits(TAG_UNDEFINED);
        };
        let entries = entries_ptr(map);
        ptr::read(entries.add(raw as usize * 2 + 1))
    }
}

/// RAW twin of `js_map_entry_value_at` for the raw-index walkers: bounded by
/// `used`, never compacts.
#[unsafe(no_mangle)]
pub extern "C" fn js_map_entry_value_raw_at(map: *const MapHeader, idx: u32) -> f64 {
    let map = clean_map_ptr(map);
    if map.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe {
        if idx >= (*map).used {
            return f64::from_bits(TAG_UNDEFINED);
        }
        let entries = entries_ptr(map);
        ptr::read(entries.add(idx as usize * 2 + 1))
    }
}
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_MAP_ENTRY_VALUE_RAW_AT: extern "C" fn(*const MapHeader, u32) -> f64 =
    js_map_entry_value_raw_at;

/// Get the entries of a map as an array of [key, value] pairs
/// Returns an array where each element is a 2-element array [key, value]
#[unsafe(no_mangle)]
pub extern "C" fn js_map_entries(map: *const MapHeader) -> *mut crate::array::ArrayHeader {
    let map = clean_map_ptr(map);
    if map.is_null() {
        return crate::array::js_array_alloc(0);
    }
    unsafe { compact_if_holey(map as *mut MapHeader) };
    let scope = crate::gc::RuntimeHandleScope::new();
    let map_handle = scope.root_raw_const_ptr(map);
    unsafe {
        let map = map_handle.get_raw_const_ptr::<MapHeader>();
        let size = (*map).size as usize;

        // Outer Array sized exactly to hold N pair pointers — set length
        // up front so we can write directly into the elements buffer
        // instead of going through `js_array_push_f64` per pair.
        let result = crate::array::js_array_alloc_with_length(size as u32);
        let result_handle = scope.root_raw_mut_ptr(result);
        maybe_force_helper_gc_for_test();

        for i in 0..size {
            // Inner pair Array: allocate via js_array_alloc (which floors
            // to MIN_ARRAY_CAPACITY), then write key/value/length directly.
            // Skips the two `js_array_push_f64` calls per pair (each does
            // its own bounds + capacity check).
            // Allocating pair array + map re-read as one combinator (#7341).
            let (pair, map) =
                map_handle.across_const::<MapHeader, _>(|| crate::array::js_array_alloc(2));
            let entries = entries_ptr(map);
            let key = ptr::read(entries.add(i * 2));
            let value = ptr::read(entries.add(i * 2 + 1));
            // GC_STORE_AUDIT(BARRIERED): pair array key slot uses the shared array slot-store helper.
            crate::array::store_array_slot(pair, 0, key.to_bits());
            // GC_STORE_AUDIT(BARRIERED): pair array value slot uses the shared array slot-store helper.
            crate::array::store_array_slot(pair, 1, value.to_bits());
            (*pair).length = 2;
            crate::array::rebuild_array_layout_exact(pair);

            // Write the NaN-boxed pair pointer directly into the outer
            // array's element slot — no push.
            let pair_boxed = crate::value::js_nanbox_pointer(pair as i64);
            let result = result_handle.get_raw_mut_ptr::<crate::array::ArrayHeader>();
            // GC_STORE_AUDIT(BARRIERED): outer entries array slot uses the shared array slot-store helper.
            crate::array::store_array_slot(result, i, pair_boxed.to_bits());
        }
        let result = result_handle.get_raw_mut_ptr::<crate::array::ArrayHeader>();
        crate::array::rebuild_array_layout_exact(result);

        crate::array::mark_materialized_iterator(result, 1)
    }
}

/// Get the keys of a map as an array
#[unsafe(no_mangle)]
pub extern "C" fn js_map_keys(map: *const MapHeader) -> *mut crate::array::ArrayHeader {
    let map = clean_map_ptr(map);
    if map.is_null() {
        return crate::array::js_array_alloc(0);
    }
    unsafe { compact_if_holey(map as *mut MapHeader) };
    let scope = crate::gc::RuntimeHandleScope::new();
    let map_handle = scope.root_raw_const_ptr(map);
    unsafe {
        let map = map_handle.get_raw_const_ptr::<MapHeader>();
        let size = (*map).size as usize;
        let array = crate::array::js_array_alloc(size as u32);
        let result_handle = scope.root_raw_mut_ptr(array);
        maybe_force_helper_gc_for_test();

        for i in 0..size {
            let map = map_handle.get_raw_const_ptr::<MapHeader>();
            let entries = entries_ptr(map);
            let key = ptr::read(entries.add(i * 2));
            let array = result_handle.get_raw_mut_ptr::<crate::array::ArrayHeader>();
            // GC_STORE_AUDIT(BARRIERED): map keys array slot uses the shared array slot-store helper.
            crate::array::store_array_slot(array, i, key.to_bits());
            (*array).length = (i + 1) as u32;
        }

        let array = result_handle.get_raw_mut_ptr::<crate::array::ArrayHeader>();
        crate::array::mark_materialized_iterator(array, 1)
    }
}

/// Get the values of a map as an array
#[unsafe(no_mangle)]
pub extern "C" fn js_map_values(map: *const MapHeader) -> *mut crate::array::ArrayHeader {
    let map = clean_map_ptr(map);
    if map.is_null() {
        return crate::array::js_array_alloc(0);
    }
    unsafe { compact_if_holey(map as *mut MapHeader) };
    let scope = crate::gc::RuntimeHandleScope::new();
    let map_handle = scope.root_raw_const_ptr(map);
    unsafe {
        let map = map_handle.get_raw_const_ptr::<MapHeader>();
        let size = (*map).size as usize;
        let array = crate::array::js_array_alloc(size as u32);
        let result_handle = scope.root_raw_mut_ptr(array);
        maybe_force_helper_gc_for_test();

        for i in 0..size {
            let map = map_handle.get_raw_const_ptr::<MapHeader>();
            let entries = entries_ptr(map);
            let value = ptr::read(entries.add(i * 2 + 1));
            let array = result_handle.get_raw_mut_ptr::<crate::array::ArrayHeader>();
            // GC_STORE_AUDIT(BARRIERED): map values array slot uses the shared array slot-store helper.
            crate::array::store_array_slot(array, i, value.to_bits());
            (*array).length = (i + 1) as u32;
        }

        let array = result_handle.get_raw_mut_ptr::<crate::array::ArrayHeader>();
        crate::array::mark_materialized_iterator(array, 1)
    }
}

/// Copy all entries of a source Map into a freshly-allocated Map.
/// Used by `js_map_from_array` for the `new Map(otherMap)` case: a Map is
/// itself iterable in JS and yields `[key, value]` pairs, so cloning must
/// preserve every entry rather than treat the MapHeader bytes as an
/// ArrayHeader (which read `size`/`capacity` as `length`/`capacity` and
/// produced an empty Map — the root cause of effect's `FiberRefs.updateAs`
/// dropping every fiber-ref except the one being set; see #33/#321).
fn copy_map_into_new(src: *const MapHeader) -> *mut MapHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let src = clean_map_ptr(src);
    if src.is_null() {
        return js_map_alloc(4);
    }
    unsafe { compact_if_holey(src as *const MapHeader as *mut MapHeader) };
    let src_handle = scope.root_raw_const_ptr(src);
    let size = unsafe {
        let s = src_handle.get_raw_const_ptr::<MapHeader>();
        (*s).size as usize
    };
    let map = js_map_alloc(size.max(4) as u32);
    let map_handle = scope.root_raw_mut_ptr(map);
    for i in 0..size {
        let (key, value) = unsafe {
            let s = src_handle.get_raw_const_ptr::<MapHeader>();
            if i >= (*s).size as usize {
                break;
            }
            let entries = entries_ptr(s);
            (
                ptr::read(entries.add(i * 2)),
                ptr::read(entries.add(i * 2 + 1)),
            )
        };
        let map = map_handle.get_raw_mut_ptr::<MapHeader>();
        js_map_set(map, key, value);
    }
    map_handle.get_raw_mut_ptr::<MapHeader>()
}

/// Create a new Map from an iterable source. Two shapes are supported:
/// - an array of `[key, value]` pair arrays (`new Map([["a", 1]])`), and
/// - another Map (`new Map(otherMap)`), whose entries are copied directly.
///
/// The Map case is detected first because a MapHeader and an ArrayHeader
/// share the same `(u32, u32)` prefix but mean different things, so casting
/// a Map to ArrayHeader silently mis-reads it. Codegen passes the raw
/// (unboxed) pointer here for both `Expr::MapNewFromArray` shapes.
#[unsafe(no_mangle)]
pub extern "C" fn js_map_from_array(arr: *const crate::array::ArrayHeader) -> *mut MapHeader {
    // `new Map(otherMap)`: a Map is iterable and yields [k, v] pairs. The
    // Type check (GcHeader.obj_type plus allocation-start validation) is robust
    // against false positives from the shared header prefix.
    if !arr.is_null() && crate::map::is_registered_map(arr as usize) {
        return copy_map_into_new(arr as *const MapHeader);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_handle = if arr.is_null() {
        None
    } else {
        Some(scope.root_raw_const_ptr(arr))
    };
    let map = js_map_alloc(4);
    let map_handle = scope.root_raw_mut_ptr(map);
    if arr.is_null() {
        return map_handle.get_raw_mut_ptr::<MapHeader>();
    }
    maybe_force_helper_gc_for_test();
    let arr = arr_handle
        .as_ref()
        .expect("non-null array should have a runtime handle")
        .get_raw_const_ptr::<crate::array::ArrayHeader>();
    let len = crate::array::js_array_length(arr);
    for i in 0..len {
        let arr = arr_handle
            .as_ref()
            .expect("non-null array should have a runtime handle")
            .get_raw_const_ptr::<crate::array::ArrayHeader>();
        // Each entry must itself be a 2-element array [key, value].
        // Array elements are stored as f64 NaN-boxed values; nested arrays
        // come through as POINTER_TAG-boxed f64 values.
        let entry_val = crate::array::js_array_get_f64(arr, i);
        let entry_bits = entry_val.to_bits();
        // Extract the inner array pointer (strip NaN-box tag if present).
        let upper = entry_bits >> 48;
        let inner_ptr = if upper == 0x7FFD || upper == 0x7FFF || upper == 0x7FFA {
            // NaN-boxed pointer
            (entry_bits & 0x0000_FFFF_FFFF_FFFF) as *const crate::array::ArrayHeader
        } else if upper == 0x0000 {
            let lower = entry_bits & 0x0000_FFFF_FFFF_FFFF;
            if lower > 0x10000 {
                lower as *const crate::array::ArrayHeader
            } else {
                continue;
            }
        } else {
            continue;
        };
        if inner_ptr.is_null() {
            continue;
        }
        let inner_len = crate::array::js_array_length(inner_ptr);
        if inner_len < 2 {
            continue;
        }
        let key = crate::array::js_array_get_f64(inner_ptr, 0);
        let value = crate::array::js_array_get_f64(inner_ptr, 1);
        let map = map_handle.get_raw_mut_ptr::<MapHeader>();
        js_map_set(map, key, value);
    }
    map_handle.get_raw_mut_ptr::<MapHeader>()
}

/// `new Map(init)` with full `AddEntriesFromIterable` semantics (issue #2770).
///
/// Takes the NaN-boxed init value (not a pre-unboxed array pointer) so it can
/// classify the argument exactly like Node:
/// - `null`/`undefined` → empty Map,
/// - another Map / Set / Array / string / custom iterable → consume its
///   yielded values,
/// - non-iterable (number, boolean, bigint, symbol, function, plain object
///   without `[Symbol.iterator]`) → throw
///   `TypeError: <type> ... is not iterable (...)`.
///
/// Each yielded value must be an *object* (array or plain object). Its `[0]`
/// and `[1]` properties become the entry key/value (missing → `undefined`),
/// so `new Map([['k']])` and `new Map([[]])` keep entries with `undefined`
/// components. A non-object yielded value throws
/// `TypeError: Iterator value <v> is not an entry object`.
///
/// The `new Map(existingMap)` fast path is preserved via `js_for_of_to_array`
/// (Maps materialize to their `[k, v]` pair arrays) inside `classify_init`.
#[unsafe(no_mangle)]
pub extern "C" fn js_map_from_iterable(value: f64) -> *mut MapHeader {
    map_init_iterable(js_map_alloc(4), value)
}

/// The sole iterable initializer, on the receiver with its final prototype.
pub(crate) fn map_init_iterable(map: *mut MapHeader, value: f64) -> *mut MapHeader {
    use crate::collection_iter::{constructor_iter, ConstructorIter};

    // The constructor returns before Get(map, "set") for a nullish iterable.
    // In particular, a throwing accessor installed on Map.prototype.set must
    // not affect `new Map()` / `new Map(null)`.
    if crate::collection_iter::is_null_or_undefined(value) {
        return map;
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let value_handle = scope.root_nanbox_f64(value);
    let map_handle = scope.root_raw_mut_ptr(map);

    // R-UNBORN-CALL: an unborn `%Map.prototype%` holds its declared `set`,
    // which runs natively below; no `Get`, so no birth.
    let declared = crate::collection_iter::constructor_adder_declared(
        crate::object::BuiltinConstructorIdentity::Map,
        map_handle.get_raw_mut_ptr::<MapHeader>() as usize,
        b"set",
    );
    let adder = if declared {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        crate::collection_iter::require_callable(
            map_handle.with_mut_ptr::<MapHeader, _>(|map| {
                crate::collection_iter::constructor_adder(
                    "set",
                    crate::value::js_nanbox_pointer(map as i64),
                )
            }),
            "Map.prototype.set",
        )
    };
    let adder = crate::collection_iter::normalize_callable_value(adder);
    let adder_handle = scope.root_nanbox_f64(adder);

    fn add_entry(
        map_handle: crate::gc::RuntimeHandle<'_>,
        adder_handle: crate::gc::RuntimeHandle<'_>,
        declared: bool,
        entry: f64,
        iter_to_close: Option<f64>,
    ) {
        if !crate::collection_iter::is_entry_object(entry) {
            if let Some(iter) = iter_to_close {
                crate::collection_iter::iterator_close(iter);
            }
            crate::collection_iter::throw_not_entry_object(entry);
        }
        let entry_bits = entry.to_bits() as i64;
        let pair = crate::collection_iter::call_capturing_throw(|| {
            let key = crate::object::js_object_get_index_polymorphic(entry_bits, 0.0);
            let val = crate::object::js_object_get_index_polymorphic(entry_bits, 1.0);
            let args = [key, val];
            let adder = adder_handle.get_nanbox_f64();
            let map = map_handle.get_raw_mut_ptr::<MapHeader>();
            if declared || crate::object::is_builtin_map_set_value(adder) {
                crate::map::js_map_set(map, key, val);
                f64::from_bits(crate::value::TAG_UNDEFINED)
            } else {
                let map_value = crate::value::js_nanbox_pointer(map as i64);
                crate::collection_iter::call_with_this_capturing_throw(adder, map_value, &args)
                    .unwrap_or_else(|exc| crate::exception::rethrow_caught(exc))
            }
        });
        if let Err(exc) = pair {
            if let Some(iter) = iter_to_close {
                crate::collection_iter::iterator_close(iter);
            }
            crate::exception::rethrow_caught(exc);
        }
    }

    let (source, map_after_classify) =
        map_handle.across_mut::<MapHeader, _>(|| constructor_iter(value_handle.get_nanbox_f64()));
    match source {
        ConstructorIter::Empty => map_after_classify,
        ConstructorIter::Array(arr_value) => {
            let arr_handle = scope.root_nanbox_f64(arr_value);
            let arr_ptr = crate::value::js_nanbox_get_pointer(arr_handle.get_nanbox_f64())
                as *mut crate::array::ArrayHeader;
            if !arr_ptr.is_null() {
                let len = {
                    let arr = crate::value::js_nanbox_get_pointer(arr_handle.get_nanbox_f64())
                        as *const crate::array::ArrayHeader;
                    crate::array::js_array_length(arr)
                };
                for i in 0..len {
                    let entry = {
                        let arr = crate::value::js_nanbox_get_pointer(arr_handle.get_nanbox_f64())
                            as *const crate::array::ArrayHeader;
                        crate::array::js_array_get_f64(arr, i)
                    };
                    add_entry(map_handle, adder_handle, declared, entry, None);
                }
            }
            map_handle.get_raw_mut_ptr::<MapHeader>()
        }
        ConstructorIter::Iterator(iter) => {
            let iter_handle = scope.root_nanbox_f64(iter);
            let next_handle =
                scope.root_nanbox_f64(crate::collection_iter::iterator_next_method(iter));
            loop {
                let iter = iter_handle.get_nanbox_f64();
                let next =
                    crate::collection_iter::iterator_next_value(iter, next_handle.get_nanbox_f64());
                let Some(entry) = next else {
                    break;
                };
                add_entry(map_handle, adder_handle, declared, entry, Some(iter));
            }
            map_handle.get_raw_mut_ptr::<MapHeader>()
        }
    }
}

// #2770: `js_map_from_iterable` is only invoked from generated LLVM IR
// (codegen emits the `new Map(...)` call in
// `perry-codegen/src/expr/misc_methods.rs`), so it has zero internal Rust
// callers. The whole-program auto-optimize bitcode link would otherwise
// internalize + dead-strip the `#[unsafe(no_mangle)]` export and break the default
// compile path. The `#[used]` anchor pins it (see project_auto_optimize_keepalive).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MAP_FROM_ITERABLE: extern "C" fn(f64) -> *mut MapHeader = js_map_from_iterable;

/// `Map.prototype.forEach(callback, thisArg)` — calls `callback` with the
/// full `(value, key, map)` argument triple (#2830) and binds `thisArg` as
/// the callback's `this` for non-arrow functions. `this_arg` is `undefined`
/// when omitted at the call site.
#[unsafe(no_mangle)]
pub extern "C" fn js_map_foreach(map: *const MapHeader, callback: f64, this_arg: f64) {
    js_map_foreach_impl(map, callback, this_arg, collection_override(map));
}

/// The `collection` argument `js_map_foreach_impl` should report as the 3rd
/// callback parameter and the `self === m` identity.
///
/// `undefined` — meaning "derive it from the map being iterated" — unless the
/// receiver resolved to something else, i.e. it is a `class X extends Map`
/// instance reached through a base-typed binding (#7570). Iteration then runs
/// over the hidden backing, but the observable collection is still the
/// INSTANCE. This is the same contract `js_map_foreach_with_collection` already
/// serves for the unannotated path; without it, `m.forEach((v, k, self) => …)`
/// would hand user code the backing and `self === m` would be false.
#[inline(always)]
fn collection_override(map: *const MapHeader) -> f64 {
    let receiver = map_receiver_identity(map);
    let resolved = clean_map_ptr(map);
    if resolved.is_null() || std::ptr::eq(resolved, receiver) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    crate::value::js_nanbox_pointer(receiver as i64)
}

/// `Map.prototype.forEach` for a `class … extends Map` subclass instance: the
/// 3rd callback argument and the `self === collection` identity must be the
/// SUBCLASS instance (`collection`), not the hidden backing map. The actual
/// iteration runs over `map` (the backing). `collection` is a NaN-boxed value.
pub(crate) fn js_map_foreach_with_collection(
    map: *const MapHeader,
    callback: f64,
    this_arg: f64,
    collection: f64,
) {
    js_map_foreach_impl(map, callback, this_arg, collection);
}

fn js_map_foreach_impl(
    map: *const MapHeader,
    callback: f64,
    this_arg: f64,
    collection_override: f64,
) {
    // ECMA-262 Map.prototype.forEach step 4: a non-callable callback throws a
    // TypeError *before* iterating (and before any null-map early return).
    // Without this, a non-function callback either silently no-ops or — for a
    // numeric value — is dereferenced as a function pointer and segfaults.
    crate::array::js_validate_array_callback(callback);
    let map = clean_map_ptr(map);
    if map.is_null() {
        return;
    }
    if !map_foreach_is_active(map) {
        unsafe { compact_if_holey(map as *mut MapHeader) };
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let map_handle = scope.root_raw_const_ptr(map);
    let callback_handle = scope.root_nanbox_f64(callback);
    let this_handle = scope.root_nanbox_f64(this_arg);
    // When a subclass instance is the observable receiver, root it too so it
    // survives a GC triggered inside the callback.
    let has_override = collection_override.to_bits() != crate::value::TAG_UNDEFINED;
    let collection_handle = scope.root_nanbox_f64(collection_override);
    map_foreach_enter(map);
    // A host heap reports a callback's abrupt completion as a value; choose
    // that calling convention once for the whole walk.
    #[cfg(feature = "native-host-objects")]
    let host_callbacks = crate::gc::host_active();
    unsafe {
        // The collection itself is the third callback argument and the
        // identity user code compares `self === m` against.
        // ECMA-262 24.1.3.5: forEach iterates [[MapData]] in insertion order,
        // and `used` is the raw [[MapData]] extent. It includes tombstones left
        // by callback-side deletes, while `size` is only the live count. Walk
        // the raw extent, skip holes, and re-read it each step so callback-side
        // appends are visited too. Bounding the walk by `size` exposed holes
        // and truncated later entries (#9072). Raw indices below
        // `first_live` are holes (R-ITER-FIRST-LIVE): start past them.
        let mut i = map_handle.with_const_ptr::<MapHeader, _>(|h| (*h).first_live) as usize;
        loop {
            let map = map_handle.get_raw_const_ptr::<MapHeader>();
            if i >= (*map).used as usize {
                break;
            }
            // Re-derive the collection identity each step from a rooted handle
            // so a GC during a prior callback (which may relocate the backing
            // map or the subclass instance) never bakes in a stale pointer.
            let map_value = if has_override {
                collection_handle.get_nanbox_f64()
            } else {
                crate::value::js_nanbox_pointer(map as i64)
            };
            let entries = entries_ptr(map);
            let key = ptr::read(entries.add(i * 2));
            let value = ptr::read(entries.add(i * 2 + 1));
            i += 1;
            if key.to_bits() == MAP_HOLE_KEY_BITS {
                continue;
            }
            let args = [value, key, map_value];
            let cb = callback_handle.get_nanbox_f64();
            let this_v = crate::closure::JsThis::from_f64(this_handle.get_nanbox_f64());
            // `thisArg` is the callback's receiver; the value-call path
            // dispatches the NaN-boxed callback with the full arg vector.
            #[cfg(feature = "native-host-objects")]
            if host_callbacks {
                if let Err(reason) =
                    crate::object::global_this::host_collection_intrinsics::invoke_callback(
                        cb,
                        this_v.as_f64(),
                        &args,
                    )
                {
                    let reason = scope.root_nanbox_f64(reason);
                    let map = map_handle.get_raw_const_ptr::<MapHeader>();
                    if map_foreach_leave(map) {
                        compact_if_holey(map as *mut MapHeader);
                    }
                    crate::exception::throw_open(reason.get_nanbox_f64());
                }
                continue;
            }
            let _ = crate::closure::native_call_value_this(cb, this_v, args.as_ptr(), args.len());
        }
    }
    let map = map_handle.get_raw_const_ptr::<MapHeader>();
    if map_foreach_leave(map) {
        unsafe { compact_if_holey(map as *mut MapHeader) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::string::js_string_from_bytes;

    /// `find_identical_key` answers by bit identity over the whole `used`
    /// extent with no early exit: a hit at every index of every extent, the
    /// lowest index when the bits repeat, and a miss when none match.
    #[test]
    fn identical_key_scan_finds_each_index_and_misses() {
        let mut entries = [0.0f64; 16];
        for used in 0..=SIDE_TABLE_THRESHOLD {
            for i in 0..SIDE_TABLE_THRESHOLD as usize {
                entries[i * 2] = f64::from_bits(0x4000_0000_0000_0000 + 17 * (i as u64 + 1));
            }
            let base = entries.as_ptr();
            for hit_at in 0..used {
                let bits = entries[hit_at as usize * 2].to_bits();
                assert_eq!(
                    unsafe { find_identical_key(base, used, bits) },
                    Some(hit_at as i32)
                );
            }
            assert_eq!(unsafe { find_identical_key(base, used, 0x1234) }, None);
            // A key stored beyond `used` is not part of the extent.
            if used < SIDE_TABLE_THRESHOLD {
                let beyond = entries[used as usize * 2].to_bits();
                assert_eq!(unsafe { find_identical_key(base, used, beyond) }, None);
            }
        }
        // Repeated bits (a hole key repeated by tombstones): first slot wins.
        for i in [1usize, 3, 6] {
            entries[i * 2] = f64::from_bits(MAP_HOLE_KEY_BITS);
        }
        assert_eq!(
            unsafe { find_identical_key(entries.as_ptr(), 8, MAP_HOLE_KEY_BITS) },
            Some(1)
        );
        assert_eq!(
            unsafe { find_identical_key(entries.as_ptr(), 1, MAP_HOLE_KEY_BITS) },
            None
        );
    }

    /// Small-map lookups through the public entry points, at every slot, over
    /// tombstones, and with the keys the bit-identity lane must not decide:
    /// `-0` against `+0`, NaN, and string keys equal only by content.
    #[test]
    fn small_map_lookup_every_slot_tombstones_and_special_keys() {
        for n in 1..=SIDE_TABLE_THRESHOLD {
            let map = js_map_alloc(4);
            for k in 0..n {
                js_map_set(map, 100.0 + k as f64, k as f64);
            }
            for k in 0..n {
                assert_eq!(
                    js_map_get(map, 100.0 + k as f64),
                    k as f64,
                    "n={n} slot {k}"
                );
                assert_eq!(js_map_has(map, 100.0 + k as f64), 1);
            }
            assert_eq!(js_map_has(map, 99.0), 0);
            assert_eq!(js_map_has(map, 100.0 + n as f64), 0);
            // Delete each slot in turn: the tombstone neither matches nor
            // hides the entries after it.
            for k in 0..n {
                assert_eq!(js_map_delete(map, 100.0 + k as f64), 1);
                assert_eq!(js_map_has(map, 100.0 + k as f64), 0);
                for r in (k + 1)..n {
                    assert_eq!(js_map_get(map, 100.0 + r as f64), r as f64);
                }
            }
        }
        let map = js_map_alloc(4);
        js_map_set(map, 0.0, 1.0);
        js_map_set(map, f64::NAN, 2.0);
        js_map_set(map, 5.0, 3.0);
        assert_eq!(
            js_map_get(map, -0.0),
            1.0,
            "-0 is SameValueZero-equal to +0"
        );
        assert_eq!(
            js_map_get(map, f64::from_bits(0x7ff8_0000_0000_0001)),
            2.0,
            "any NaN"
        );
        assert_eq!(js_map_get(map, 5.0), 3.0);
        let a = js_string_from_bytes(b"ab".as_ptr(), 2);
        let b = js_string_from_bytes(b"ab".as_ptr(), 2);
        let c = js_string_from_bytes(b"ac".as_ptr(), 2);
        js_map_set_string_number(map, a, 9.0);
        assert_eq!(
            js_map_get_string_key(map, b),
            9.0,
            "content-equal, not identical"
        );
        assert_eq!(js_map_has_string_key(map, c), 0);
    }

    #[test]
    fn string_number_specialized_helpers_use_string_content_keys() {
        let key_a = js_string_from_bytes(b"score".as_ptr(), 5);
        let key_b = js_string_from_bytes(b"score".as_ptr(), 5);
        assert_ne!(key_a as usize, key_b as usize);

        let map = js_map_alloc(4);
        js_map_set_string_number(map, key_a, 7.5);

        assert_eq!(js_map_size(map), 1);
        assert_eq!(js_map_has_string_key(map, key_b), 1);
        assert_eq!(js_map_get(map, boxed_heap_string_key(key_b)), 7.5);
        assert_eq!(js_map_get_string_key(map, key_b), 7.5);

        js_map_set_string_number(map, key_b, 9.25);
        assert_eq!(
            js_map_size(map),
            1,
            "same-content string keys should update the existing entry"
        );
        assert_eq!(js_map_get(map, boxed_heap_string_key(key_a)), 9.25);
        assert_eq!(js_map_get_string_key(map, key_a), 9.25);

        assert_eq!(js_map_delete_string_key(map, key_b), 1);
        assert_eq!(js_map_size(map), 0);
        assert_eq!(js_map_has_string_key(map, key_a), 0);
        assert_eq!(js_map_get_string_key(map, key_a).to_bits(), TAG_UNDEFINED);
        assert_eq!(js_map_delete_string_key(map, key_a), 0);

        let missing = js_string_from_bytes(b"missing".as_ptr(), 7);
        assert_eq!(js_map_get_string_key(map, missing).to_bits(), TAG_UNDEFINED);

        js_map_set_string_key(map, key_a, f64::from_bits(crate::value::TAG_TRUE));
        assert_eq!(js_map_size(map), 1);
        assert_eq!(
            js_map_get_string_key(map, key_b).to_bits(),
            crate::value::TAG_TRUE
        );

        js_map_set_string_key(map, key_b, f64::from_bits(crate::value::TAG_FALSE));
        assert_eq!(
            js_map_size(map),
            1,
            "same-content string keys should update generic JSValue entries"
        );
        assert_eq!(
            js_map_get_string_key(map, key_a).to_bits(),
            crate::value::TAG_FALSE
        );

        js_map_set_string_bool(map, key_a, 1);
        assert_eq!(js_map_size(map), 1);
        assert_eq!(
            js_map_get_string_key(map, key_b).to_bits(),
            crate::value::TAG_TRUE
        );

        js_map_set_string_bool(map, key_b, 0);
        assert_eq!(
            js_map_size(map),
            1,
            "same-content string keys should update typed boolean entries"
        );
        assert_eq!(
            js_map_get_string_key(map, key_a).to_bits(),
            crate::value::TAG_FALSE
        );

        js_map_set_string_i32(map, key_a, 42);
        assert_eq!(js_map_size(map), 1);
        assert_eq!(
            js_map_get_string_key(map, key_b).to_bits(),
            42.0f64.to_bits()
        );

        js_map_set_string_i32(map, key_b, -7);
        assert_eq!(
            js_map_size(map),
            1,
            "same-content string keys should update typed int32 entries"
        );
        assert_eq!(
            js_map_get_string_key(map, key_a).to_bits(),
            (-7.0f64).to_bits()
        );

        js_map_set_string_u32(map, key_a, u32::MAX);
        assert_eq!(js_map_size(map), 1);
        assert_eq!(
            js_map_get_string_key(map, key_b).to_bits(),
            (u32::MAX as f64).to_bits()
        );

        js_map_set_string_u32(map, key_b, 4_000_000_000);
        assert_eq!(
            js_map_size(map),
            1,
            "same-content string keys should update typed uint32 entries"
        );
        assert_eq!(
            js_map_get_string_key(map, key_a).to_bits(),
            4_000_000_000_f64.to_bits()
        );

        js_map_set_string_f32(map, key_a, 1.5);
        assert_eq!(js_map_size(map), 1);
        assert_eq!(js_map_get_string_key(map, key_b), 1.5);

        js_map_set_string_f32(map, key_b, -2.25);
        assert_eq!(
            js_map_size(map),
            1,
            "same-content string keys should update typed float32 entries"
        );
        assert_eq!(js_map_get_string_key(map, key_a), -2.25);

        let value_a = js_string_from_bytes(b"ready".as_ptr(), 5);
        let value_b = js_string_from_bytes(b"done".as_ptr(), 4);
        js_map_set_string_string(map, key_a, value_a);
        assert_eq!(js_map_size(map), 1);
        assert_eq!(
            js_map_get_string_key(map, key_b).to_bits(),
            boxed_heap_string_key(value_a).to_bits()
        );

        js_map_set_string_string(map, key_b, value_b);
        assert_eq!(
            js_map_size(map),
            1,
            "same-content string keys should update typed string value entries"
        );
        assert_eq!(
            js_map_get_string_key(map, key_a).to_bits(),
            boxed_heap_string_key(value_b).to_bits()
        );
    }

    #[test]
    fn number_key_specialized_helpers_preserve_numeric_keys_and_fallback() {
        let map = js_map_alloc(4);

        js_map_set_number_key(map, -0.0, 7.5);
        assert_eq!(js_map_size(map), 1);
        assert_eq!(js_map_has_number_key(map, 0.0), 1);
        assert_eq!(js_map_get_number_key(map, 0.0), 7.5);
        assert!(
            test_map_numeric_index_contains(map, 0.0),
            "numeric helper should populate the numeric side-table"
        );

        js_map_set_number_key(map, 0.0, 9.25);
        assert_eq!(
            js_map_size(map),
            1,
            "-0 and +0 should update the same numeric-key entry"
        );
        assert_eq!(js_map_get(map, -0.0), 9.25);
        assert_eq!(js_map_delete_number_key(map, -0.0), 1);
        assert_eq!(js_map_has_number_key(map, 0.0), 0);

        let string_key = js_string_from_bytes(b"fallback".as_ptr(), 8);
        let boxed_string_key = boxed_heap_string_key(string_key);
        js_map_set_number_key(map, boxed_string_key, 13.0);
        assert_eq!(
            js_map_get_number_key(map, boxed_string_key),
            13.0,
            "nonnumeric calls to the numeric helper should preserve generic fallback semantics"
        );
        assert!(
            test_map_string_index_contains(map, boxed_string_key),
            "fallback insertion should still update the string content side-table"
        );
        assert_eq!(js_map_delete_number_key(map, boxed_string_key), 1);
        assert_eq!(js_map_has(map, boxed_string_key), 0);
    }

    #[test]
    fn numeric_index_is_direct_and_stable_across_entries_growth() {
        let map = js_map_alloc(4);
        let initial_store = unsafe { (*map).store };
        assert!(!initial_store.is_null());

        for i in 0..64 {
            js_map_set(map, i as f64, (i * 10) as f64);
        }

        assert_ne!(unsafe { (*map).store }, initial_store);
        assert!(crate::arena::pointer_in_nursery(unsafe {
            (*map).store as usize
        }));
        for i in 0..64 {
            assert_eq!(js_map_get(map, i as f64), (i * 10) as f64);
            assert!(test_map_numeric_index_contains(map, i as f64));
        }
    }

    /// The content-hash index switched from `std::collections::
    /// HashMap` (SipHash) to `PtrHashMap` (a cheap multiplicative hasher) so
    /// every string-keyed `Map.get`/`set`/`has`/`delete` past
    /// `SIDE_TABLE_THRESHOLD` stops paying for a second, redundant hash of
    /// an already-hashed FNV-1a value. `HashMap<K, V, S>::get` re-checks
    /// `K: Eq` on every candidate regardless of `S`, so a hasher swap cannot
    /// change *which* key a lookup resolves to -- only how fast it gets
    /// there -- but this pins that down empirically at a scale (10,000+
    /// distinct keys, forced far past `SIDE_TABLE_THRESHOLD` and any small
    /// std-HashMap capacity) where bucket collisions in BOTH the outer
    /// (map-pointer-keyed) and inner (content-hash-keyed) tables are a
    /// certainty, not a contrived edge case. If a bucket collision at either
    /// level silently returned the wrong entry, or if switching hashers
    /// somehow let two live keys shadow each other, this test fails.
    #[test]
    fn string_index_resolves_every_key_correctly_past_the_hashed_threshold() {
        let map = js_map_alloc(4);
        const COUNT: usize = 10_000;
        let mut keys: Vec<*const StringHeader> = Vec::with_capacity(COUNT);
        for i in 0..COUNT {
            let content = format!("string-index-key-{i}");
            let key = js_string_from_bytes(content.as_ptr(), content.len() as u32);
            js_map_set_string_number(map, key, i as f64);
            keys.push(key);
        }
        assert_eq!(js_map_size(map), COUNT as u32);
        assert!(COUNT as u32 > SIDE_TABLE_THRESHOLD);

        // Every inserted key still resolves to its OWN distinct value, in
        // reverse-insertion order (exercises the hashed side table, not
        // append-order luck).
        for i in (0..COUNT).rev() {
            assert_eq!(
                js_map_get_string_key(map, keys[i]),
                i as f64,
                "key {i} resolved to the wrong value -- a bucket collision \
                 returned a neighbor's entry instead of missing or matching"
            );
            assert_eq!(js_map_has_string_key(map, keys[i]), 1);
        }

        // A content-equal-but-freshly-allocated key (distinct pointer from
        // the one stored at insert time) must still resolve by content --
        // the outer hasher change must not have started keying by identity.
        for i in [0usize, COUNT / 2, COUNT - 1] {
            let content = format!("string-index-key-{i}");
            let fresh = js_string_from_bytes(content.as_ptr(), content.len() as u32);
            assert_ne!(fresh as usize, keys[i] as usize);
            assert_eq!(js_map_get_string_key(map, fresh), i as f64);
        }

        // Absent keys that share a long common prefix with real entries
        // (adversarial-ish for a byte-at-a-time hash) must still miss.
        for i in 0..50 {
            let content = format!("string-index-key-{i}-absent");
            let missing = js_string_from_bytes(content.as_ptr(), content.len() as u32);
            assert_eq!(js_map_get_string_key(map, missing).to_bits(), TAG_UNDEFINED);
            assert_eq!(js_map_has_string_key(map, missing), 0);
        }

        // Delete half the keys, then confirm the survivors are still exact
        // and the deleted ones are definitively gone (forces
        // `compact_map_entries`'s side-table rebuild at this scale too).
        for i in (0..COUNT).step_by(2) {
            assert_eq!(js_map_delete_string_key(map, keys[i]), 1);
        }
        assert_eq!(js_map_size(map), (COUNT / 2) as u32);
        for i in 0..COUNT {
            if i % 2 == 0 {
                assert_eq!(js_map_has_string_key(map, keys[i]), 0);
            } else {
                assert_eq!(js_map_get_string_key(map, keys[i]), i as f64);
            }
        }
    }

    #[test]
    fn clear_resets_every_index_whatever_the_key_kinds() {
        // Numeric-only map: cleared without touching the side-tables; the
        // numeric index is reset (a re-added key is found, a removed one not).
        let map = js_map_alloc(4);
        for key in 1..=3 {
            js_map_set(map, key as f64, (key * 10) as f64);
        }
        js_map_clear(map);
        assert_eq!(js_map_size(map), 0);
        assert_eq!(js_map_has(map, 2.0), 0);
        js_map_set(map, 2.0, 5.0);
        assert_eq!(js_map_get(map, 2.0), 5.0);
        assert_eq!(js_map_has(map, 1.0), 0);
        // Clearing an empty map is a no-op that leaves it usable.
        js_map_clear(map);
        js_map_clear(map);
        js_map_set(map, 7.0, 8.0);
        assert_eq!(js_map_get(map, 7.0), 8.0);
        assert_eq!(js_map_size(map), 1);

        // String-keyed map: the content-hashed side-table must be reset too —
        // a stale index entry would make the re-added key's lookup land on a
        // wrong entry slot.
        let strings = js_map_alloc(4);
        let scope = crate::gc::RuntimeHandleScope::new();
        let key_a = js_string_from_bytes(b"alpha".as_ptr(), 5);
        let key_b = js_string_from_bytes(b"beta".as_ptr(), 4);
        let _ra = scope.root_raw_mut_ptr(key_a);
        let _rb = scope.root_raw_mut_ptr(key_b);
        js_map_set_string_i32(strings, key_a, 1);
        js_map_set_string_i32(strings, key_b, 2);
        js_map_set(strings, 9.0, 3.0);
        js_map_clear(strings);
        assert_eq!(js_map_size(strings), 0);
        assert_eq!(js_map_has_string_key(strings, key_a), 0);
        js_map_set_string_i32(strings, key_b, 22);
        js_map_set_string_i32(strings, key_a, 11);
        assert_eq!(
            js_map_get_string_key(strings, key_a).to_bits(),
            11.0f64.to_bits()
        );
        assert_eq!(
            js_map_get_string_key(strings, key_b).to_bits(),
            22.0f64.to_bits()
        );
        assert_eq!(js_map_has(strings, 9.0), 0);

        // A map past the scan bound still resets everything.
        let big = js_map_alloc(4);
        for key in 0..40 {
            js_map_set(big, key as f64, key as f64);
        }
        js_map_set_string_i32(big, key_a, 5);
        js_map_clear(big);
        assert_eq!(js_map_size(big), 0);
        assert_eq!(js_map_has(big, 12.0), 0);
        assert_eq!(js_map_has_string_key(big, key_a), 0);
        js_map_set_string_i32(big, key_a, 6);
        assert_eq!(
            js_map_get_string_key(big, key_a).to_bits(),
            6.0f64.to_bits()
        );
    }

    #[test]
    fn hot_lookup_lane_agrees_with_the_cold_path_on_every_key_shape() {
        let map = js_map_alloc(4);
        // Small map: bit-identity scan, hit and definitive miss.
        for key in 1..=4 {
            js_map_set(map, key as f64, (key * 10) as f64);
        }
        for key in 1..=4 {
            assert_eq!(js_map_get(map, key as f64), (key * 10) as f64);
            assert_eq!(js_map_has(map, key as f64), 1);
        }
        assert_eq!(js_map_has(map, 5.0), 0);
        assert_eq!(js_map_has(map, 2.5), 0);
        // Zero, -0 and NaN keys are the cold path's (SameValueZero).
        js_map_set(map, 0.0, 1.0);
        assert_eq!(js_map_get(map, -0.0), 1.0);
        js_map_set(map, f64::NAN, 2.0);
        assert_eq!(js_map_get(map, f64::from_bits(0x7FF8_0000_0000_0001)), 2.0);

        // A tagged key (a boolean) never takes the numeric lane.
        let boxed_true = f64::from_bits(crate::value::TAG_TRUE);
        js_map_set(map, boxed_true, 5.0);
        assert_eq!(js_map_get(map, boxed_true), 5.0);
        assert_eq!(js_map_has(map, boxed_true), 1);
        for key in 1..=4 {
            assert_eq!(js_map_get(map, key as f64), (key * 10) as f64);
        }

        // Dense span (a fresh map, so the run is dense enough to build the
        // range table): hit, definitive in-span miss, out-of-span keys through
        // the hashed index; negative / fractional / huge keys never touch the
        // range table.
        let dense = js_map_alloc(4);
        for key in 1_024..1_040 {
            js_map_set(dense, key as f64, (key * 10) as f64);
        }
        let (base, len) = test_map_dense_numeric_index_range(dense)
            .expect("a dense run should activate the numeric range index");
        js_map_set(dense, 1_000_000.0, 77.0);
        js_map_set(dense, -3.0, 88.0);
        js_map_set(dense, 4.5, 99.0);
        js_map_set(dense, u32::MAX as f64 + 1.0, 66.0);
        for key in 1_024..1_040 {
            assert_eq!(js_map_get(dense, key as f64), (key * 10) as f64);
            assert_eq!(js_map_has(dense, key as f64), 1);
        }
        assert_eq!(js_map_has(dense, 1_023.0), 0);
        assert_eq!(js_map_has(dense, 1_040.0), 0);
        assert_eq!(js_map_has(dense, (base as f64) + (len as f64) + 5.0), 0);
        assert_eq!(js_map_has(dense, 1_031.5), 0);
        assert_eq!(js_map_get(dense, 1_000_000.0), 77.0);
        assert_eq!(js_map_get(dense, -3.0), 88.0);
        assert_eq!(js_map_get(dense, 4.5), 99.0);
        assert_eq!(js_map_get(dense, u32::MAX as f64 + 1.0), 66.0);
        assert_eq!(js_map_has(dense, 0.0), 0);
        assert_eq!(js_map_has(dense, f64::NAN), 0);
    }

    #[test]
    fn numeric_index_adapts_to_dense_high_range_without_widening_for_sparse_keys() {
        let map = js_map_alloc(4);

        for key in 1_024..1_040 {
            js_map_set(map, key as f64, (key * 10) as f64);
        }
        let (base, len) = test_map_dense_numeric_index_range(map)
            .expect("a dense run should activate the numeric range index");
        assert!(base <= 1_024);
        assert!(base as usize + len > 1_039);
        assert!(
            len <= 64,
            "dense range must scale with span, not key magnitude"
        );

        for key in 1_024..1_040 {
            assert_eq!(js_map_get(map, key as f64), (key * 10) as f64);
        }
        assert_eq!(js_map_has(map, 1_040.0), 0);

        js_map_set(map, 1_000_000.0, 77.0);
        js_map_set(map, -3.0, 88.0);
        js_map_set(map, 4.5, 99.0);
        assert_eq!(js_map_get(map, 1_000_000.0), 77.0);
        assert_eq!(js_map_get(map, -3.0), 88.0);
        assert_eq!(js_map_get(map, 4.5), 99.0);
        assert_eq!(
            test_map_dense_numeric_index_range(map),
            Some((base, len)),
            "isolated sparse keys must stay on the hash fallback"
        );

        js_map_clear(map);
        // The span survives `clear()` (a per-frame grouping map repopulates
        // the same ids), but every slot is reset: nothing is found and the
        // next population starts from zero density.
        assert_eq!(test_map_dense_numeric_index_range(map), Some((base, len)));
        assert_eq!(js_map_size(map), 0);
        for key in 1_024..1_040 {
            assert_eq!(js_map_has(map, key as f64), 0);
        }
        js_map_set(map, 1_030.0, 5.0);
        assert_eq!(js_map_get(map, 1_030.0), 5.0);
        assert_eq!(js_map_has(map, 1_031.0), 0);
        assert_eq!(js_map_size(map), 1);
    }

    #[test]
    fn ordered_delete_repairs_mixed_side_indexes_and_preserves_order() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let map_handle = scope.root_raw_mut_ptr(js_map_alloc(32));
        // String and object allocation may move the Map and earlier keys.
        // Root every key immediately, then reload all addresses after the
        // allocating phase. Pointer keys must have genuine GC headers: key
        // classification reads them and cannot accept arbitrary Rust boxes.
        let ((string_keys, pointer_keys), map) = map_handle.across_mut::<MapHeader, _>(|| {
            let string_keys = (0..12)
                .map(|i| {
                    let bytes = format!("key-{i:02}").into_bytes();
                    scope.root_nanbox_f64(boxed_heap_string_key(js_string_from_bytes(
                        bytes.as_ptr(),
                        bytes.len() as u32,
                    )))
                })
                .collect::<Vec<_>>();
            let pointer_keys = (0..4)
                .map(|_| {
                    scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
                        crate::object::js_object_alloc(0, 0) as i64,
                    ))
                })
                .collect::<Vec<_>>();
            (string_keys, pointer_keys)
        });
        let pointer_keys = pointer_keys
            .iter()
            .map(|key| key.get_nanbox_f64())
            .collect::<Vec<_>>();
        // The setters below append 28 entries, delete three, then append
        // three more: raw extent 31 < capacity 32. Their ensure_capacity
        // therefore returns before its GC-triggering external-allocation path.
        assert_eq!(unsafe { (*map).capacity }, 32);

        let string_key_ptr = |i: usize| {
            (string_keys[i].get_nanbox_f64().to_bits() & crate::value::POINTER_MASK)
                as *const StringHeader
        };

        for (i, string_key) in string_keys.iter().enumerate() {
            js_map_set(map, i as f64, (i * 10) as f64);
            let string_key = (string_key.get_nanbox_f64().to_bits() & crate::value::POINTER_MASK)
                as *const StringHeader;
            js_map_set_string_number(map, string_key, (i * 10 + 1) as f64);
        }
        for (i, key) in pointer_keys.iter().copied().enumerate() {
            js_map_set(map, key, (1_000 + i) as f64);
        }
        assert_eq!(js_map_size(map), 28);

        assert_eq!(js_map_delete_number_key(map, 2.0), 1);
        assert_eq!(js_map_delete_string_key(map, string_key_ptr(4)), 1);
        assert_eq!(js_map_delete(map, pointer_keys[1]), 1);
        assert_eq!(js_map_size(map), 25);
        assert_eq!(js_map_has_number_key(map, 2.0), 0);
        assert_eq!(js_map_has_string_key(map, string_key_ptr(4)), 0);
        assert_eq!(js_map_has(map, pointer_keys[1]), 0);

        for (i, string_key) in string_keys.iter().enumerate() {
            if i != 2 {
                assert_eq!(js_map_get_number_key(map, i as f64), (i * 10) as f64);
                assert!(test_map_numeric_index_contains(map, i as f64));
            }
            if i != 4 {
                let string_key = (string_key.get_nanbox_f64().to_bits()
                    & crate::value::POINTER_MASK)
                    as *const StringHeader;
                assert_eq!(js_map_get_string_key(map, string_key), (i * 10 + 1) as f64);
                assert!(test_map_string_index_contains(
                    map,
                    boxed_heap_string_key(string_key)
                ));
            }
        }
        for (i, key) in pointer_keys.iter().copied().enumerate() {
            if i != 1 {
                assert_eq!(js_map_get(map, key), (1_000 + i) as f64);
                assert!(test_map_ptr_index_contains(map, key));
            }
        }

        let mut expected_keys = (0..12)
            .flat_map(|i| {
                let mut keys = Vec::new();
                if i != 2 {
                    keys.push((i as f64).to_bits());
                }
                if i != 4 {
                    keys.push(string_keys[i].get_nanbox_f64().to_bits());
                }
                keys
            })
            .collect::<Vec<_>>();
        expected_keys.extend(
            pointer_keys
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != 1)
                .map(|(_, key)| key.to_bits()),
        );
        // Walk the LIVE entries the way a for-of does: raw reads never
        // compact any more, so raw index != live index while holes exist,
        // and the cursor is what steps over them.
        let live_keys = |map: *mut MapHeader| {
            let mut keys = Vec::new();
            let mut idx = 0u32;
            while let Some(i) = unsafe { map_cursor_next_raw(map, idx, map_compaction_epoch(map)) }
            {
                keys.push(js_map_entry_key_raw_at(map, i).to_bits());
                idx = i + 1;
            }
            keys
        };
        assert_eq!(
            live_keys(map),
            expected_keys,
            "delete must preserve survivor order"
        );

        js_map_set_number_key(map, 2.0, 222.0);
        js_map_set_string_number(map, string_key_ptr(4), 444.0);
        js_map_set(map, pointer_keys[1], 1_111.0);
        assert_eq!(js_map_size(map), 28);
        let after_readd = live_keys(map);
        assert_eq!(after_readd.len(), 28);
        assert_eq!(after_readd[25], 2.0f64.to_bits());
        assert_eq!(
            after_readd[26],
            string_keys[4].get_nanbox_f64().to_bits(),
            "delete-then-re-add must append at the end"
        );
        assert_eq!(
            after_readd[27],
            pointer_keys[1].to_bits(),
            "delete-then-re-add must append at the end"
        );
    }

    #[cfg(target_pointer_width = "64")]
    /// A Map value that names an Array growth stub is healed to the live head
    /// on `get`, and the entry itself is rewritten so later reads are direct.
    #[test]
    fn map_get_heals_a_forwarded_array_value() {
        unsafe {
            let map = js_map_alloc(4);
            let mut arr = crate::array::js_array_alloc(2);
            let stub_value = crate::value::js_nanbox_pointer(arr as i64);
            js_map_set(map, 7.0, stub_value);
            // Grow past the initial capacity so the original head becomes a
            // forwarding stub.
            for i in 0..64 {
                arr = crate::array::js_array_push_f64(arr, i as f64);
            }
            assert_ne!(
                arr as usize,
                stub_value.to_bits() as usize & 0xFFFF_FFFF_FFFF
            );
            let got = js_map_get(map, 7.0);
            assert_eq!(
                got.to_bits() & 0x0000_FFFF_FFFF_FFFF,
                arr as u64,
                "get must answer the live head"
            );
            let entries = entries_ptr(map);
            assert_eq!(
                ptr::read(entries.add(1)).to_bits(),
                got.to_bits(),
                "the entry slot is rewritten to the live head"
            );
            assert_eq!(crate::array::js_array_get_f64(arr, 63), 63.0);
        }
    }
}

#[cfg(test)]
#[path = "map_tombstone_tests.rs"]
mod map_tombstone_tests;

#[cfg(test)]
pub(crate) fn test_enter_catch_foreach(mark: usize) {
    map_foreach_enter_at(mark, js_map_alloc(4));
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) use store::snap_native_index_range;

pub(crate) use store::MapStore;
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
pub(crate) use store::{image_form, image_keys_derivable};
