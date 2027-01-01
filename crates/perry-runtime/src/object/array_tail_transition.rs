//! Exact bidirectional transitions for dense numeric object tails.
//!
//! Perry represents `class X extends Array` instances as shaped objects. A
//! generic tail delete therefore clones and compacts the complete ordered-key
//! array even when the runtime has already observed the inverse append. This
//! cache retains that learned `(predecessor, numeric key, successor)` edge in
//! both directions. It does not authorize mutation by itself: the Array
//! subclass fast path separately proves the receiver brand, dense layout,
//! descriptors, prototype state, live length, and physical value slot.

use crate::codegen_abi::LayoutWord;
use crate::object::shapes;

pub(crate) const ARRAY_TAIL_TRANSITION_CACHE_SIZE: usize = 8192;
const ARRAY_TAIL_TRANSITION_CACHE_MASK: usize = ARRAY_TAIL_TRANSITION_CACHE_SIZE - 1;
/// Direct-index slot value meaning "no table index". Stored indices carry a
/// +1 bias so that this miss is zero and a zero-allocated table is empty
/// (#11507); the largest index, `CACHE_SIZE - 1`, still fits in a `u16`.
const ARRAY_TAIL_DIRECT_INDEX_MISS: u16 = 0;
const _: () = assert!(ARRAY_TAIL_TRANSITION_CACHE_SIZE <= u16::MAX as usize);

/// Compact exact-shape accelerator into the authoritative rooted transition
/// tables. One ShapeId can simultaneously be the successor of one numeric
/// append and the predecessor of the next, hence the two independent indices.
/// A collision only evicts this accelerator entry; the open-addressed tables
/// remain complete and are the semantics-preserving fallback.
#[derive(Clone, Copy)]
#[cfg_attr(test, derive(PartialEq, Debug))]
pub(crate) struct ArrayTailDirectIndex {
    shape_id: LayoutWord,
    forward: u16,
    reverse: u16,
}

impl ArrayTailDirectIndex {
    pub(crate) const EMPTY: Self = Self {
        shape_id: LayoutWord(0),
        forward: ARRAY_TAIL_DIRECT_INDEX_MISS,
        reverse: ARRAY_TAIL_DIRECT_INDEX_MISS,
    };

    #[inline(always)]
    fn encode(index: usize) -> u16 {
        debug_assert!(index < ARRAY_TAIL_TRANSITION_CACHE_SIZE);
        index as u16 + 1
    }

    #[inline(always)]
    fn decode(stored: u16) -> Option<usize> {
        (stored != ARRAY_TAIL_DIRECT_INDEX_MISS).then(|| stored as usize - 1)
    }

    #[inline(always)]
    fn forward_index(self) -> Option<usize> {
        Self::decode(self.forward)
    }

    #[inline(always)]
    fn reverse_index(self) -> Option<usize> {
        Self::decode(self.reverse)
    }
}

// SAFETY: all integer fields, and `EMPTY` is all-zero (the miss is 0).
unsafe impl crate::zeroed_cache::ZeroEmpty for ArrayTailDirectIndex {}

#[derive(Clone, Copy)]
pub(crate) struct ArrayTailTransitionEntry {
    pub(crate) predecessor_keys: usize,
    pub(crate) successor_keys: usize,
    pub(crate) predecessor_shape_id: LayoutWord,
    pub(crate) successor_shape_id: LayoutWord,
    pub(crate) slot: u32,
    pub(crate) array_index: u32,
    pub(crate) predecessor_live_inline_slots: u32,
    pub(crate) successor_live_inline_slots: u32,
}

impl ArrayTailTransitionEntry {
    #[cfg(test)]
    pub(crate) const EMPTY: Self = Self {
        predecessor_keys: 0,
        successor_keys: 0,
        predecessor_shape_id: LayoutWord(0),
        successor_shape_id: LayoutWord(0),
        slot: 0,
        array_index: 0,
        predecessor_live_inline_slots: 0,
        successor_live_inline_slots: 0,
    };

