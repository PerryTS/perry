//! ChainDesc (DYNP-READ item 4, design /root/DYNP/chain1/DESIGN-CHAIN.md §2-§3).
//!
//! One `ChainNode` per marked prototype OBJECT, reached from the cold extension
//! of its meta record. Each node owns one immutable `ChainDesc`: the COMPLETE
//! key -> nearest-holder map of the node and its ancestors, up to the null
//! prototype or the first `boundary` node (Proxy, exotic, unsealed builtin),
//! whose misses prove nothing. A read of an absent or inherited key does one
//! exact lookup here instead of walking the chain.
//!
//! Built eagerly at establishment and on every structural mutation (rebuild of
//! the node, then its subtree in pre-order, ancestor before descendant). A
//! read never writes a desc. No epochs, no validity flags, no caches: the desc
//! is a structural fact of the prototype graph. Keys are compared by full key
//! bits; the hash only places an entry. Values are never copied: an entry
//! names the holder node and a location.
//!
//! This file is the object-model-free core (structures, build, lookup, tree
//! links, pre-order rebuild, freeing); the glue that lists a prototype's own
//! keys and the read-path swap live beside the object code.

use std::alloc::{alloc_zeroed, dealloc, Layout};
use std::ptr;

/// What a desc entry says about the holder's own key.
pub(crate) mod act {
    /// Data in an inline list slot: `loc` = list position.
    pub(crate) const DATA_INLINE: u8 = 1;
    /// Data in a lane slot of the given representation (I32/F64/Any): `loc` = list position.
    // entry kind of the chain layout; the builder emits only DATA_INLINE and ACCESSOR
    #[allow(dead_code)]
    pub(crate) const DATA_LANE_I32: u8 = 2;
    // entry kind of the chain layout; the builder emits only DATA_INLINE and ACCESSOR
    #[allow(dead_code)]
    pub(crate) const DATA_LANE_F64: u8 = 3;
    // entry kind of the chain layout; the builder emits only DATA_INLINE and ACCESSOR
    #[allow(dead_code)]
    pub(crate) const DATA_LANE_ANY: u8 = 4;
    /// Data in an overflow entry: `loc` = entry number.
    // entry kind of the chain layout; the builder emits only DATA_INLINE and ACCESSOR
    #[allow(dead_code)]
    pub(crate) const DATA_OVF: u8 = 5;
    /// Accessor pair: the getter runs with the ORIGINAL receiver.
    pub(crate) const ACCESSOR: u8 = 6;
    /// A non-atom text key: a hash match is resolved by the exact byte
    /// compare on the cold path; never a hit by hash alone.
    pub(crate) const TEXT: u8 = 7;
}

/// What a `[[Set]]` of the key on a receiver that does not own it does at
/// the holder (OrdinarySet steps 2-3), read from the holder's own key entry
/// at build. Zero is the conservative answer: the hop walk decides.
pub(crate) mod store {
    /// The hop walk from the holder answers (a private entry, a holder whose
    /// attributes do not live in its keys, an empty bucket).
    pub(crate) const WALK: u8 = 0;
    /// Plain writable data: the store adds an own data property to the
    /// receiver (a shadowing add), unless the holder's slot is a hole.
    pub(crate) const ADD: u8 = 1;
    /// Non-writable data: `[[Set]]` returns false.
    pub(crate) const REJECT: u8 = 2;
    /// An accessor: the pair in the holder's slot names the setter.
    pub(crate) const PAIR: u8 = 3;
}

