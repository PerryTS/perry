//! Initialize image layouts from their compiler-computed key hashes. The
//! ordinary canonical trie remains the sole identity and lifetime authority.
use super::*;
use crate::object::layout_desc::PerryLayoutKey;

/// Initialize canonical keys using immutable image hashes and one trie walk.
/// Keep the generic initializer's allocation order, including duplicate lists:
/// this isolates the startup saving from changes to the program's heap layout.
/// Non-image and bound-symbol layouts retain the generic initializer.
///
/// # Safety
/// Descriptors and their atoms are valid, with hashes matching their strings.
/// GC must remain suppressed through this call, as for layout registration.
#[cold]
#[inline(never)]
pub(crate) unsafe fn from_static_layout(
    _proof: &SharedLayout,
    keys: &[PerryLayoutKey],
    mapped: bool,
) -> Option<CanonicalKeys> {
    debug_assert!(crate::gc::gc_is_suppressed());
    if keys.is_empty() {
        return Some(CanonicalKeys::EMPTY);
    }
    if keys.iter().any(|key| {
        key.atom.is_null()
            || (*key.atom).kind != crate::codegen_abi::ATOM_KIND_STRING
            || (*key.atom).string.is_null()
            || !crate::string::is_image_string((*key.atom).string)
    }) {
        return None;
    }
    let token = |key: &PerryLayoutKey| edge_entry(key.attrs, key.slot, mapped);
    let count = keys.len() as u32;
    let fresh = crate::object::key_attrs::alloc_canonical_key_list(
        count,
        true,
        mapped || keys.iter().any(|key| key.attrs != 0),
    );
    let values = crate::array::array_elements_ptr(fresh);
    let attrs = crate::object::key_attrs::keys_attrs(fresh);
    for (i, key) in keys.iter().enumerate() {
        // GC_STORE_AUDIT(INIT): unpublished old backing, immutable image key;
        // no old-to-young edge is installed and collection is suppressed.
        *values.add(i) = JSValue::string_ptr((*key.atom).string.cast_mut()).bits();
        if !attrs.is_null() {
            crate::object::key_attrs::attrs_write(attrs, i as u32, key.attrs, &*key.atom);
            if mapped {
                crate::object::key_attrs::attrs_write_slot(attrs, i as u32, key.slot);
            }
        }
    }
    (*fresh).length = count;
    stamp_shared(fresh);
    Some(with_table_or(
        CanonicalKeys::new(fresh, count, NO_NODE),
        |t| {
            let mut parent = ROOT_NODE;
            let mut missing = false;
            for (i, key) in keys.iter().enumerate() {
                let atom = &*key.atom;
                let entry = token(key);
                let hash = edge_hash_with_entry(atom.hash, entry);
                if !missing {
                    if let Some(id) =
                        probe_node(t, parent, i as u32, Appended::Key(atom.string), entry, hash)
                    {
                        parent = id;
                        continue;
                    }
                    // An absent edge makes its entire suffix absent. Every edge
                    // before this point has already been checked exactly once.
                    missing = true;
                }
                parent = t.alloc_node(fresh as usize, parent, hash, i as u32 + 1, true, false);
            }
            let node = &t.nodes[parent as usize];
            if node.published {
                let existing = weak_hit(node.addr, count, parent);
                t.note_reached(parent);
                return existing;
            }
            t.publish(parent, fresh as usize, true);
            t.own_backing(parent, count);
            CanonicalKeys::new(fresh, count, parent)
        },
    ))
}

#[cfg(test)]
mod tests;