    /// Deleted entries cannot become `EMPTY` without breaking a later entry's
    /// open-addressing probe chain. ShapeIds are nonzero, so this pointer-only
    /// marker is unambiguous and is never visited as a GC root.
    const TOMBSTONE: Self = Self {
        predecessor_keys: usize::MAX,
        successor_keys: 0,
        predecessor_shape_id: LayoutWord(0),
        successor_shape_id: LayoutWord(0),
        slot: 0,
        array_index: 0,
        predecessor_live_inline_slots: 0,
        successor_live_inline_slots: 0,
    };

    #[inline(always)]
    fn is_empty(self) -> bool {
        self.successor_shape_id == LayoutWord(0) && self.predecessor_keys == 0
    }

    #[inline(always)]
    fn is_tombstone(self) -> bool {
        self.successor_shape_id == LayoutWord(0) && self.predecessor_keys == usize::MAX
    }
}

// SAFETY: integer fields only; `EMPTY` is all-zero.
unsafe impl crate::zeroed_cache::ZeroEmpty for ArrayTailTransitionEntry {}

#[inline(always)]
fn forward_slot(shape_id: u32, index: u32) -> usize {
    let mixed = u64::from(shape_id).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ u64::from(index).wrapping_mul(0xC6BC_2796_92B5_C323);
    mixed as usize & ARRAY_TAIL_TRANSITION_CACHE_MASK
}

#[inline(always)]
fn reverse_slot(shape_id: LayoutWord) -> usize {
    let mixed = u64::from(shape_id.0).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    (mixed ^ (mixed >> 32)) as usize & ARRAY_TAIL_TRANSITION_CACHE_MASK
}

#[inline]
unsafe fn publish_entry(target: &mut ArrayTailTransitionEntry, entry: ArrayTailTransitionEntry) {
    target.predecessor_shape_id = entry.predecessor_shape_id;
    target.successor_shape_id = entry.successor_shape_id;
    target.slot = entry.slot;
    target.array_index = entry.array_index;
    target.predecessor_live_inline_slots = entry.predecessor_live_inline_slots;
    target.successor_live_inline_slots = entry.successor_live_inline_slots;
    crate::gc::runtime_store_root_usize_slot(&mut target.predecessor_keys, entry.predecessor_keys);
    crate::gc::runtime_store_root_usize_slot(&mut target.successor_keys, entry.successor_keys);
}

unsafe fn insert_forward(
    table: *mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE],
    entry: ArrayTailTransitionEntry,
) -> Option<usize> {
    let start = forward_slot(entry.predecessor_shape_id.0, entry.array_index);
    let mut tombstone = None;
    for offset in 0..ARRAY_TAIL_TRANSITION_CACHE_SIZE {
        let index = (start + offset) & ARRAY_TAIL_TRANSITION_CACHE_MASK;
        let candidate = (*table)[index];
        if candidate.predecessor_shape_id == entry.predecessor_shape_id
            && candidate.array_index == entry.array_index
            && candidate.successor_shape_id != LayoutWord(0)
        {
            publish_entry(&mut (*table)[index], entry);
            return Some(index);
        }
        if candidate.is_tombstone() && tombstone.is_none() {
            tombstone = Some(index);
        } else if candidate.is_empty() {
            let index = tombstone.unwrap_or(index);
            publish_entry(&mut (*table)[index], entry);
            return Some(index);
        }
    }
    if let Some(index) = tombstone {
        publish_entry(&mut (*table)[index], entry);
        return Some(index);
    }
    None
}

unsafe fn insert_reverse(
    table: *mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE],
    entry: ArrayTailTransitionEntry,
) -> Option<usize> {
    let start = reverse_slot(entry.successor_shape_id);
    let mut tombstone = None;
    for offset in 0..ARRAY_TAIL_TRANSITION_CACHE_SIZE {
        let index = (start + offset) & ARRAY_TAIL_TRANSITION_CACHE_MASK;
        let candidate = (*table)[index];
        if candidate.successor_shape_id == entry.successor_shape_id {
            publish_entry(&mut (*table)[index], entry);
            return Some(index);
        }
        if candidate.is_tombstone() && tombstone.is_none() {
            tombstone = Some(index);
        } else if candidate.is_empty() {
            let index = tombstone.unwrap_or(index);
            publish_entry(&mut (*table)[index], entry);
            return Some(index);
        }
    }
    if let Some(index) = tombstone {
        publish_entry(&mut (*table)[index], entry);
        return Some(index);
    }
    None
}