/// Overflow-location bit in `ChainEntry::loc`.
#[allow(dead_code)] // overflow-location bit of ChainEntry::loc; no builder sets it
pub(crate) const LOC_OVF: u32 = 1 << 31;
/// The empty bucket's key word: no property key has all-zero bits.
pub(crate) const EMPTY_KEY: u64 = 0;
/// A probe chain longer than this makes the build take the next table size.
/// Derived from the complete key set at build time, never from reads.
pub(crate) const MAX_PROBE: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChainEntry {
    pub(crate) key_bits: u64,
    pub(crate) holder: *mut ChainNode,
    pub(crate) loc: u32,
    pub(crate) hash32: u32,
    /// Bit 31 clear names inline data. With it set, DATA_INLINE names a
    /// spill slot and ACCESSOR names an inline pair slot. All ones always
    /// means resolve through the record at `loc`, including spilled pairs.
    pub(crate) load: u32,
    pub(crate) act: u8,
    /// The holder's key is an enumerable string key (for-in visible), read
    /// from the holder's own attributes at build.
    pub(crate) enumerable: bool,
    /// The store answer at the holder ([`store`]), in the entry's padding.
    pub(crate) store: u8,
}

// The store byte lives in the padding: an entry stays 32 bytes.
const _: () = assert!(std::mem::size_of::<ChainEntry>() == 32);

/// Immutable once published. `entries[mask + 1]` trail the header.
#[repr(C)]
pub(crate) struct ChainDesc {
    pub(crate) mask: u32,
    pub(crate) count: u32,
    /// Enumerable string keys on every level of this map (this node and its
    /// ancestors up to `boundary`), shadowed ones included; 0 with a null
    /// `boundary` proves a for-in past the receiver emits nothing. Computed
    /// at build from the holders' own attributes, never by a read.
    pub(crate) enum_count: u32,
    /// `[[Set]]` of any key but `__proto__` on a receiver that does not own
    /// it adds an own data property on this chain: the map is complete up to
    /// the null prototype (`boundary` null), every own entry of this node
    /// (the `__proto__` key aside) is plain writable data of a holder that is
    /// not frozen ([`store::ADD`]), and so is every entry of the parent's map
    /// (its `store_clear`). An ADD entry whose slot is a hole walks on to
    /// holders that are ADD too or absent, so that walk also adds. Computed
    /// at build beside `enum_count`, never by a read; every mutation of a
    /// node on the chain rebuilds it (pre-order) before control returns.
    pub(crate) store_clear: bool,
    /// First node (this one or an ancestor) whose misses prove nothing; null
    /// when the map is complete up to the null prototype.
    pub(crate) boundary: *mut ChainNode,
    /// The node this desc belongs to. The prototype's owned-state slot names
    /// the desc (one level less on every read); node users go through here.
    pub(crate) node: *mut ChainNode,
    entries: [ChainEntry; 0],
}

/// One per marked prototype object; malloc'd, stable address.
#[repr(C)]
pub(crate) struct ChainNode {
    /// The prototype's object bits. Rewritten by the GC rewrite passes like
    /// the shape identity words; not a root (the object owns the node).
    pub(crate) obj: u64,
    pub(crate) desc: *const ChainDesc,
    pub(crate) parent: *mut ChainNode,
    pub(crate) first_child: *mut ChainNode,
    pub(crate) next_sibling: *mut ChainNode,
    pub(crate) prev_sibling: *mut ChainNode,
    /// The node itself is a boundary (Proxy, exotic read receiver, deferred
    /// namespace, typed-array prototype, unsealed builtin, native alias).
    pub(crate) exotic: bool,
    /// The [[Prototype]] link of this object leads to something that is not
    /// a node (unknown link): treated as a boundary just past this node.
    pub(crate) open_above: bool,
    /// The agent's list of all nodes (GC rewrite of `obj`, dead-owner prune).
    pub(crate) all_next: *mut ChainNode,
    pub(crate) all_prev: *mut ChainNode,
    /// Open above because its [[Prototype]] is an object with no node yet:
    /// on the glue's waiting list (in it exactly while this is set), so that
    /// object's establishment adopts it.
    pub(crate) waiting: bool,
    pub(crate) wait_next: *mut ChainNode,
    pub(crate) wait_prev: *mut ChainNode,
    /// The build-time chain image this node's current desc was copied from
    /// ([`ChainImage`]), or null when `build` made it. Set and cleared at
    /// every (re)build: a node is image-born only while its own layout word
    /// is the image's declared one and its parent is image-born from the
    /// image's parent (the pristine rule), so any structural write on the
    /// node or an ancestor (which rebuilds the subtree) clears it.
    pub(crate) image: *const ChainImage,
    /// The chain image row of the layout this node's object was born on
    /// (`PerryLayoutDesc::chain_image`, handed over at its birth's
    /// establishment), or null. Fixed for the node's life; the pristine rule
    /// decides at each (re)build whether the desc is a copy of it.
    pub(crate) born_image: *const ChainImage,
}

