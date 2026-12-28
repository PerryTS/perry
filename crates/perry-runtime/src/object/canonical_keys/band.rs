//! R-STATIC-BAND S1: the trie's node column and edge index in the program's
//! static band. The driver lays both out in writable data in these storage
//! types (`perry_abi::PerryBandNodeV1`, `perry_abi::PerryBandEdgeV1`); the
//! primary agent adopts them in place ([`adopt_static_band`]): each table's
//! storage IS the band array until the table outgrows it, then the table
//! moves to the heap (one copy or rehash) and the array is abandoned (never
//! freed, never read again). A table is image OR heap, never both. Every
//! other agent births its trie from the read-only seed image rows
//! (`birth_seed_nodes`), so no agent reads another agent's adopted tables.
//!
//! GC view: a node row holds a weak list address (an image cell at
//! adoption; a run-time node's or a re-published band node's list is a
//! non-moving canonical list) and integers; an edge row only integers. The
//! band holds no GC heap object, needs no root, barrier or remembered-set
//! role, and the weak prune (`prune_dead_canonical_keys`) visits its rows
//! whatever their storage.
use super::*;
use perry_abi::{PerryBandEdgeV1, PerryBandNodeV1, PerryStaticBandV1};

// The runtime's node and node-shape rows ARE the band's rows (64-bit
// targets, the only ones that adopt a band).
#[cfg(target_pointer_width = "64")]
const _: () = {
    use perry_abi::PerryBandNodeShapesV1;
    use std::mem::{align_of, offset_of, size_of};
    assert!(size_of::<NodeShapes>() == size_of::<PerryBandNodeShapesV1>());
    assert!(align_of::<NodeShapes>() == align_of::<PerryBandNodeShapesV1>());
    assert!(
        offset_of!(NodeShapes, backing_owner) == offset_of!(PerryBandNodeShapesV1, backing_owner)
    );
    assert!(offset_of!(NodeShapes, list) == offset_of!(PerryBandNodeShapesV1, family));
    assert!(crate::object::shapes::LIST_SHAPES_FAMILY_OFFSET == 0);
    assert!(
        offset_of!(PerryBandNodeShapesV1, index) - offset_of!(PerryBandNodeShapesV1, family)
            == crate::object::shapes::LIST_SHAPES_INDEX_OFFSET
    );
    assert!(size_of::<Node>() == size_of::<PerryBandNodeV1>());
    assert!(align_of::<Node>() == align_of::<PerryBandNodeV1>());
    assert!(offset_of!(Node, addr) == offset_of!(PerryBandNodeV1, addr));
    assert!(offset_of!(Node, edge_hash) == offset_of!(PerryBandNodeV1, edge_hash));
    assert!(offset_of!(Node, parent) == offset_of!(PerryBandNodeV1, parent));
    assert!(offset_of!(Node, next) == offset_of!(PerryBandNodeV1, next));
    assert!(offset_of!(Node, len) == offset_of!(PerryBandNodeV1, len));
    assert!(offset_of!(Node, backing_slots) == offset_of!(PerryBandNodeV1, backing_slots));
    assert!(offset_of!(Node, run) == offset_of!(PerryBandNodeV1, run));
    assert!(offset_of!(Node, published) == offset_of!(PerryBandNodeV1, published));
    assert!(offset_of!(Node, all_ptr) == offset_of!(PerryBandNodeV1, all_ptr));
    assert!(offset_of!(Node, image_plain) == offset_of!(PerryBandNodeV1, image_plain));
};

/// An open-addressed table's slot storage: the band array an agent adopted
/// (image), or a heap allocation; a rehash replaces it whole. Plain-data
/// rows only.
pub(super) struct BandVec<T: Copy> {
    ptr: std::ptr::NonNull<T>,
    len: usize,
    cap: usize,
    heap: bool,
}

impl<T: Copy> BandVec<T> {
    pub(super) fn from_vec(v: Vec<T>) -> Self {
        let mut v = std::mem::ManuallyDrop::new(v);
        BandVec {
            // SAFETY: a Vec's pointer is never null.
            ptr: unsafe { std::ptr::NonNull::new_unchecked(v.as_mut_ptr()) },
            len: v.len(),
            cap: v.capacity(),
            heap: true,
        }
    }