#[inline]
fn with_forward<R>(
    f: impl FnOnce(*mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE]) -> R,
) -> R {
    unsafe {
        let boxed = &mut *crate::state::state().object_hot.array_tail_forward.get();
        f(boxed.as_mut_ptr() as *mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE])
    }
}

#[inline]
fn with_reverse<R>(
    f: impl FnOnce(*mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE]) -> R,
) -> R {
    unsafe {
        let boxed = &mut *crate::state::state().object_hot.array_tail_reverse.get();
        f(boxed.as_mut_ptr() as *mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE])
    }
}

/// Resolve the transition tables through an Array-subclass receiver after its
/// first learned edge. `RuntimeState` is heap allocated and stable until this
/// thread exits, and ObjectHeaders never cross agents (worker inputs are
/// deep-copied), so the native pointer can move with ObjectMeta without GC
/// tracing or rewriting. The cached pointer is still validated against the
/// CURRENT thread's tables on every use: a pump thread acting on an agent's
/// behalf (Android's UI-thread timer pump) must never reach another thread's
/// mutable tables through a cache the owning thread filled.
#[inline(always)]
fn object_hot_for_owner(
    owner: *const crate::object::ObjectHeader,
) -> &'static crate::object::ObjectHotTables {
    unsafe {
        if !owner.is_null() {
            // A1_UNPROVEN: record-first: owner layout word (kind-A/B question for S0f).
            let meta = crate::meta_read!(crate::meta_obj_runtime_born!(owner as *mut _));
            if !meta.is_null() {
                let hot = &crate::state::state().object_hot;
                let cached =
                    (*meta).array_tail_object_hot as usize as *const crate::object::ObjectHotTables;
                if std::ptr::eq(cached, hot) {
                    return &*cached;
                }
                // GC_STORE_AUDIT(POINTER_FREE): RuntimeState storage, not a
                // managed heap edge; ObjectMeta's GC descriptors intentionally
                // visit only prototype, spill, and private brand.
                (*meta).array_tail_object_hot = hot as *const _ as usize as u64;
                return hot;
            }
        }
    }
    &crate::state::state().object_hot
}

#[inline(always)]
fn with_forward_for_owner<R>(
    owner: *const crate::object::ObjectHeader,
    f: impl FnOnce(*mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE]) -> R,
) -> R {
    unsafe {
        let boxed = &mut *object_hot_for_owner(owner).array_tail_forward.get();
        f(boxed.as_mut_ptr() as *mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE])
    }
}

#[inline(always)]
fn with_reverse_for_owner<R>(
    owner: *const crate::object::ObjectHeader,
    f: impl FnOnce(*mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE]) -> R,
) -> R {
    unsafe {
        let boxed = &mut *object_hot_for_owner(owner).array_tail_reverse.get();
        f(boxed.as_mut_ptr() as *mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE])
    }
}

#[inline(always)]
fn direct_slot(shape_id: LayoutWord) -> usize {
    shape_id.0 as usize & ARRAY_TAIL_TRANSITION_CACHE_MASK
}

#[inline]
fn publish_direct_index(
    owner: *const crate::object::ObjectHeader,
    shape_id: LayoutWord,
    forward: Option<usize>,
    reverse: Option<usize>,
) {
    let hot = object_hot_for_owner(owner);
    let direct = unsafe { &mut *hot.array_tail_direct.get() };
    let entry = &mut direct[direct_slot(shape_id)];
    if entry.shape_id != shape_id {
        *entry = ArrayTailDirectIndex {
            shape_id,
            ..ArrayTailDirectIndex::EMPTY
        };
    }
    if let Some(index) = forward {
        entry.forward = ArrayTailDirectIndex::encode(index);
    }
    if let Some(index) = reverse {
        entry.reverse = ArrayTailDirectIndex::encode(index);
    }
}

