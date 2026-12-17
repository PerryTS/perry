//! STATICRO1 band guards (R-STATIC-BAND S4.1): an adopted band's node rows
//! and edge slots are image pages; a step that changes nothing leaves them
//! unwritten. The rows sit on a page mapped read-only before the step, so a
//! write of an equal value faults.
use super::*;

/// `rows` copied onto their own page(s), which [`ReadOnlyRows::seal`] maps
/// read-only.
struct ReadOnlyRows<T: Copy> {
    ptr: *mut T,
    bytes: usize,
}

impl<T: Copy> ReadOnlyRows<T> {
    fn new(rows: &[T]) -> Self {
        let bytes = (std::mem::size_of_val(rows)).max(1).next_multiple_of(4096);
        // SAFETY: a fresh private anonymous mapping.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                bytes,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        assert_ne!(ptr, libc::MAP_FAILED);
        let ptr = ptr.cast::<T>();
        // SAFETY: the mapping holds `rows.len()` rows.
        unsafe { std::ptr::copy_nonoverlapping(rows.as_ptr(), ptr, rows.len()) };
        Self { ptr, bytes }
    }

    fn protect(&self, prot: libc::c_int) {
        // SAFETY: this value's own mapping.
        assert_eq!(
            unsafe { libc::mprotect(self.ptr.cast(), self.bytes, prot) },
            0
        );
    }

    fn seal(&self) {
        self.protect(libc::PROT_READ);
    }

    fn unseal(&self) {
        self.protect(libc::PROT_READ | libc::PROT_WRITE);
    }
}

/// A trie whose node column is an adopted band of the root and one band
/// node `1` (`(ROOT_NODE, hash)`, the head of its bucket, `run` given).
fn table_with_band_node(run: u32, hash: u64) -> (CanonicalTable, ReadOnlyRows<Node>) {
    let mut table = CanonicalTable::new();
    let root = table.nodes[ROOT_NODE as usize];
    let node = Node {
        addr: 0x1000,
        published: true,
        parent: ROOT_NODE,
        edge_hash: hash,
        next: NO_NODE,
        len: 1,
        all_ptr: true,
        backing_slots: 0,
        run,
        image_plain: false,
    };
    let rows = ReadOnlyRows::new(&[root, node]);
    // SAFETY: the two rows above, owned by this column from now on.
    table.nodes = unsafe { BandColumn::adopt(rows.ptr, 2) };
    table.shapes.push(NodeShapes::vacant());
    table.band_nodes = 1;
    table.edges.insert((ROOT_NODE, hash), 1);
    (table, rows)
}

#[test]
fn note_reached_leaves_an_equal_node_unwritten() {
    let _lock = crate::gc::global_side_table_test_lock();
    // A node on a unique lineage is written once (run -> 0) ...
    let (mut table, rows) = table_with_band_node(3, 0x51);
    table.note_reached(1);
    assert_eq!(table.nodes[1].run, 0);
    // ... and never again: another arrival at it writes nothing.
    rows.seal();
    table.note_reached(1);
    table.note_reached(1);
    assert_eq!(table.nodes[1].run, 0);
    // A collection that retires a heap node in the band node's bucket
    // relinks the chain; the band node's `next` already ends it.
    rows.unseal();
    let heap = table.alloc_node(0x2000, ROOT_NODE, 0x51, 1, true, true);
    assert_eq!(table.nodes[heap as usize].next, 1);
    assert_eq!(table.nodes[1].next, NO_NODE);
    rows.seal();
    table.free_nodes(&[heap]);
    assert_eq!(table.edges.get(&(ROOT_NODE, 0x51)), Some(&1));
    assert_eq!(table.nodes[1].next, NO_NODE);
    rows.unseal();
}

#[test]
fn retain_without_removal_keeps_the_edge_table_bytes() {
    let _lock = crate::gc::global_side_table_test_lock();
    let mut heap = EdgeIndex::new();
    let keys: Vec<(u32, u64)> = (1..=6).map(|i| (ROOT_NODE, 0x100 + i)).collect();
    for (i, key) in keys.iter().enumerate() {
        heap.insert(*key, i as u32 + 1);
    }
    let cap = heap.capacity();
    let rows = ReadOnlyRows::new(&heap.slots[..]);
    let before: Vec<PerryBandEdgeV1> = heap.slots.to_vec();
    // SAFETY: `cap` slots copied above, owned by this index from now on.
    let mut edges = EdgeIndex {
        slots: unsafe { BandVec::image(rows.ptr, cap) },
        len: heap.len(),
    };
    rows.seal();
    // Every bucket kept, its head unchanged.
    let mut seen = 0;
    edges.retain(|_, _| {
        seen += 1;
        true
    });
    assert_eq!(seen, keys.len());
    assert_eq!(edges.len(), keys.len());
    assert_eq!(&edges.slots[..], &before[..]);
    // A dropped bucket re-places the survivors in the same storage.
    rows.unseal();
    edges.retain(|key, _| *key != keys[2]);
    assert_eq!(edges.len(), keys.len() - 1);
    assert!(edges.get(&keys[2]).is_none());
    for (i, key) in keys.iter().enumerate().filter(|(i, _)| *i != 2) {
        assert_eq!(edges.get(key), Some(&(i as u32 + 1)));
    }
    assert!(edges.is_image());
}