/// One own key of a node, listed by the object-model glue.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OwnKey {
    pub(crate) key_bits: u64,
    pub(crate) hash: u64,
    pub(crate) loc: u32,
    /// Encoded as in [`ChainEntry::load`].
    pub(crate) load: u32,
    pub(crate) act: u8,
    /// An enumerable string key (for-in visible).
    pub(crate) enumerable: bool,
    /// The store answer at this holder ([`store`]).
    pub(crate) store: u8,
}

/// The answer of one lookup. A hit names the entry in the desc itself: the
/// desc is immutable while published and freed only after its slot names
/// another, and a read runs no user code between the lookup and its use.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Found {
    /// Nearest holder of the key.
    Hit(*const ChainEntry),
    /// A TEXT entry with the same hash: the exact compare decides (cold).
    #[allow(dead_code)] // callers match on the variant alone; the entry pointer is never read
    Text(*const ChainEntry),
    /// Not on the chain below `boundary`; null boundary = proven absent.
    Miss(*mut ChainNode),
}

fn desc_layout(buckets: usize) -> Layout {
    let size = std::mem::size_of::<ChainDesc>() + buckets * std::mem::size_of::<ChainEntry>();
    Layout::from_size_align(size, std::mem::align_of::<ChainDesc>().max(8))
        .expect("chain desc layout")
}

impl ChainDesc {
    #[inline(always)]
    pub(crate) unsafe fn entries(d: *const ChainDesc) -> *const ChainEntry {
        ptr::addr_of!((*d).entries) as *const ChainEntry
    }

    /// Bytes this desc occupies (fan-out report).
    pub(crate) unsafe fn bytes(d: *const ChainDesc) -> usize {
        if d.is_null() {
            0
        } else {
            desc_layout((*d).mask as usize + 1).size()
        }
    }

    /// The read leaf: one exact lookup. Typically one probe: the first
    /// bucket is answered inline, a longer probe continues in `lookup_rest`.
    #[inline(always)]
    pub(crate) unsafe fn lookup(d: *const ChainDesc, key_bits: u64, hash: u64) -> Found {
        match Self::lookup_first(d, key_bits, hash) {
            Some(f) => f,
            None => Self::lookup_rest(d, key_bits, hash),
        }
    }

    /// The first bucket's answer: the key, or empty. None = the probe goes
    /// on (`lookup_rest`). Out-of-line callers of the rest keep the leaf
    /// that inlines this free of saved registers.
    #[inline(always)]
    pub(crate) unsafe fn lookup_first(
        d: *const ChainDesc,
        key_bits: u64,
        hash: u64,
    ) -> Option<Found> {
        let e = Self::entries(d).add(hash as usize & (*d).mask as usize);
        // A site key is an atom, a TEXT entry's key is not: equal bits
        // are a hit (a TEXT entry so named walks, which is exact).
        if (*e).key_bits == key_bits {
            return Some(if (*e).act != act::TEXT {
                Found::Hit(e)
            } else {
                Found::Text(e)
            });
        }
        if (*e).key_bits == EMPTY_KEY {
            return Some(Found::Miss((*d).boundary));
        }
        None
    }