#[inline]
fn canonical_index(key: *const crate::StringHeader) -> Option<u32> {
    unsafe {
        crate::object::has_own_helpers::str_from_string_header(key)
            .and_then(crate::object::canonical_array_index)
    }
}

#[inline]
fn descriptor_pair_is_exact(entry: ArrayTailTransitionEntry) -> bool {
    let Some(predecessor) = shapes::shape_descriptor_for_word(entry.predecessor_shape_id) else {
        return false;
    };
    let Some(successor) = shapes::shape_descriptor_for_word(entry.successor_shape_id) else {
        return false;
    };
    predecessor.keys as usize == entry.predecessor_keys
        && successor.keys as usize == entry.successor_keys
        && predecessor.object_kind == successor.object_kind
        && predecessor.logical_key_count == entry.slot
        && successor.logical_key_count == entry.slot.saturating_add(1)
        && entry.predecessor_keys >= crate::gc::GC_HEADER_SIZE
        && entry.successor_keys >= crate::gc::GC_HEADER_SIZE
        && unsafe {
            let predecessor_header = (entry.predecessor_keys as *const u8)
                .sub(crate::gc::GC_HEADER_SIZE)
                .cast::<crate::gc::GcHeader>();
            let successor_header = (entry.successor_keys as *const u8)
                .sub(crate::gc::GC_HEADER_SIZE)
                .cast::<crate::gc::GcHeader>();
            crate::gc_type_is_array!((*predecessor_header).obj_type)
                && crate::gc_type_is_array!((*successor_header).obj_type)
        }
}

pub(crate) fn record_numeric_tail_transition(
    owner: *const crate::object::ObjectHeader,
    predecessor_shape_id: LayoutWord,
    successor_shape_id: LayoutWord,
    key: *const crate::StringHeader,
    successor_keys: usize,
    slot: u32,
) {
    let Some(array_index) = canonical_index(key) else {
        return;
    };
    if owner.is_null()
        || !crate::array::array_subclass_tail_descriptors_are_plain(owner, array_index)
    {
        return;
    }
    let Some(predecessor) = shapes::shape_descriptor_for_word(predecessor_shape_id) else {
        return;
    };
    let Some(successor) = shapes::shape_descriptor_for_word(successor_shape_id) else {
        return;
    };
    let entry = ArrayTailTransitionEntry {
        predecessor_keys: predecessor.keys as usize,
        successor_keys,
        predecessor_shape_id,
        successor_shape_id,
        slot,
        array_index,
        predecessor_live_inline_slots: predecessor.live_inline_slot_count,
        successor_live_inline_slots: successor.live_inline_slot_count,
    };
    if successor.keys as usize != successor_keys
        || predecessor.logical_key_count != slot
        || successor.logical_key_count != slot.saturating_add(1)
        || predecessor.object_kind != successor.object_kind
        || !descriptor_pair_is_exact(entry)
    {
        return;
    }
    // A single lost edge poisons the remainder of a shrinking dense shape
    // chain: the generic fallback mints a different predecessor, after which
    // no historical edge can match. Preserve colliding entries with bounded
    // open addressing instead of overwriting one direct-mapped slot.
    // Arm before publish: once set, the collector walks both tables.
    object_hot_for_owner(owner).array_tail_occupied.set(true);
    let forward = with_forward_for_owner(owner, |table| unsafe { insert_forward(table, entry) });
    let reverse = with_reverse_for_owner(owner, |table| unsafe { insert_reverse(table, entry) });
    if forward.is_none() && reverse.is_none() {
        // Nothing references the pair: it must not claim cache ownership.
        return;
    }
    // Both descriptors are now named by a live entry. The bit is recomputed
    // from table occupancy after every full trace
    // (`recompute_cache_carriers_after_full_trace`), so an entry that is later
    // evicted or tombstoned releases its descriptors at the next full trace.
    unsafe {
        shapes::note_cache_carrier(Some(predecessor));
        shapes::note_cache_carrier(Some(successor));
    }
    if let Some(index) = forward {
        publish_direct_index(owner, predecessor_shape_id, Some(index), None);
    }
    if let Some(index) = reverse {
        publish_direct_index(owner, successor_shape_id, None, Some(index));
    }
}