    /// # Safety
    /// `ptr` names `len` initialized rows this table owns from now on (the
    /// program's band array, claimed once).
    unsafe fn image(ptr: *mut T, len: usize) -> Self {
        BandVec {
            ptr: std::ptr::NonNull::new(ptr).expect("a band array"),
            len,
            cap: len,
            heap: false,
        }
    }

    /// Is the storage still the adopted band array?
    #[cfg(test)]
    pub(super) fn is_image(&self) -> bool {
        !self.heap
    }
}

impl<T: Copy> std::ops::Deref for BandVec<T> {
    type Target = [T];
    #[inline(always)]
    fn deref(&self) -> &[T] {
        // SAFETY: `len` initialized rows.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl<T: Copy> std::ops::DerefMut for BandVec<T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: `len` initialized rows, owned by this table.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl<T: Copy> Drop for BandVec<T> {
    fn drop(&mut self) {
        if self.heap {
            // SAFETY: a heap table is a Vec's raw parts.
            drop(unsafe { Vec::from_raw_parts(self.ptr.as_ptr(), self.len, self.cap) });
        }
    }
}

/// The node column: an adopted band's rows are ids `0..band_len`, in place
/// in the band array (the first chunk); ids above them live in a heap chunk
/// appended behind it (id `band_len + k` is heap row `k`). Growth past the
/// band array appends to the heap chunk and copies no band row; holders keep
/// node ids, never row addresses. A trie born without a band has an empty
/// first chunk. The band array is never freed and never moves.
pub(super) struct BandColumn<T: Copy> {
    band: *mut T,
    /// Rows of the band chunk in use (`<= band_cap`; below it only after a
    /// `clear`, when the heap chunk is empty).
    band_len: usize,
    band_cap: usize,
    heap: Vec<T>,
}

impl<T: Copy> BandColumn<T> {
    pub(super) fn from_vec(v: Vec<T>) -> Self {
        BandColumn {
            band: std::ptr::null_mut(),
            band_len: 0,
            band_cap: 0,
            heap: v,
        }
    }

    /// # Safety
    /// `ptr` names `len` initialized rows this column owns from now on (the
    /// program's band array, claimed once).
    unsafe fn adopt(ptr: *mut T, len: usize) -> Self {
        assert!(!ptr.is_null(), "a band array");
        BandColumn {
            band: ptr,
            band_len: len,
            band_cap: len,
            heap: Vec::new(),
        }
    }

    /// Does the column's first chunk hold the adopted band array?
    #[cfg(any(
        test,
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
    ))]
    pub(super) fn is_image(&self) -> bool {
        self.band_cap != 0
    }

    /// Rows the column holds without allocating (band array + heap chunk).
    pub(super) fn capacity(&self) -> usize {
        self.band_cap + self.heap.capacity()
    }

    /// Rows in the heap chunk.
    #[cfg(test)]
    pub(super) fn heap_rows(&self) -> usize {
        self.heap.len()
    }

    #[inline(always)]
    pub(super) fn len(&self) -> usize {
        self.band_len + self.heap.len()
    }

    #[inline(always)]
    pub(super) fn get(&self, id: usize) -> Option<&T> {
        if id < self.band_len {
            // SAFETY: an initialized band row.
            Some(unsafe { &*self.band.add(id) })
        } else {
            self.heap.get(id.wrapping_sub(self.band_cap))
        }
    }

    #[cfg(any(
        test,
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
    ))]
    #[inline(always)]
    pub(super) fn get_mut(&mut self, id: usize) -> Option<&mut T> {
        if id < self.band_len {
            // SAFETY: an initialized band row this column owns.
            Some(unsafe { &mut *self.band.add(id) })
        } else {
            self.heap.get_mut(id.wrapping_sub(self.band_cap))
        }
    }

    #[inline]
    pub(super) fn push(&mut self, value: T) {
        // `get`/`index` read heap row `id - band_cap`: the heap chunk holds
        // rows only while the band chunk is full.
        debug_assert!(self.heap.is_empty() || self.band_len == self.band_cap);
        if self.band_len < self.band_cap {
            // SAFETY: below the band array's length; the heap chunk is empty.
            // GC_STORE_AUDIT(POINTER_FREE): a band row is static data that holds
            // no GC heap object (module doc, "GC view").
            unsafe { self.band.add(self.band_len).write(value) };
            self.band_len += 1;
        } else {
            self.heap.push(value);
        }
    }

    pub(super) fn reserve(&mut self, extra: usize) {
        let room = self.band_cap - self.band_len;
        if extra > room {
            self.heap.reserve(extra - room);
        }
    }

    #[cfg(any(
        test,
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
    ))]
    pub(super) fn clear(&mut self) {
        self.band_len = 0;
        self.heap.clear();
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &T> + '_ {
        // SAFETY: the band chunk's initialized rows (empty when null).
        let band: &[T] = if self.band.is_null() {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.band, self.band_len) }
        };
        band.iter().chain(self.heap.iter())
    }
}