    /// The probe past the first bucket, whose key is neither `key_bits` nor
    /// empty: its TEXT test, then the next buckets in order, as in `lookup`.
    #[cold]
    #[inline(never)]
    pub(crate) unsafe fn lookup_rest(d: *const ChainDesc, key_bits: u64, hash: u64) -> Found {
        let mask = (*d).mask as usize;
        let es = Self::entries(d);
        let mut b = hash as usize & mask;
        loop {
            let e = es.add(b);
            if (*e).act == act::TEXT && (*e).hash32 == hash as u32 {
                return Found::Text(e);
            }
            b = (b + 1) & mask;
            let e = es.add(b);
            if (*e).key_bits == key_bits {
                return if (*e).act != act::TEXT {
                    Found::Hit(e)
                } else {
                    Found::Text(e)
                };
            }
            if (*e).key_bits == EMPTY_KEY {
                return Found::Miss((*d).boundary);
            }
        }
    }

    unsafe fn free(d: *const ChainDesc) {
        if !d.is_null() {
            dealloc(d as *mut u8, desc_layout((*d).mask as usize + 1));
        }
    }
}

/// Place `e` in a table of `mask + 1` buckets unless its key is there.
/// Returns the probe length, or None if the key was already present.
unsafe fn place(es: *mut ChainEntry, mask: usize, e: ChainEntry) -> Option<u32> {
    let mut b = e.hash32 as usize & mask;
    let mut n = 1;
    loop {
        let slot = &mut *es.add(b);
        if slot.key_bits == EMPTY_KEY {
            *slot = e;
            return Some(n);
        }
        if slot.key_bits == e.key_bits {
            return None;
        }
        b = (b + 1) & mask;
        n += 1;
    }
}

/// Build the desc of `node` from its parent's desc and its own keys.
/// Own keys win; a key present in the parent's desc and not owned keeps the
/// parent's holder. A hole in the own list is not passed in (absence at N).
pub(crate) unsafe fn build(node: *mut ChainNode, own: &[OwnKey]) -> *const ChainDesc {
    let parent = (*node).parent;
    let pd = if parent.is_null() {
        ptr::null()
    } else {
        (*parent).desc
    };
    let boundary = if (*node).exotic {
        node
    } else if (*node).open_above {
        // Misses past this node prove nothing; own keys still answer.
        node
    } else if pd.is_null() {
        ptr::null_mut()
    } else {
        (*pd).boundary
    };
    let inherited: &[ChainEntry] = if pd.is_null() || (*node).exotic {
        &[]
    } else {
        std::slice::from_raw_parts(ChainDesc::entries(pd), (*pd).mask as usize + 1)
    };
    // An exotic node's own keys do not answer either: its [[Get]] is not an
    // ordinary own lookup. Its desc is empty with itself as boundary.
    let own: &[OwnKey] = if (*node).exotic { &[] } else { own };
    let upper = own.len()
        + if pd.is_null() {
            0
        } else {
            (*pd).count as usize
        };
    let mut buckets = (upper * 2).next_power_of_two().max(4);
    // Equal full hashes cannot be separated by size: past this cap a longer
    // chain is accepted (still exact, the key bits decide).
    let grow_cap = (upper * 16).next_power_of_two().max(64);
    'size: loop {
        let layout = desc_layout(buckets);
        let d = alloc_zeroed(layout) as *mut ChainDesc;
        assert!(!d.is_null(), "chain desc allocation");
        (*d).mask = (buckets - 1) as u32;
        (*d).boundary = boundary;
        (*d).node = node;
        let es = ChainDesc::entries(d) as *mut ChainEntry;
        let mask = buckets - 1;
        let mut count = 0u32;
        let mut ok = true;
        let entries = own
            .iter()
            .map(|k| ChainEntry {
                key_bits: k.key_bits,
                holder: node,
                loc: k.loc,
                hash32: k.hash as u32,
                load: k.load,
                act: k.act,
                enumerable: k.enumerable,
                store: k.store,
            })
            .chain(
                inherited
                    .iter()
                    .copied()
                    .filter(|e| e.key_bits != EMPTY_KEY),
            );
        for e in entries {
            debug_assert!(e.key_bits != EMPTY_KEY);
            match place(es, mask, e) {
                Some(n) if n > MAX_PROBE && buckets < grow_cap => {
                    ok = false;
                    break;
                }
                Some(_) => count += 1,
                None => {}
            }
        }
        if !ok {
            dealloc(d as *mut u8, layout);
            buckets *= 2;
            continue 'size;
        }
        (*d).count = count;
        (*d).enum_count = own.iter().filter(|k| k.enumerable).count() as u32
            + if pd.is_null() || (*node).exotic {
                0
            } else {
                (*pd).enum_count
            };
        (*d).store_clear = boundary.is_null()
            && (pd.is_null() || (*pd).store_clear)
            && own
                .iter()
                .all(|k| k.store == store::ADD || own_key_is_proto(k));
        return d;
    }
}