#[inline]
pub(crate) fn lookup_forward_for_owner(
    owner: *const crate::object::ObjectHeader,
    predecessor_shape_id: LayoutWord,
    array_index: u32,
) -> Option<ArrayTailTransitionEntry> {
    let hot = object_hot_for_owner(owner);
    let direct = unsafe { &*hot.array_tail_direct.get() };
    let cached = direct[direct_slot(predecessor_shape_id)];
    let table = unsafe { &mut *hot.array_tail_forward.get() };
    if let Some(index) = cached
        .forward_index()
        .filter(|_| cached.shape_id == predecessor_shape_id)
    {
        let entry = table[index];
        if entry.predecessor_shape_id == predecessor_shape_id
            && entry.array_index == array_index
            && entry.successor_shape_id != LayoutWord(0)
        {
            return Some(entry);
        }
    }
    let start = forward_slot(predecessor_shape_id.0, array_index);
    for offset in 0..ARRAY_TAIL_TRANSITION_CACHE_SIZE {
        let entry = table[(start + offset) & ARRAY_TAIL_TRANSITION_CACHE_MASK];
        if entry.is_empty() {
            return None;
        }
        if entry.predecessor_shape_id == predecessor_shape_id && entry.array_index == array_index {
            return Some(entry);
        }
    }
    None
}

#[cfg(test)]
#[inline]
pub(crate) fn lookup_reverse(successor_shape_id: LayoutWord) -> Option<ArrayTailTransitionEntry> {
    with_reverse(|table| unsafe {
        let start = reverse_slot(successor_shape_id);
        for offset in 0..ARRAY_TAIL_TRANSITION_CACHE_SIZE {
            let entry = (*table)[(start + offset) & ARRAY_TAIL_TRANSITION_CACHE_MASK];
            if entry.is_empty() {
                return None;
            }
            if entry.successor_shape_id == successor_shape_id {
                return Some(entry);
            }
        }
        None
    })
}

#[inline]
pub(crate) fn lookup_reverse_for_owner(
    owner: *const crate::object::ObjectHeader,
    successor_shape_id: LayoutWord,
) -> Option<ArrayTailTransitionEntry> {
    let hot = object_hot_for_owner(owner);
    let direct = unsafe { &*hot.array_tail_direct.get() };
    let cached = direct[direct_slot(successor_shape_id)];
    let table = unsafe { &mut *hot.array_tail_reverse.get() };
    if let Some(index) = cached
        .reverse_index()
        .filter(|_| cached.shape_id == successor_shape_id)
    {
        let entry = table[index];
        if entry.successor_shape_id == successor_shape_id {
            return Some(entry);
        }
    }
    let start = reverse_slot(successor_shape_id);
    for offset in 0..ARRAY_TAIL_TRANSITION_CACHE_SIZE {
        let entry = table[(start + offset) & ARRAY_TAIL_TRANSITION_CACHE_MASK];
        if entry.is_empty() {
            return None;
        }
        if entry.successor_shape_id == successor_shape_id {
            return Some(entry);
        }
    }
    None
}

unsafe fn scan_table(
    table: *mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE],
    visitor: &mut crate::gc::RuntimeRootVisitor<'_>,
) {
    for index in 0..ARRAY_TAIL_TRANSITION_CACHE_SIZE {
        let entry = &mut (*table)[index];
        if entry.successor_shape_id != LayoutWord(0) {
            visitor.visit_usize_slot(&mut entry.predecessor_keys);
            visitor.visit_usize_slot(&mut entry.successor_keys);
        }
    }
}