impl<T: Copy> std::ops::Index<usize> for BandColumn<T> {
    type Output = T;
    #[inline(always)]
    fn index(&self, id: usize) -> &T {
        if id < self.band_len {
            // SAFETY: an initialized band row.
            unsafe { &*self.band.add(id) }
        } else {
            &self.heap[id.wrapping_sub(self.band_cap)]
        }
    }
}

impl<T: Copy> std::ops::IndexMut<usize> for BandColumn<T> {
    #[inline(always)]
    fn index_mut(&mut self, id: usize) -> &mut T {
        if id < self.band_len {
            // SAFETY: an initialized band row this column owns.
            unsafe { &mut *self.band.add(id) }
        } else {
            &mut self.heap[id.wrapping_sub(self.band_cap)]
        }
    }
}

/// The trie's `(parent node, appended-slot hash)` -> first-candidate index:
/// open addressing, home slot `perry_abi::facts::edge_slot_hash` masked by
/// the power-of-two capacity, linear probe, at most half full. An empty
/// slot's head is `NO_NODE` (a bucket with no node is removed).
pub(super) struct EdgeIndex {
    slots: BandVec<PerryBandEdgeV1>,
    len: usize,
}

const EDGE_MIN_CAP: usize = 16;

/// More than the band load (`perry_abi::BAND_LOAD_NUM / BAND_LOAD_DEN`) of
/// `cap` slots?
#[inline(always)]
fn over_load(len: usize, cap: usize) -> bool {
    len * perry_abi::BAND_LOAD_DEN > cap * perry_abi::BAND_LOAD_NUM
}

impl EdgeIndex {
    pub(super) fn new() -> Self {
        EdgeIndex {
            slots: BandVec::from_vec(Vec::new()),
            len: 0,
        }
    }

    #[inline]
    fn home(&self, key: (u32, u64)) -> usize {
        perry_abi::facts::edge_slot_hash(key.0, key.1) as usize & (self.slots.len() - 1)
    }