/// Is `k` the `__proto__` string key (the Annex-B accessor of
/// `%Object.prototype%`, which every `store_clear` user excludes before
/// asking)? Exact: the hash selects, the bytes decide.
unsafe fn own_key_is_proto(k: &OwnKey) -> bool {
    if k.hash != crate::object::layout_probe::PROTO_KEY_HASH
        || k.key_bits & crate::value::TAG_MASK != crate::value::STRING_TAG
    {
        return false;
    }
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    crate::string::js_string_key_bytes(crate::value::JSValue::from_bits(k.key_bits), &mut scratch)
        .is_some_and(|b| b == b"__proto__")
}

pub(crate) unsafe fn new_node(obj: u64, exotic: bool) -> *mut ChainNode {
    Box::into_raw(Box::new(ChainNode {
        obj,
        desc: ptr::null(),
        parent: ptr::null_mut(),
        first_child: ptr::null_mut(),
        next_sibling: ptr::null_mut(),
        prev_sibling: ptr::null_mut(),
        exotic,
        open_above: false,
        all_next: ptr::null_mut(),
        all_prev: ptr::null_mut(),
        waiting: false,
        wait_next: ptr::null_mut(),
        wait_prev: ptr::null_mut(),
        image: ptr::null(),
        born_image: ptr::null(),
    }))
}

/// Link `node` (currently unlinked) under `parent` (null = null prototype).
pub(crate) unsafe fn link(node: *mut ChainNode, parent: *mut ChainNode) {
    debug_assert!((*node).parent.is_null() && (*node).prev_sibling.is_null());
    (*node).parent = parent;
    if parent.is_null() {
        return;
    }
    let first = (*parent).first_child;
    (*node).next_sibling = first;
    (*node).prev_sibling = ptr::null_mut();
    if !first.is_null() {
        (*first).prev_sibling = node;
    }
    (*parent).first_child = node;
}

pub(crate) unsafe fn unlink(node: *mut ChainNode) {
    let parent = (*node).parent;
    let prev = (*node).prev_sibling;
    let next = (*node).next_sibling;
    if !prev.is_null() {
        (*prev).next_sibling = next;
    } else if !parent.is_null() {
        (*parent).first_child = next;
    }
    if !next.is_null() {
        (*next).prev_sibling = prev;
    }
    (*node).parent = ptr::null_mut();
    (*node).prev_sibling = ptr::null_mut();
    (*node).next_sibling = ptr::null_mut();
}

/// Pre-order successor of `n` within the subtree rooted at `root`, no stack.
unsafe fn next_pre_order(n: *mut ChainNode, root: *mut ChainNode) -> *mut ChainNode {
    if !(*n).first_child.is_null() {
        return (*n).first_child;
    }
    let mut cur = n;
    while cur != root {
        if !(*cur).next_sibling.is_null() {
            return (*cur).next_sibling;
        }
        cur = (*cur).parent;
    }
    ptr::null_mut()
}