/// May either tail table hold a non-`EMPTY` slot on this thread?
///
/// `false` is exact, not a heuristic: the flag is set by the only production
/// writer (`record_numeric_tail_transition`) before its first `publish_entry`,
/// and nothing but `test_clear` ever returns a slot to `EMPTY` (a pruned entry
/// becomes a tombstone). So while it is clear, every slot of both tables is
/// `EMPTY` and the GC scan and prune below would visit nothing — they were
/// 2 x 8192 slot reads per pass, ~265k instructions per copying minor, on
/// every program that never extends `Array`.
#[inline]
fn tables_may_hold_entries() -> bool {
    let occupied = crate::state::state().object_hot.array_tail_occupied.get();
    #[cfg(any(debug_assertions, test))]
    if !occupied {
        debug_assert_tables_empty();
    }
    occupied
}

/// The proof obligation behind a skipped walk, checked where it is relied on:
/// a slot published without arming `array_tail_occupied` fails here instead of
/// leaving an unvisited keys-array root in the table.
#[cfg(any(debug_assertions, test))]
fn debug_assert_tables_empty() {
    for (name, table) in [
        (
            "forward",
            &crate::state::state().object_hot.array_tail_forward,
        ),
        (
            "reverse",
            &crate::state::state().object_hot.array_tail_reverse,
        ),
    ] {
        let Some(table) = table.mapped() else {
            continue;
        };
        let table = unsafe { &*table };
        if let Some(index) = table.iter().position(|entry| !entry.is_empty()) {
            panic!(
                "array-tail {name} table slot {index} is occupied but \
                 `array_tail_occupied` is clear: a writer published an entry \
                 without arming the flag first, so the GC would skip its roots"
            );
        }
    }
}

pub(crate) fn scan_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    if !tables_may_hold_entries() {
        return;
    }
    with_forward(|table| unsafe { scan_table(table, visitor) });
    with_reverse(|table| unsafe { scan_table(table, visitor) });
}

unsafe fn prune_table(table: *mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE]) {
    for index in 0..ARRAY_TAIL_TRANSITION_CACHE_SIZE {
        let entry = &mut (*table)[index];
        if entry.successor_shape_id != LayoutWord(0) && !descriptor_pair_is_exact(*entry) {
            *entry = ArrayTailTransitionEntry::TOMBSTONE;
        }
    }
}

/// Rebuild the `cache_carrier` gate from live cache occupancy.
///
/// `note_cache_carrier` marks a descriptor when an entry naming it is inserted;
/// eviction and tombstoning do not unmark it, because several entries may name
/// the same descriptor. A full trace is the one point where the exact answer is
/// cheap: clear every bit, then re-note the descriptors of every live entry in
/// both tables. Between full traces the bit set is therefore a superset of the
/// live occupancy — never a subset — which is the direction the rooting gate in
/// `scan_shape_table_rekey_mut` requires. Mirrors
/// `rotate_old_carrier_epoch_after_full_trace` for the other carrier class.
pub(crate) fn recompute_cache_carriers_after_full_trace() {
    shapes::clear_all_cache_carriers();
    // R-NOTE-GATE: tables without an entry name no descriptor.
    if !tables_may_hold_entries()
        && !crate::pheap::cmark::sabotaged2(crate::pheap::cmark::S2_EMPTYWALK)
    {
        return;
    }
    with_forward(|table| unsafe { note_live_entries(table) });
    with_reverse(|table| unsafe { note_live_entries(table) });
}

/// Unit tests: the tables [`note_live_entries`] walked on this thread.
#[cfg(test)]
#[thread_local]
pub(crate) static NOTE_WALKS: std::cell::Cell<u32> = std::cell::Cell::new(0);

unsafe fn note_live_entries(
    table: *mut [ArrayTailTransitionEntry; ARRAY_TAIL_TRANSITION_CACHE_SIZE],
) {
    #[cfg(test)]
    NOTE_WALKS.set(NOTE_WALKS.get() + 1);
    for entry in (*table).iter() {
        // `EMPTY` and `TOMBSTONE` both carry a zero successor ShapeId.
        if entry.successor_shape_id == LayoutWord(0) {
            continue;
        }
        shapes::note_cache_carrier(shapes::shape_descriptor_for_word(
            entry.predecessor_shape_id,
        ));
        shapes::note_cache_carrier(shapes::shape_descriptor_for_word(entry.successor_shape_id));
    }
}