/// WRT step 2: link a canonical key list the compiler emitted as a cell of
/// the realm image into this agent's trie. `cell` is the user address of a
/// list holding exactly the strings of `keys`' atoms, in order; the
/// canonical list of that key sequence in this agent is then the cell, or
/// the list a receiver published first. `None` when a key is not an image
/// atom, or the cell does not hold its string: the caller mints by names.
///
/// # Safety
/// `keys` are this program's atom records and `cell` an image cell of
/// `keys.len()` slots. GC is suppressed, as for layout registration.
#[cold]
#[inline(never)]
pub(crate) unsafe fn link_image_list(
    _proof: &SharedLayout,
    keys: &[PerryLayoutKey],
    cell: *mut ArrayHeader,
) -> Option<CanonicalKeys> {
    debug_assert!(crate::gc::gc_is_suppressed());
    let count = keys.len() as u32;
    if keys.is_empty()
        || !crate::value::addr_class::realm::is_image_object(cell as usize)
        || (*cell).length != count
    {
        return None;
    }
    // GC review (S3): a linked cell is an immutable image list the
    // compiler stamped shape-shared, so no in-place writer ever takes it.
    debug_assert!(
        (*crate::gc::header_from_trusted_user_ptr(cell.cast())).gc_flags
            & crate::gc::GC_FLAG_SHAPE_SHARED
            != 0,
        "a linked image key list cell is shape-shared"
    );
    let slots = crate::array::array_elements_ptr(cell) as *const u64;
    let mapped = keys
        .iter()
        .enumerate()
        .any(|(i, key)| key.slot as usize != i);
    for (i, key) in keys.iter().enumerate() {
        if key.atom.is_null() {
            return None;
        }
        let atom = &*key.atom;
        if atom.kind == crate::codegen_abi::ATOM_KIND_BINDING_SYMBOL {
            return None;
        }
        if atom.kind == crate::codegen_abi::ATOM_KIND_STRING
            && (atom.string.is_null() || !crate::string::is_image_string(atom.string))
        {
            return None;
        }
        let expected = crate::object::layout_desc::layout_key_word(key, &[], &mut 0);
        if *slots.add(i) != expected {
            return None;
        }
        let entry = edge_entry(key.attrs, key.slot, mapped);
        if crate::object::key_attrs::token_of_word(crate::object::key_attrs::key_word(
            cell, i as u32,
        )) != entry
        {
            return None;
        }
    }
    Some(with_table_or(
        CanonicalKeys::new(cell, count, NO_NODE),
        |t| {
            let mut parent = ROOT_NODE;
            let mut missing = false;
            for (i, key) in keys.iter().enumerate() {
                let atom = &*key.atom;
                let entry = edge_entry(key.attrs, key.slot, mapped);
                let appended = if atom.kind == crate::codegen_abi::ATOM_KIND_STRING {
                    Appended::Key(atom.string)
                } else {
                    Appended::Slot(JSValue::from_bits(*slots.add(i)))
                };
                let hash = if atom.kind == crate::codegen_abi::ATOM_KIND_STRING {
                    edge_hash_with_entry(atom.hash, entry)
                } else {
                    appended.edge_hash(entry)
                };
                if !missing {
                    if let Some(id) = probe_node(t, parent, i as u32, appended, entry, hash) {
                        parent = id;
                        continue;
                    }
                    missing = true;
                }
                parent = t.alloc_node(cell as usize, parent, hash, i as u32 + 1, true, false);
            }
            let node = &t.nodes[parent as usize];
            if node.published {
                let existing = weak_hit(node.addr, count, parent);
                t.note_reached(parent);
                return existing;
            }
            // The cell is image data: no backing was allocated for it.
            t.publish(parent, cell as usize, true);
            CanonicalKeys::new(cell, count, parent)
        },
    ))
}