    #[inline]
    fn find(&self, key: (u32, u64)) -> Option<usize> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut i = self.home(key);
        loop {
            let slot = &self.slots[i];
            if slot.head == NO_NODE {
                return None;
            }
            if slot.parent == key.0 && slot.edge_hash == key.1 {
                return Some(i);
            }
            i = (i + 1) & mask;
        }
    }

    #[inline]
    pub(super) fn get(&self, key: &(u32, u64)) -> Option<&u32> {
        self.find(*key).map(|i| &self.slots[i].head)
    }

    #[cfg(test)]
    pub(super) fn contains_key(&self, key: &(u32, u64)) -> bool {
        self.find(*key).is_some()
    }

    /// The bucket's head, entered as `NO_NODE` when absent; the caller
    /// stores a node into it before the next index operation.
    #[inline]
    pub(super) fn head_mut(&mut self, key: (u32, u64)) -> &mut u32 {
        if let Some(i) = self.find(key) {
            return &mut self.slots[i].head;
        }
        if over_load(self.len + 1, self.slots.len()) {
            self.grow(self.len + 1);
        }
        let i = self.vacant_for(key);
        self.slots[i] = PerryBandEdgeV1 {
            edge_hash: key.1,
            parent: key.0,
            head: NO_NODE,
        };
        self.len += 1;
        &mut self.slots[i].head
    }

    /// The first empty slot on `key`'s probe path (the key is absent and the
    /// table has room).
    #[inline]
    fn vacant_for(&self, key: (u32, u64)) -> usize {
        let mask = self.slots.len() - 1;
        let mut i = self.home(key);
        while self.slots[i].head != NO_NODE {
            i = (i + 1) & mask;
        }
        i
    }

    #[cfg(any(
        test,
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
    ))]
    pub(super) fn insert(&mut self, key: (u32, u64), head: u32) {
        *self.head_mut(key) = head;
    }

    pub(super) fn reserve(&mut self, extra: usize) {
        if over_load(self.len + extra, self.slots.len()) {
            self.grow(self.len + extra);
        }
    }

    /// Rehash into a heap table with room for `need` entries at half load.
    /// An image table's band array is abandoned.
    #[cold]
    #[inline(never)]
    fn grow(&mut self, need: usize) {
        let mut cap = self.slots.len().max(EDGE_MIN_CAP);
        while over_load(need, cap) {
            cap *= 2;
        }
        let old = std::mem::replace(
            &mut self.slots,
            BandVec::from_vec(vec![PerryBandEdgeV1::EMPTY; cap]),
        );
        for slot in old.iter().filter(|slot| slot.head != NO_NODE) {
            let i = self.vacant_for((slot.parent, slot.edge_hash));
            self.slots[i] = *slot;
        }
    }

    /// Keep the buckets `keep` accepts (it may rewrite their head), in slot
    /// order. A kept bucket keeps its slot and its head is written only when
    /// it changes; when a bucket was dropped the survivors are re-placed in
    /// the same storage (an open-addressed probe chain cannot keep a hole).
    /// STATICRO1 band guard: a collection that drops nothing leaves an
    /// adopted band's edge table bytes as they were.
    pub(super) fn retain(&mut self, mut keep: impl FnMut(&(u32, u64), &mut u32) -> bool) {
        let mut dropped = false;
        for i in 0..self.slots.len() {
            let slot = self.slots[i];
            if slot.head == NO_NODE {
                continue;
            }
            let mut head = slot.head;
            if !keep(&(slot.parent, slot.edge_hash), &mut head) {
                head = NO_NODE;
                dropped = true;
            }
            if head != slot.head {
                self.slots[i].head = head;
            }
        }
        if !dropped {
            return;
        }
        let live: Vec<PerryBandEdgeV1> = self
            .slots
            .iter()
            .filter(|slot| slot.head != NO_NODE)
            .copied()
            .collect();
        self.slots.fill(PerryBandEdgeV1::EMPTY);
        self.len = 0;
        for slot in live {
            let i = self.vacant_for((slot.parent, slot.edge_hash));
            self.slots[i] = slot;
            self.len += 1;
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = ((u32, u64), u32)> + '_ {
        self.slots
            .iter()
            .filter(|slot| slot.head != NO_NODE)
            .map(|slot| ((slot.parent, slot.edge_hash), slot.head))
    }

    #[cfg(any(
        test,
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
    ))]
    pub(super) fn clear(&mut self) {
        self.slots.fill(PerryBandEdgeV1::EMPTY);
        self.len = 0;
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(super) fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// Is the storage still the adopted band array?
    #[cfg(test)]
    pub(super) fn is_image(&self) -> bool {
        self.slots.is_image()
    }
}

impl std::ops::Index<&(u32, u64)> for EdgeIndex {
    type Output = u32;
    fn index(&self, key: &(u32, u64)) -> &u32 {
        self.get(key).expect("an edge bucket")
    }
}

/// Adopt the program's static band as this agent's trie: its node rows
/// (root, then image ordinal `i` as node `i + 1`) become the node column and
/// its edge slots the edge index, in place. Refused (`false`, nothing
/// changed) unless the trie holds only its root, equal to the band's root,
/// and the band names `rows + 1` nodes and a power-of-two edge table.
///
/// # Safety
/// `band` is the program's static band, claimed by this agent alone
/// (`static_shapes::claim_static_band`); GC is suppressed.
pub(crate) unsafe fn adopt_static_band(band: &PerryStaticBandV1, rows: usize) -> bool {
    debug_assert!(crate::gc::gc_is_suppressed());
    with_table_or(false, |t| t.adopt_band(band, rows))
}