/// Rebuild `root` and its whole subtree, ancestor before descendant; each
/// node's old desc is freed at its swap. `own_keys` lists a node's own keys
/// (object-model glue). Returns (nodes rebuilt, desc bytes published).
#[cfg(test)]
pub(crate) unsafe fn rebuild_subtree(
    root: *mut ChainNode,
    own_keys: impl FnMut(*mut ChainNode, &mut Vec<OwnKey>),
) -> (usize, usize) {
    rebuild_subtree_imaging(root, |_| ptr::null(), own_keys, |_, _| {})
}

/// [`rebuild_subtree`], handing each node's fresh desc to `publish` before
/// the old one is freed (the glue rewrites the word that names it), where
/// `image` may answer a node's fresh desc as a copy of its build-time chain
/// image ([`from_image`]); null makes it the ordinary way (`own_keys` +
/// [`build`]). Ancestor before descendant, so a node's image test sees its
/// parent's fresh desc and image.
pub(crate) unsafe fn rebuild_subtree_imaging(
    root: *mut ChainNode,
    mut image: impl FnMut(*mut ChainNode) -> *const ChainDesc,
    mut own_keys: impl FnMut(*mut ChainNode, &mut Vec<OwnKey>),
    mut publish: impl FnMut(*mut ChainNode, *const ChainDesc),
) -> (usize, usize) {
    let mut keys = Vec::new();
    let mut n = root;
    let mut nodes = 0;
    let mut bytes = 0;
    while !n.is_null() {
        let mut fresh = image(n);
        if fresh.is_null() {
            keys.clear();
            own_keys(n, &mut keys);
            fresh = build(n, &keys);
        }
        let old = (*n).desc;
        (*n).desc = fresh;
        publish(n, fresh);
        ChainDesc::free(old);
        nodes += 1;
        bytes += ChainDesc::bytes(fresh);
        n = next_pre_order(n, root);
    }
    (nodes, bytes)
}

/// The own-entry marker of [`ImageEntry::from`].
pub(crate) const IMAGE_OWN: u16 = u16::MAX;

/// A build-time chain image (CHAINIMG, design /root/FHTUI/chainimg1/DESIGN.md
/// §3 C2): the desc `build` makes for a node born on one declared builtin
/// prototype layout whose chain is pristine, as data. Generated from `build`
/// itself (`chain_image_tests::generate`, file
/// `runtime_layouts/builtin_chain_image.rs`) and read-only. It holds no
/// pointer of any kind but the static `parent` image: an own entry's key
/// word comes from the node's own key list at copy time and its holder is
/// the node; an inherited entry is the parent desc's entry, copied whole.
#[derive(Debug)]
pub(crate) struct ChainImage {
    /// The declared layout word (`runtime_layout!` `WORD`) of the node.
    pub(crate) word: u32,
    /// The image the parent node's desc must be a copy of; None = the
    /// node's [[Prototype]] is null.
    pub(crate) parent: Option<&'static ChainImage>,
    /// The node's own key count (its layout's key count).
    pub(crate) own: u32,
    pub(crate) mask: u32,
    pub(crate) count: u32,
    pub(crate) enum_count: u32,
    pub(crate) store_clear: bool,
    /// The occupied buckets, ascending.
    pub(crate) entries: &'static [ImageEntry],
}

/// One occupied bucket of a [`ChainImage`]. No pointer: by construction no
/// image cell can name a GC object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImageEntry {
    pub(crate) bucket: u16,
    /// [`IMAGE_OWN`]: the node's own key at list position `loc`; else the
    /// bucket of the parent desc whose entry this is (the other fields 0).
    pub(crate) from: u16,
    pub(crate) loc: u32,
    pub(crate) load: u32,
    pub(crate) hash32: u32,
    pub(crate) act: u8,
    pub(crate) enumerable: bool,
    pub(crate) store: u8,
}

