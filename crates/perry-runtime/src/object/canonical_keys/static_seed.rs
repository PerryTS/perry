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
    let token = |key: &PerryLayoutKey| {
        u64::from(key.attrs)
            | if mapped {
                (u64::from(key.slot) + 1) << 8
            } else {
                0
            }
    };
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
                let existing = CanonicalKeys::new(node.addr as *mut ArrayHeader, count, parent);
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
        let entry = u64::from(key.attrs)
            | if mapped {
                (u64::from(key.slot) + 1) << 8
            } else {
                0
            };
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
                let entry = u64::from(key.attrs)
                    | if mapped {
                        (u64::from(key.slot) + 1) << 8
                    } else {
                        0
                    };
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
                let existing = CanonicalKeys::new(node.addr as *mut ArrayHeader, count, parent);
                t.note_reached(parent);
                return existing;
            }
            // The cell is image data: no backing was allocated for it.
            t.publish(parent, cell as usize, true);
            CanonicalKeys::new(cell, count, parent)
        },
    ))
}

/// R-SEED-IMAGE P3: the trie nodes of the program's seed image this birth has
/// linked so far, by image ordinal: the node id, with [`FRESH_IMAGE_NODE`]
/// when this link allocated it (a fresh node has only image children, so its
/// children need no probe). Birth-local: dropped when the seeds are in.
pub(crate) struct SeedImageLink<'a> {
    nodes: &'a [crate::codegen_abi::PerryTrieNodeImageV1],
    map: Vec<u32>,
}

const FRESH_IMAGE_NODE: u32 = 1 << 31;
const _: () = assert!(NODE_ID_LIMIT < FRESH_IMAGE_NODE);

impl<'a> SeedImageLink<'a> {
    pub(crate) fn new(nodes: &'a [crate::codegen_abi::PerryTrieNodeImageV1]) -> Self {
        Self {
            nodes,
            map: Vec::with_capacity(nodes.len()),
        }
    }
}

static SEED_IMAGE_VERIFY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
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

/// R-SEED-IMAGE P3: link one seed's list `cell` of `count` keys from the
/// program's seed image, as [`link_image_list`] links it from its keys:
/// first the image nodes this seed uses first (in image order, which is the
/// order the computed link creates them), then the list's node is published
/// on the cell or, if a list already holds the sequence, that list is
/// returned. A node under a pre-existing node (the root, or a list the
/// runtime linked) is probed first; a node under one this link allocated
/// cannot pre-exist. `plain`: the seed's keys are plain
/// (`perry_abi::SEED_KEYS_PLAIN`), a fact the published node keeps.
///
/// # Safety
/// `link.nodes` is the program's seed image, `node` an ordinal in it, `cell`
/// the seed's image list. GC is suppressed.
#[cold]
#[inline(never)]
pub(crate) unsafe fn link_seed_image_list(
    _proof: &SharedLayout,
    link: &mut SeedImageLink<'_>,
    node: u32,
    cell: *mut ArrayHeader,
    count: u32,
    plain: bool,
) -> CanonicalKeys {
    debug_assert!(crate::gc::gc_is_suppressed());
    if node as usize >= link.nodes.len() {
        broken_seed_image("a seed names a node past the image");
    }
    // The image holds no GC heap pointer: the list cell is image data.
    if !crate::value::addr_class::realm::is_image_object(cell as usize) {
        broken_seed_image("a seed list cell is not an image object");
    }
    with_table_or(CanonicalKeys::new(cell, count, NO_NODE), |t| {
        while link.map.len() <= node as usize {
            let image = &link.nodes[link.map.len()];
            let atom = &*(image.atom as *const crate::object::layout_desc::StaticAtom);
            if atom.kind != crate::codegen_abi::ATOM_KIND_STRING || atom.string.is_null() {
                broken_seed_image("a node's key is not a string atom");
            }
            if !crate::value::addr_class::realm::is_image_object(image.cell as usize) {
                broken_seed_image("a node's cell is not an image object");
            }
            let (parent, fresh) = if image.parent == crate::codegen_abi::SEED_IMAGE_NO_NODE {
                (ROOT_NODE, false)
            } else {
                match link.map.get(image.parent as usize) {
                    Some(&m) => (m & !FRESH_IMAGE_NODE, m & FRESH_IMAGE_NODE != 0),
                    None => broken_seed_image("a node precedes its parent"),
                }
            };
            let parent_len = t.nodes[parent as usize].len;
            // A key without attributes: its edge hash is its atom's hash
            // (`edge_hash_with_entry(hash, 0)`).
            let hash = atom.hash;
            if !fresh {
                if let Some(id) =
                    probe_node(t, parent, parent_len, Appended::Key(atom.string), 0, hash)
                {
                    link.map.push(id);
                    continue;
                }
            }
            let id = t.alloc_node(image.cell as usize, parent, hash, parent_len + 1, true, false);
            link.map.push(id | FRESH_IMAGE_NODE);
        }
        let id = link.map[node as usize] & !FRESH_IMAGE_NODE;
        let found = &t.nodes[id as usize];
        if found.len != count {
            broken_seed_image("a seed's node is not as long as its list");
        }
        if found.published {
            let existing = CanonicalKeys::new(found.addr as *mut ArrayHeader, count, id);
            t.note_reached(id);
            return existing;
        }
        // The cell is image data: no backing was allocated for it.
        t.publish(id, cell as usize, true);
        t.nodes[id as usize].image_plain = plain;
        CanonicalKeys::new(cell, count, id)
    })
}

/// The nodes this agent's trie has minted (the seed image verifier checks
/// that the computed link of an imaged seed mints none).
pub(crate) fn trie_minted() -> u64 {
    with_table_or(0, |t| t.minted)
}