static SEED_IMAGE_VERIFY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PLAIN_LISTS_VERIFIED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The program's seed image asked birth to check it (`PERRY_SEED_IMAGE_VERIFY`
/// at compile time).
#[inline]
pub(crate) fn seed_image_verifies() -> bool {
    SEED_IMAGE_VERIFY.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn set_seed_image_verifies() {
    SEED_IMAGE_VERIFY.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn note_plain_list_verified() {
    PLAIN_LISTS_VERIFIED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn plain_lists_verified() -> u32 {
    PLAIN_LISTS_VERIFIED.load(std::sync::atomic::Ordering::Relaxed)
}

/// A seed image that does not describe its own seeds: a driver bug.
#[cold]
#[inline(never)]
pub(crate) fn broken_seed_image(what: &str) -> ! {
    eprintln!("Perry internal error: the program's seed image is broken: {what}");
    #[cfg(test)]
    panic!("broken seed image: {what}");
    #[cfg(not(test))]
    std::process::abort();
}

/// SEEDLINK S2 (R-SEED-BORN): the agent's trie starts with the program's seed
/// nodes. Seeds are the first lists an agent links, so the table holds only
/// its root: the rows are appended as nodes `1..=n` (image ordinal + 1), each
/// entered under its `(parent, edge hash)` bucket as [`CanonicalTable::alloc_node`]
/// enters a node, and counted once. No node is published here: each seed
/// publishes its own ([`seed_image_node_keys`]). False, with nothing changed,
/// when the table already holds another node (the seeds then link from their
/// keys, [`link_image_list`]).
///
/// # Safety
/// `rows` is the program's seed image's nodes. GC is suppressed.
pub(crate) unsafe fn birth_seed_nodes(rows: &[crate::codegen_abi::PerryTrieNodeImageV2]) -> bool {
    debug_assert!(crate::gc::gc_is_suppressed());
    with_table_or(false, |t| t.birth_image_nodes(rows))
}

impl CanonicalTable {
    pub(super) fn birth_image_nodes(
        &mut self,
        rows: &[crate::codegen_abi::PerryTrieNodeImageV2],
    ) -> bool {
        if self.nodes.len() != 1 || self.free != NO_NODE || !self.edges.is_empty() {
            return false;
        }
        if rows.len() >= NODE_ID_LIMIT as usize {
            canonical_node_ids_exhausted();
        }
        self.nodes.reserve(rows.len());
        self.edges.reserve(rows.len());
        for (i, row) in rows.iter().enumerate() {
            let id = i as u32 + 1;
            let parent = if row.parent == crate::codegen_abi::SEED_IMAGE_NO_NODE {
                ROOT_NODE
            } else if (row.parent as usize) < i {
                row.parent + 1
            } else {
                broken_seed_image("a node precedes its parent")
            };
            // The image holds no GC heap pointer: a node's cell is image data.
            if !crate::value::addr_class::realm::is_image_object(row.cell as usize) {
                broken_seed_image("a node's cell is not an image object");
            }
            if row.len != self.nodes[parent as usize].len + 1 {
                broken_seed_image("a node is not one longer than its parent");
            }
            #[cfg(test)]
            let skip_edge = node_rows_sabotaged(NodeRowSabotage::BirthSkipsEdges);
            #[cfg(not(test))]
            let skip_edge = false;
            let next = if skip_edge {
                NO_NODE
            } else {
                let head = self.edges.head_mut((parent, row.edge_hash));
                std::mem::replace(head, id)
            };
            self.nodes.push(Node {
                addr: row.cell as usize,
                published: false,
                parent,
                edge_hash: row.edge_hash,
                next,
                len: row.len,
                // An image key is a heap-string pointer slot, as every image
                // list's (`link_image_list` links with `all_ptr`).
                all_ptr: true,
                backing_slots: 0,
                run: 0,
                image_plain: false,
            });
            self.shapes.push(NodeShapes::vacant());
        }
        let n = rows.len() as u64;
        self.minted += n;
        CANON_MINTED.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        CANON_LIVE.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        true
    }
}

/// SEEDLINK S2: one seed's list `cell` of `count` keys on its born node
/// (image ordinal `node`, [`birth_seed_nodes`]): the node is published on the
/// cell or, if a seed of the same key sequence published it already, that
/// list is returned. `plain`: the seed's keys are plain
/// (`perry_abi::SEED_KEYS_PLAIN`), a fact the published node keeps.
///
/// # Safety
/// The agent's trie was born from the program's seed image, `node` is an
/// ordinal in it, `cell` the seed's image list. GC is suppressed.
pub(crate) unsafe fn seed_image_node_keys(
    _proof: &SharedLayout,
    node: u32,
    cell: *mut ArrayHeader,
    count: u32,
    plain: bool,
) -> CanonicalKeys {
    debug_assert!(crate::gc::gc_is_suppressed());
    // The image holds no GC heap pointer: the list cell is image data.
    if !crate::value::addr_class::realm::is_image_object(cell as usize) {
        broken_seed_image("a seed list cell is not an image object");
    }
    with_table_or(CanonicalKeys::new(cell, count, NO_NODE), |t| {
        let id = node.wrapping_add(1);
        if node == crate::codegen_abi::SEED_IMAGE_NO_NODE || id as usize >= t.nodes.len() {
            broken_seed_image("a seed names a node past the image");
        }
        let found = &t.nodes[id as usize];
        if found.len != count {
            broken_seed_image("a seed's node is not as long as its list");
        }
        if found.published {
            let existing = weak_hit(found.addr, count, id);
            t.note_reached(id);
            return existing;
        }
        // The cell is image data: no backing was allocated for it.
        t.publish(id, cell as usize, true);
        t.nodes[id as usize].image_plain = plain;
        CanonicalKeys::new(cell, count, id)
    })
}

/// R-STATIC-BAND S3 (R-DESC-ROW): a band descriptor row's list on its band
/// node `id` (adopted with the band; its `addr` is a list of the same keys):
/// published with `cell` as [`link_image_list`] publishes a list it reaches,
/// or the list already published there. `None` (nothing changed) when the
/// node is not a list of `count` keys or `cell` is not an image list.
///
/// # Safety
/// `cell` is the descriptor's image key list; GC is suppressed.
pub(crate) unsafe fn band_desc_node_keys(
    id: u32,
    cell: *mut ArrayHeader,
    count: u32,
) -> Option<CanonicalKeys> {
    debug_assert!(crate::gc::gc_is_suppressed());
    if !crate::value::addr_class::realm::is_image_object(cell as usize) || (*cell).length != count {
        return None;
    }
    with_table_or(None, |t| {
        if id == ROOT_NODE || id as usize >= t.nodes.len() || t.nodes[id as usize].len != count {
            return None;
        }
        if t.nodes[id as usize].published {
            let existing = weak_hit(t.nodes[id as usize].addr, count, id);
            t.note_reached(id);
            return Some(existing);
        }
        // The cell is image data: no backing was allocated for it.
        t.publish(id, cell as usize, true);
        Some(CanonicalKeys::new(cell, count, id))
    })
}

/// Test-only breakages of the born node rows, each with a test that must
/// fail under it (the sabotage twins).
#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NodeRowSabotage {
    /// Birth appends the rows without entering their edges.
    BirthSkipsEdges,
}

#[cfg(test)]
crate::perry_thread_local! {
    static NODE_ROW_SABOTAGE: std::cell::Cell<Option<NodeRowSabotage>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn node_rows_sabotaged(which: NodeRowSabotage) -> bool {
    NODE_ROW_SABOTAGE.with(|s| s.get()) == Some(which)
}

#[cfg(test)]
pub(crate) fn with_node_row_sabotage<R>(which: NodeRowSabotage, f: impl FnOnce() -> R) -> R {
    NODE_ROW_SABOTAGE.with(|s| s.set(Some(which)));
    let out = f();
    NODE_ROW_SABOTAGE.with(|s| s.set(None));
    out
}

/// The nodes this agent's trie has minted (the seed image verifier checks
/// that the computed link of an imaged seed mints none).
pub(crate) fn trie_minted() -> u64 {
    with_table_or(0, |t| t.minted)
}