/// The desc of `node` copied from `img`: `own_list` is the node's own key
/// list (its record's keys, `img.own` of them) and `parent` its parent's
/// desc, itself a copy of `img.parent` (the caller proved both: the pristine
/// rule). Complete to the null prototype (boundary null). The result is an
/// ordinary desc, freed like any other.
pub(crate) unsafe fn from_image(
    node: *mut ChainNode,
    img: &ChainImage,
    own_list: *const u64,
    parent: *const ChainDesc,
) -> *const ChainDesc {
    let buckets = img.mask as usize + 1;
    let layout = desc_layout(buckets);
    let d = alloc_zeroed(layout) as *mut ChainDesc;
    assert!(!d.is_null(), "chain desc allocation");
    (*d).mask = img.mask;
    (*d).count = img.count;
    (*d).enum_count = img.enum_count;
    (*d).store_clear = img.store_clear;
    (*d).boundary = ptr::null_mut();
    (*d).node = node;
    let es = ChainDesc::entries(d) as *mut ChainEntry;
    let pes = if parent.is_null() {
        ptr::null()
    } else {
        ChainDesc::entries(parent)
    };
    for e in img.entries {
        let entry = if e.from == IMAGE_OWN {
            ChainEntry {
                key_bits: *own_list.add(e.loc as usize),
                holder: node,
                loc: e.loc,
                hash32: e.hash32,
                load: e.load,
                act: e.act,
                enumerable: e.enumerable,
                store: e.store,
            }
        } else {
            *pes.add(e.from as usize)
        };
        // GC_STORE_AUDIT(INIT): `d` is this call's unpublished `alloc_zeroed`
        // desc, malloc memory the collector never scans.
        es.add(e.bucket as usize).write(entry);
    }
    d
}

/// The first difference between two descs of the same node, field by field
/// (header, then every bucket), or None when they are identical: the D1
/// check of an image copy against `build`.
#[cfg(any(test, perry_diagnostics))]
pub(crate) unsafe fn desc_difference(a: *const ChainDesc, b: *const ChainDesc) -> Option<String> {
    let head = |d: *const ChainDesc| {
        (
            (*d).mask,
            (*d).count,
            (*d).enum_count,
            (*d).store_clear,
            (*d).boundary as usize,
            (*d).node as usize,
        )
    };
    if head(a) != head(b) {
        return Some(format!(
            "header (mask, count, enum_count, store_clear, boundary, node) {:?} != {:?}",
            head(a),
            head(b)
        ));
    }
    let (ea, eb) = (ChainDesc::entries(a), ChainDesc::entries(b));
    for i in 0..=(*a).mask as usize {
        let f = |e: *const ChainEntry| {
            (
                (*e).key_bits,
                (*e).holder as usize,
                (*e).loc,
                (*e).hash32,
                (*e).load,
                (*e).act,
                (*e).enumerable,
                (*e).store,
            )
        };
        if f(ea.add(i)) != f(eb.add(i)) {
            return Some(format!(
                "bucket {i}: {:?} != {:?}",
                f(ea.add(i)),
                f(eb.add(i))
            ));
        }
    }
    None
}

/// Free a desc that was never published (the D1 check's scratch build).
#[cfg(any(test, perry_diagnostics))]
pub(crate) unsafe fn free_unpublished(d: *const ChainDesc) {
    ChainDesc::free(d);
}

/// A prototype died: free its node and desc. Its descendants are dead too
/// (they reach it); the GC prune frees each, in any order, so the links of
/// a dying node are cleared without touching freed neighbours' descs.
pub(crate) unsafe fn free_node(node: *mut ChainNode) {
    unlink(node);
    let mut c = (*node).first_child;
    while !c.is_null() {
        let next = (*c).next_sibling;
        (*c).parent = ptr::null_mut();
        (*c).prev_sibling = ptr::null_mut();
        (*c).next_sibling = ptr::null_mut();
        c = next;
    }
    ChainDesc::free((*node).desc);
    drop(Box::from_raw(node));
}

#[cfg(test)]
#[path = "chain_desc_tests.rs"]
mod tests;