impl CanonicalTable {
    unsafe fn adopt_band(&mut self, band: &PerryStaticBandV1, rows: usize) -> bool {
        if self.nodes.len() != 1 || self.free != NO_NODE || !self.edges.is_empty() {
            return false;
        }
        let n = band.node_count as usize;
        if n != rows + 1 + band.desc_nodes as usize
            || n >= NODE_ID_LIMIT as usize
            || band.nodes.is_null()
            || band.edges.is_null()
            || !(band.edge_cap as usize).is_power_of_two()
            || over_load(band.edge_len as usize, band.edge_cap as usize)
        {
            return false;
        }
        let nodes = band.nodes.cast::<Node>();
        if !(*nodes).same_row(&self.nodes[ROOT_NODE as usize]) || band.node_shapes.is_null() {
            return false;
        }
        let shapes = band.node_shapes.cast::<NodeShapes>();
        if self.shapes.len != 1
            || self.shapes.has_band()
            || !self.shapes[ROOT_NODE as usize].list.is_empty()
            || (*shapes).backing_owner != self.shapes[ROOT_NODE as usize].backing_owner
            || !(*shapes).list.is_empty()
        {
            return false;
        }
        // GC review C4: every pointer word of the adopted node rows is an
        // image cell (always checked in debug builds).
        #[cfg(debug_assertions)]
        for id in 1..n {
            let addr = (*nodes.add(id)).addr;
            debug_assert!(
                crate::gc::image_cells::is_image_cell(addr),
                "band node {id}'s list {addr:#x} is not an image cell"
            );
        }
        // GC review C4 / band rule: a band node-shape row owns no heap memory
        // (inline family, no slot index).
        #[cfg(debug_assertions)]
        for id in 0..n {
            debug_assert!(
                !(*shapes.add(id)).owns_heap(),
                "band node {id}'s shape row owns heap memory"
            );
        }
        self.nodes = BandColumn::adopt(nodes, n);
        self.edges = EdgeIndex {
            slots: BandVec::image(band.edges, band.edge_cap as usize),
            len: band.edge_len as usize,
        };
        self.shapes.adopt_band(shapes, n);
        self.band_nodes = (n - 1) as u32;
        let m = (n - 1) as u64;
        self.minted += m;
        CANON_MINTED.fetch_add(m, std::sync::atomic::Ordering::Relaxed);
        CANON_LIVE.fetch_add(m, std::sync::atomic::Ordering::Relaxed);
        CANON_WORDS.fetch_add(band.published_words, std::sync::atomic::Ordering::Relaxed);
        CANON_PUBLISHED.fetch_add(
            u64::from(band.published),
            std::sync::atomic::Ordering::Relaxed,
        );
        true
    }
}

impl Node {
    /// Field-for-field equality of two node rows.
    pub(super) fn same_row(&self, other: &Node) -> bool {
        self.addr == other.addr
            && self.published == other.published
            && self.parent == other.parent
            && self.edge_hash == other.edge_hash
            && self.next == other.next
            && self.len == other.len
            && self.all_ptr == other.all_ptr
            && self.backing_slots == other.backing_slots
            && self.run == other.run
            && self.image_plain == other.image_plain
    }
}

/// `PERRY_SEED_IMAGE_VERIFY` after an adoption: the adopted trie against the
/// computed one, entry for entry. The computed trie is born from the seed
/// image's rows into a scratch table (`birth_image_nodes`) and each node an
/// imaged seed names is published as the seed's link publishes it (its cell,
/// all-pointer, `image_plain` from the seed's flags). `None`: equal.
///
/// # Safety
/// The agent just adopted the band born from `rows` and `seeds`.
pub(crate) unsafe fn adopted_band_differs(
    rows: &[crate::codegen_abi::PerryTrieNodeImageV2],
    entries: &[crate::codegen_abi::PerrySeedImageEntryV2],
    seeds: &[crate::codegen_abi::PerryStaticSeedV1],
) -> Option<String> {
    // The scratch birth counts its nodes in the process census: put the
    // census back after the comparison (a diagnostics knob, at startup).
    use std::sync::atomic::Ordering::Relaxed;
    let census = [&CANON_MINTED, &CANON_LIVE, &CANON_WORDS, &CANON_PUBLISHED];
    let saved = census.map(|c| c.load(Relaxed));
    let out = scratch_band_differs(rows, entries, seeds);
    for (c, v) in census.iter().zip(saved) {
        c.store(v, Relaxed);
    }
    out
}