#[cold]
pub(crate) fn prune_invalid_entries() {
    if !tables_may_hold_entries() {
        return;
    }
    with_forward(|table| unsafe { prune_table(table) });
    with_reverse(|table| unsafe { prune_table(table) });
}

#[cfg(test)]
pub(crate) fn test_clear() {
    crate::state::state()
        .object_hot
        .array_tail_occupied
        .set(false);
    with_forward(|table| unsafe {
        for entry in (*table).iter_mut() {
            *entry = ArrayTailTransitionEntry::EMPTY;
        }
    });
    with_reverse(|table| unsafe {
        for entry in (*table).iter_mut() {
            *entry = ArrayTailTransitionEntry::EMPTY;
        }
    });
}

#[cfg(test)]
pub(crate) fn test_tables_may_hold_entries() -> bool {
    tables_may_hold_entries()
}

#[cfg(test)]
pub(crate) fn test_prune() {
    prune_invalid_entries();
}

#[cfg(test)]
fn test_entry(shape_id: LayoutWord) -> ArrayTailTransitionEntry {
    ArrayTailTransitionEntry {
        predecessor_keys: 0,
        successor_keys: 0,
        predecessor_shape_id: shape_id,
        successor_shape_id: LayoutWord(shape_id.0 + 1),
        slot: 0,
        array_index: 0,
        predecessor_live_inline_slots: 0,
        successor_live_inline_slots: 0,
    }
}

/// A writer that forgets to arm: publish straight into the forward table.
#[cfg(test)]
pub(crate) fn test_publish_without_arming(shape_id: LayoutWord) {
    with_forward(|table| unsafe { insert_forward(table, test_entry(shape_id)) });
}

/// Arm exactly as `record_numeric_tail_transition` does, then publish.
#[cfg(test)]
pub(crate) fn test_arm_and_publish(shape_id: LayoutWord) {
    object_hot_for_owner(std::ptr::null())
        .array_tail_occupied
        .set(true);
    with_forward(|table| unsafe { insert_forward(table, test_entry(shape_id)) });
}

#[cfg(test)]
mod zeroed_table_tests {
    use super::*;

    /// #11507: the three tables are zero-allocated rather than filled. Every
    /// slot of a thread's fresh tables must read as a miss -- in particular
    /// the direct index, where a zeroed slot must not name table index 0 (the +1 bias).
    #[test]
    fn fresh_thread_array_tail_tables_read_empty_everywhere() {
        std::thread::spawn(|| {
            let hot = &crate::state::state().object_hot;
            let direct = unsafe { &*hot.array_tail_direct.get() };
            assert_eq!(direct.len(), ARRAY_TAIL_TRANSITION_CACHE_SIZE);
            for entry in direct.iter() {
                assert_eq!(*entry, ArrayTailDirectIndex::EMPTY);
                assert_eq!(entry.forward_index(), None);
                assert_eq!(entry.reverse_index(), None);
            }
            for table in [&hot.array_tail_forward, &hot.array_tail_reverse] {
                let table = unsafe { &*table.get() };
                assert_eq!(table.len(), ARRAY_TAIL_TRANSITION_CACHE_SIZE);
                for entry in table.iter() {
                    assert!(entry.is_empty() && !entry.is_tombstone());
                }
            }
        })
        .join()
        .unwrap();
    }

    /// The bias must round-trip every index a table can hold, including the
    /// first (which the old miss encoding could not share a zero with) and
    /// the last (which must still fit in a `u16` after the +1).
    #[test]
    fn direct_index_round_trips_first_and_last_table_index() {
        for index in [0, 1, ARRAY_TAIL_TRANSITION_CACHE_SIZE - 1] {
            let entry = ArrayTailDirectIndex {
                shape_id: LayoutWord(7),
                forward: ArrayTailDirectIndex::encode(index),
                reverse: ArrayTailDirectIndex::encode(index),
            };
            assert_eq!(entry.forward_index(), Some(index));
            assert_eq!(entry.reverse_index(), Some(index));
        }
    }
}