unsafe fn scratch_band_differs(
    rows: &[crate::codegen_abi::PerryTrieNodeImageV2],
    entries: &[crate::codegen_abi::PerrySeedImageEntryV2],
    seeds: &[crate::codegen_abi::PerryStaticSeedV1],
) -> Option<String> {
    let mut computed = CanonicalTable::new();
    if !computed.birth_image_nodes(rows) {
        return Some("the computed birth refused the rows".into());
    }
    for (seed, entry) in seeds.iter().zip(entries) {
        if entry.node == crate::codegen_abi::SEED_IMAGE_NO_NODE
            || seed.key_count == 0
            || seed.packed.is_null()
            || seed.packed_len == 0
            || seed.keys.is_null()
            || seed.list.is_null()
        {
            continue;
        }
        let id = entry.node as usize + 1;
        if id >= computed.nodes.len() {
            return Some(format!("seed names node {id} past the rows"));
        }
        if !computed.nodes[id].published {
            computed.publish(id as u32, seed.list as usize, true);
            computed.nodes[id].image_plain = entry.flags & crate::codegen_abi::SEED_KEYS_PLAIN != 0;
        }
    }
    with_table_or(Some("no table".into()), |t| {
        if t.nodes.len() < computed.nodes.len() {
            return Some("fewer adopted nodes".into());
        }
        for id in 0..computed.nodes.len() {
            if !t.nodes[id].same_row(&computed.nodes[id]) {
                let row = |n: &Node| {
                    format!(
                        "addr={:#x} pub={} parent={} hash={:#x} next={} len={} all_ptr={} backing={} run={} plain={}",
                        n.addr,
                        n.published,
                        n.parent,
                        n.edge_hash,
                        n.next,
                        n.len,
                        n.all_ptr,
                        n.backing_slots,
                        n.run,
                        n.image_plain
                    )
                };
                return Some(format!(
                    "node {id}: adopted {} computed {}",
                    row(&t.nodes[id]),
                    row(&computed.nodes[id])
                ));
            }
        }
        for (key, head) in computed.edges.iter() {
            if t.edges.get(&key) != Some(&head) {
                return Some(format!("edge {key:?}"));
            }
        }
        None
    })
}

/// The adopted band's node count (0: the trie was born, not adopted).
pub(crate) fn band_nodes() -> u32 {
    with_table_or(0, |t| t.band_nodes)
}

/// Is the node column's first chunk the band array (`.0`) / is the edge
/// index still the band array (`.1`)?
#[cfg(test)]
pub(crate) fn band_storage_is_image() -> (bool, bool) {
    with_table_or((false, false), |t| (t.nodes.is_image(), t.edges.is_image()))
}

/// A snapshot restore (`snap_image::reset_to`) on this thread's trie with
/// its own baseline (tests: it must refuse an adopted band).
#[cfg(test)]
pub(crate) fn snapshot_reset_for_test() {
    with_table_or((), |t| {
        let b = super::snap_image::baseline_of(t);
        super::snap_image::reset_to(t, &b);
    })
}

/// Node rows in the heap chunk behind the band array.
#[cfg(test)]
pub(crate) fn band_node_heap_rows() -> usize {
    with_table_or(0, |t| t.nodes.heap_rows())
}

/// The edge index: (buckets, slots, total probe distance).
pub(crate) fn edge_index_stats() -> (usize, usize, usize) {
    with_table_or((0, 0, 0), |t| {
        let e = &t.edges;
        let mask = e.capacity().wrapping_sub(1);
        let dist = e
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.head != NO_NODE)
            .map(|(i, slot)| {
                i.wrapping_sub(
                    perry_abi::facts::edge_slot_hash(slot.parent, slot.edge_hash) as usize,
                ) & mask
            })
            .sum();
        (e.len(), e.capacity(), dist)
    })
}

/// The list addresses of the node column by id (tests).
#[cfg(test)]
pub(crate) fn node_addrs() -> Vec<usize> {
    with_table_or(Vec::new(), |t| t.nodes.iter().map(|n| n.addr).collect())
}

#[cfg(all(test, unix))]
#[path = "band_guard_tests.rs"]
mod band_guard_tests;
