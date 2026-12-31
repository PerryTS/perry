//! ChainDesc glue (design /root/DYNP/chain1/DESIGN-CHAIN.md §2-§5): the node of
//! a marked prototype (created by the transition that makes it a prototype;
//! its meta record's owned-state bag names the node's desc), the own-key lister the pre-order rebuild uses, the publication hooks
//! and the read leaf that replaces the hop walk.
//!
//! A node's own keys are listed from its layout record's key list with the
//! same probe the hop walk used (`list_position`), so a desc entry names the
//! holder and the slot the walk would have read. A node whose own keys are not
//! exactly its list (an overflow table, a TEXT key, a record not derived
//! yet, a declined probe word, a deferred namespace, an exotic read receiver,
//! an unlisted builtin kind) is a boundary: a miss at or past it runs the
//! complete walk from it, which is the existing exact path.
use super::*;
pub(super) use crate::object::chain_desc::ChainNode;
use crate::object::chain_desc::{self as cd, ChainDesc, Found, OwnKey, act};

const SLOT: u32 = crate::object::owned_state_bag::CHAIN_NODE;
const PTR_TAG: u64 = 0x7FFD_0000_0000_0000;
/// The owned-state slot word of a prototype: its desc's address in the
/// internal band.
const NODE_TAG: u64 = crate::value::INTERNAL_WORD_TAG;

crate::perry_thread_local! {
    static ALL: std::cell::Cell<*mut ChainNode> = const { std::cell::Cell::new(std::ptr::null_mut()) };
    /// The nodes whose [[Prototype]] is an object without a node yet
    /// (`ChainNode::waiting`); intrusive through `wait_next`/`wait_prev`.
    static WAIT: std::cell::Cell<*mut ChainNode> = const { std::cell::Cell::new(std::ptr::null_mut()) };
}

/// Put `n` on the waiting list or take it off.
unsafe fn set_waiting(n: *mut ChainNode, on: bool) {
    if (*n).waiting == on {
        return;
    }
    (*n).waiting = on;
    if on {
        let head = WAIT.with(|w| w.get());
        (*n).wait_prev = std::ptr::null_mut();
        (*n).wait_next = head;
        if !head.is_null() {
            (*head).wait_prev = n;
        }
        WAIT.with(|w| w.set(n));
    } else {
        let (p, q) = ((*n).wait_prev, (*n).wait_next);
        if p.is_null() {
            WAIT.with(|w| w.set(q));
        } else {
            (*p).wait_next = q;
        }
        if !q.is_null() {
            (*q).wait_prev = p;
        }
        (*n).wait_prev = std::ptr::null_mut();
        (*n).wait_next = std::ptr::null_mut();
    }
}

#[inline(always)]
pub(crate) unsafe fn obj_of(n: *const ChainNode) -> *const ObjectHeader {
    ((*n).obj & POINTER_MASK) as *const ObjectHeader
}

/// The owned-state slot of `obj` that names its desc, or null (no meta, or
/// a bag that does not reach the slot). `obj` is a `GC_TYPE_OBJECT`.
#[inline(always)]
unsafe fn slot_of(obj: *const ObjectHeader) -> *mut u64 {
    // A1_UNPROVEN: record-first, as `link_of` reads a prototype's meta.
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if meta.is_null() {
        return std::ptr::null_mut();
    }
    let bag = (*meta).owned_state as usize as *mut crate::array::ArrayHeader;
    if bag.is_null() || (*bag).length <= SLOT {
        return std::ptr::null_mut();
    }
    // A bag is exact (`owned_state_bag::ELEMENTS_WORDS`): the slot sits at a
    // fixed offset, so its load does not wait for the bag's header words.
    crate::object::owned_state_bag::slot_word(bag, SLOT)
}

/// The desc of `obj`'s node, or null (not a marked prototype, or no node).
/// The read leaves start here: the slot names the desc, not the node.
#[inline(always)]
pub(crate) unsafe fn desc_of(obj: *const ObjectHeader) -> *const ChainDesc {
    // Exotic holders are boundaries: a link may name any heap kind (an
    // Array.prototype array, a Map, a DataView), and only an object has a
    // meta word, so only an object has a node. This is the holder's own type
    // dispatch, the same header byte the walk's kind split reads; a
    // non-object returns no node and the complete walk answers from it.
    if crate::object::header::object_type(obj as *mut ObjectHeader) != crate::gc::GC_TYPE_OBJECT {
        return std::ptr::null();
    }
    let sp = slot_of(obj);
    if sp.is_null() {
        return std::ptr::null();
    }
    // The bag is the meta's own runtime array (`owned_state_bag`), dense and
    // never seen by the program, and the length check above bounds the slot:
    // its element word is the desc, read as `accessor_pair` reads its own
    // array. The generic element entry would re-classify a raw pointer on
    // every absent read.
    // The slot word is the desc's address in the runtime-internal band
    // (`NODE_TAG | addr`, written only at a publication: `publish`) or the
    // bag's fill word. The band is never a JS value and never
    // pointer-bearing, so the GC's layout trace (the bag is a POINTER_FREE
    // array) reads no pointer.
    let bits = *sp;
    if bits >> 48 != NODE_TAG >> 48 {
        return std::ptr::null();
    }
    (bits & POINTER_MASK) as *const ChainDesc
}

/// The node of `obj`, or null (not a marked prototype, or no node).
#[inline(always)]
pub(crate) unsafe fn node_of(obj: *const ObjectHeader) -> *mut ChainNode {
    let d = desc_of(obj);
    if d.is_null() {
        std::ptr::null_mut()
    } else {
        (*d).node
    }
}

/// A publication: `d` is `n`'s fresh desc; its object's slot names it from
/// now on (before the old desc is freed). Eager, at the mutation; reads
/// never write it.
unsafe fn publish(n: *mut ChainNode, d: *const ChainDesc) {
    let sp = slot_of(obj_of(n));
    if !sp.is_null() {
        // GC_STORE_AUDIT(POINTER_FREE): an internal-band word in the
        // POINTER_FREE owned-state bag, never a heap reference.
        *sp = NODE_TAG | d as u64;
    }
}

/// Establishment: `obj` just became a prototype (the IS_PROTOTYPE 0 -> 1
/// transition, at the place that performs it; a repeat mark runs no chain
/// code). Gives it a node, links it under its prototype's node and builds
/// its desc (ancestors are marked first by the link funnel, so they already
/// have nodes). An object whose establishment found no slot stays a
/// boundary: a later mark does not retry it (exact; the reads walk).
pub(crate) unsafe fn establish(obj: usize) {
    establish_with(obj, std::ptr::null());
}

/// [`establish`] for a prototype born on layout `desc`
/// (`layout_desc::alloc_layout_prototype`; a filled layout's after its last
/// fill): its node takes the chain image row the layout carries
/// (`PerryLayoutDesc::chain_image`). The row is reached through the born
/// layout only, so a program links the rows of the layouts it births.
pub(crate) unsafe fn establish_born(
    obj: usize,
    desc: *const crate::object::layout_desc::PerryLayoutDesc,
) {
    establish_with(obj, (*desc).chain_image.cast::<cd::ChainImage>());
}

unsafe fn establish_with(obj: usize, born_image: *const cd::ChainImage) {
    let o = obj as *const ObjectHeader;
    // A marked exotic holder (an Array subclass prototype chain reaches
    // Array.prototype, an array) gets no node: it stays a boundary.
    if obj == 0
        || crate::object::header::object_type(obj as *mut ObjectHeader) != crate::gc::GC_TYPE_OBJECT
        || !desc_of(o).is_null()
    {
        return;
    }
    let _no_gc = crate::gc::GcSuppressScope::new();
    realm_default_first(o);
    // The bag's own store sizes it; the slot word takes the desc's tagged
    // address at the node's first publication (the rebuild below).
    crate::object::owned_state_bag::store(obj, SLOT, 0.0);
    if slot_of(o).is_null() {
        // No bag reaches the slot on this holder: no node (reads walk).
        return;
    }
    let n = cd::new_node(PTR_TAG | obj as u64, false);
    (*n).born_image = born_image;
    let head = ALL.with(|a| a.get());
    (*n).all_next = head;
    if !head.is_null() {
        (*head).all_prev = n;
    }
    ALL.with(|a| a.set(n));
    relink(n);
    // Adoption: a prototype marked before this one (an intrinsic sealed
    // before its own [[Prototype]] was marked) waits open above it; link it
    // here (its parent is `n`, whose slot names no desc until the rebuild
    // publishes one), then one pre-order rebuild covers this node and the
    // adopted.
    let mut m = WAIT.with(|w| w.get());
    while !m.is_null() {
        let next = (*m).wait_next;
        if m != n && matches!(link(m), Next::Object(p) if p == o) {
            relink_to(m, o, n);
        }
        m = next;
    }
    rebuild(n);
}

/// A node whose [[Prototype]] link is the realm default links under the node
/// of the complete, sealed `%Object.prototype%`: build it first (its seal
/// marks it, and that mark establishes its node, complete up to its null
/// link), so the new node's desc is complete too (boundary null) and a miss
/// below it proves absence. Once per agent, at a 0 -> 1 prototype mark; no
/// read or store asks it. Marks made by the build itself find the build in
/// progress (`ensure_object_intrinsics` answers null) and link as before.
/// The caller suppresses collection, so the build moves nothing it holds.
unsafe fn realm_default_first(o: *const ObjectHeader) {
    if crate::object::OBJECT_INTRINSIC_PTR.load(std::sync::atomic::Ordering::Acquire) != 0 {
        return;
    }
    let r = record_of(
        super::super::ordinary_dir_addr(),
        LayoutWord((*o).parent_class_id),
    );
    if !r.is_null() && inherited::realm_default_link(o, r) {
        let _ = crate::object::global_this::ensure_object_intrinsics();
    }
}

/// Rebuild `n`'s subtree, publishing each fresh desc. A node born on a
/// layout that carries a chain image, with a pristine chain, copies the
/// image instead of listing its keys ([`image_desc`]).
unsafe fn rebuild(n: *mut ChainNode) {
    cd::rebuild_subtree_imaging(
        n,
        |n| unsafe { image_desc(n) },
        |n, out| unsafe { own_keys(n, out) },
        |n, d| unsafe { publish(n, d) },
    );
}

/// `n`'s fresh desc as a copy of its chain image, or null (build it). The
/// image is the row of the layout the node's object was born on
/// ([`ChainNode::born_image`](cd::ChainNode)), never looked up by word. The
/// pristine rule (DYNP D2): the node's object is still on that layout's word
/// exactly (no shadow bit: no program write), passes the same
/// own-key gate the lister applies ([`own_keys_gate`]), is not frozen, links
/// where the image says (its parent is image-born from the image's parent,
/// or its [[Prototype]] is null), and so every ancestor desc is its own
/// image. Clears the node's `image` first, so a build leaves it null.
unsafe fn image_desc(n: *mut ChainNode) -> *const ChainDesc {
    (*n).image = std::ptr::null();
    #[cfg(test)]
    if image_verify::BUILD_ONLY.with(std::cell::Cell::get) {
        return std::ptr::null();
    }
    let o = obj_of(n);
    let img = (*n).born_image;
    if img.is_null() || (*img).word != (*o).parent_class_id {
        return std::ptr::null();
    }
    let img = &*img;
    if (*n).open_above {
        return std::ptr::null();
    }
    let parent = (*n).parent;
    let pristine_link = match img.parent {
        None => parent.is_null() && matches!(link(n), Next::End),
        Some(p) => !parent.is_null() && std::ptr::eq((*parent).image, p),
    };
    if !pristine_link {
        return std::ptr::null();
    }
    let r = match own_keys_gate(n) {
        Ok(r) => r,
        Err(_) => return std::ptr::null(),
    };
    let frozen = (*crate::gc::header_from_trusted_user_ptr(o.cast()))._reserved
        & crate::gc::OBJ_FLAG_FROZEN
        != 0;
    if frozen || (*r).logical_key_count != img.own || img.own == 0 {
        return std::ptr::null();
    }
    let list = crate::array::array_elements_ptr((*r).keys as usize as *const _) as *const u64;
    let pd = if parent.is_null() {
        std::ptr::null()
    } else {
        (*parent).desc
    };
    let d = cd::from_image(n, img, list, pd);
    (*n).exotic = false;
    (*n).image = img;
    #[cfg(any(test, perry_diagnostics))]
    image_verify::check(n, d);
    d
}

/// DYNP D1: the image copy equals `build` byte for byte. Compiled only into
/// test builds and the instrumented runtime (`perry_diagnostics`: debug
/// profile and the `_instr` archives); a release runtime has no verifier and
/// reads no knob. Always on under test; in an instrumented build with
/// `PERRY_CHAIN_IMAGE_VERIFY=1`: each copy is rebuilt the ordinary way and
/// compared field by field (abort on any difference); the exit summary
/// counts copies and builds (the census of image-born nodes).
#[cfg(any(test, perry_diagnostics))]
pub(crate) mod image_verify {
    use super::*;
    use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};

    static VERIFY_STATE: AtomicU8 = AtomicU8::new(0);
    #[cfg(test)]
    thread_local! {
        /// Set on the image generator's thread: every desc is built (no
        /// copy), so a stale image is regenerated from `build` instead of
        /// aborting the realm setup that births the rows' nodes.
        pub(crate) static BUILD_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    static COPIES: AtomicU64 = AtomicU64::new(0);
    static CHECKED: AtomicU64 = AtomicU64::new(0);

    extern "C" fn summary() {
        eprintln!(
            "CHAIN_IMAGE_VERIFY copies={} checked={} mismatches=0",
            COPIES.load(Relaxed),
            CHECKED.load(Relaxed)
        );
    }

    #[inline]
    pub(crate) fn on() -> bool {
        match VERIFY_STATE.load(Relaxed) {
            1 => false,
            2 => true,
            _ => {
                let on =
                    cfg!(test) || std::env::var("PERRY_CHAIN_IMAGE_VERIFY").as_deref() == Ok("1");
                if VERIFY_STATE.swap(if on { 2 } else { 1 }, Relaxed) == 0 && on && !cfg!(test) {
                    // SAFETY: registering a plain extern "C" function.
                    unsafe { libc::atexit(summary) };
                }
                on
            }
        }
    }

    /// The difference between image copy `d` of node `n` and the desc
    /// `build` makes for `n` now, or None. `n`'s published desc and flags
    /// are left as they were.
    pub(crate) unsafe fn difference(n: *mut ChainNode, d: *const ChainDesc) -> Option<String> {
        let (ex, img) = ((*n).exotic, (*n).image);
        let mut keys = Vec::new();
        let why = own_keys_why(n, &mut keys);
        let built = cd::build(n, &keys);
        let diff = if why != 0 {
            Some(format!("the lister gave up on the node (check {why})"))
        } else {
            cd::desc_difference(d, built)
        };
        cd::free_unpublished(built);
        (*n).exotic = ex;
        (*n).image = img;
        diff
    }

    pub(super) unsafe fn check(n: *mut ChainNode, d: *const ChainDesc) {
        if !on() {
            return;
        }
        COPIES.fetch_add(1, Relaxed);
        if let Some(diff) = difference(n, d) {
            eprintln!(
                "Perry internal error: chain image copy differs from build (layout word {:#x}): {diff}",
                (*obj_of(n)).parent_class_id
            );
            std::process::abort();
        }
        CHECKED.fetch_add(1, Relaxed);
    }
}

/// A structural mutation of `obj` (key add/delete, attributes, overflow,
/// [[Prototype]] relink, lazy population) was published: relink its node and
/// rebuild its subtree, ancestor before descendant, before control returns.
pub(crate) unsafe fn on_mutation(obj: usize) {
    // The relink funnel reports every relinked receiver's pointer-tag
    // payload: heap values (collections, DataView, arrays) and registry
    // handles. A payload in the handle band is a handle id by the band map's
    // definition (`value::addr_class`, the classification every handle-aware
    // path makes) and has no header; above it the payload is a heap
    // allocation whose own header type says whether it is an object, the
    // only kind with a meta word and so a node.
    if crate::value::addr_class::is_handle_band(obj)
        || crate::object::header::object_type(obj as *mut ObjectHeader) != crate::gc::GC_TYPE_OBJECT
    {
        return;
    }
    let n = node_of(obj as *const ObjectHeader);
    if n.is_null() {
        return;
    }
    let _no_gc = crate::gc::GcSuppressScope::new();
    relink(n);
    rebuild(n);
}

/// The seal of intrinsic `obj` was just stored (`builtin_proto` seal flag).
/// The seal makes a callable or typed-array-prototype record's list its
/// exact own keys (`inherited::listed`), and it is stored after the mark (the
/// seal's write tracking must not see the mark's own publications), so a
/// node the mark established is exotic only for want of it: rebuild it now,
/// the seal being the publication that makes the list authoritative.
pub(crate) unsafe fn on_seal(obj: usize) {
    let n = node_of(obj as *const ObjectHeader);
    if !n.is_null() && (*n).exotic {
        on_mutation(obj);
    }
}

/// Put `n` under the node of its current [[Prototype]]; a link the probe does
/// not follow, or a prototype without a node, leaves it open above.
unsafe fn relink(n: *mut ChainNode) {
    relink_to(n, std::ptr::null(), std::ptr::null_mut());
}

/// [`relink`], with `known` the node of object `known_obj` (an
/// establishment whose node has no published desc yet).
unsafe fn relink_to(n: *mut ChainNode, known_obj: *const ObjectHeader, known: *mut ChainNode) {
    // An object prototype without a node may be marked later: wait for it.
    // An exotic one never gets a node (`establish`), nor does an unknown link.
    let (parent, open, wait) = match link(n) {
        Next::Object(p) => {
            let pn = if !known_obj.is_null() && p == known_obj {
                known
            } else {
                node_of(p)
            };
            let wait = pn.is_null()
                && crate::object::header::object_type(p as *mut ObjectHeader)
                    == crate::gc::GC_TYPE_OBJECT;
            (pn, pn.is_null(), wait)
        }
        Next::End => (std::ptr::null_mut(), false, false),
        Next::Unknown => (std::ptr::null_mut(), true, false),
    };
    set_waiting(n, wait);
    if (*n).parent != parent {
        cd::unlink(n);
        // A cycle cannot be linked (setPrototypeOf refuses one), but never
        // put a node under its own subtree.
        let mut a = parent;
        while !a.is_null() {
            if a == n {
                (*n).open_above = true;
                return;
            }
            a = (*a).parent;
        }
        cd::link(n, parent);
    }
    (*n).open_above = open;
}

/// The [[Prototype]] link of node `n`'s object as the probe follows it.
unsafe fn link(n: *mut ChainNode) -> Next {
    let dir = super::super::ordinary_dir_addr();
    let o = obj_of(n);
    let r = record_of(dir, LayoutWord((*o).parent_class_id));
    if r.is_null() {
        return Next::Unknown;
    }
    inherited::link_of(dir, o, r)
}

/// The own keys of node `n` exactly as the hop walk reads them, or none and
/// `exotic` set when its own keys are not exactly its list.
unsafe fn own_keys(n: *mut ChainNode, out: &mut Vec<OwnKey>) {
    own_keys_why(n, out);
}

/// [`own_keys`] with the reason a node is exotic: 0 when its own keys are
/// exactly its list, else the number of the check that gave up.
unsafe fn own_keys_why(n: *mut ChainNode, out: &mut Vec<OwnKey>) -> u8 {
    (*n).exotic = true;
    let o = obj_of(n);
    let r = match own_keys_gate(n) {
        Ok(r) => r,
        Err(why) => return why,
    };
    let pw = probe_word(r);
    if pw & (PROBE_READY | PROBE_DECLINE | PROBE_ATOMS) != PROBE_READY | PROBE_ATOMS {
        return 5;
    }
    let count = (*r).logical_key_count;
    let list = if count == 0 {
        std::ptr::null()
    } else {
        crate::array::array_elements_ptr((*r).keys as usize as *const _) as *const u64
    };
    let start = out.len();
    // The store answer of each own key (`chain_desc::store`), from the key
    // entries that carry its attributes: a holder whose attributes do not
    // live there walks, and a frozen one whose entry still reads writable
    // (the integrity flags, not yet re-attributed) walks too.
    let attrs = if count == 0
        || (*r).summary()
            & (crate::object::key_attrs::SUMMARY_BLOCKS_STORE
                | crate::object::key_attrs::SUMMARY_PRIVATE)
            == 0
    {
        None
    } else {
        Some((*r).keys as usize as *const crate::array::ArrayHeader)
    };
    let frozen = (*crate::gc::header_from_trusted_user_ptr(o.cast()))._reserved
        & crate::gc::OBJ_FLAG_FROZEN
        != 0;
    let in_keys =
        count == 0 || crate::object::key_attrs::attrs_live_in_keys_of_bits(POINTER_TAG | o as u64);
    for i in 0..count {
        let kb = *list.add(i as usize);
        let Some(hash) = key_word_hash(kb) else {
            out.truncate(start);
            return 6;
        };
        match list_position(r, pw, kb, hash) {
            Ok((pos, load)) => {
                let act = if load == NO_LOAD && attributed_at(r, pos) {
                    act::ACCESSOR
                } else {
                    act::DATA_INLINE
                };
                let store = if in_keys {
                    store_byte(
                        attrs.map_or(0, |k| crate::object::key_attrs::keys_entry(k, pos)),
                        frozen,
                    )
                } else {
                    cd::store::WALK
                };
                let load =
                    if act == act::ACCESSOR && store == cd::store::PAIR && positional_layout(&*r) {
                        let slot = crate::object::key_attrs::key_storage_slot(
                            (*r).keys as usize as *const _,
                            pos,
                        );
                        if slot < (*r).live_inline_slot_count && slot < SPILL_LOAD - 1 {
                            SPILL_LOAD | slot
                        } else {
                            NO_LOAD
                        }
                    } else if act == act::DATA_INLINE
                        && load == NO_LOAD
                        && positional_layout(&*r)
                        && !(*r).object_kind().is_function_layout()
                    {
                        // An unindexed list names no load for a spilled key.
                        let keys = (*r).keys as usize as *const crate::array::ArrayHeader;
                        spill_slot(&*r, keys, pos).map_or(NO_LOAD, |slot| SPILL_LOAD | slot)
                    } else {
                        load
                    };
                out.push(OwnKey {
                    key_bits: kb,
                    hash,
                    loc: pos,
                    load,
                    act,
                    enumerable: crate::value::is_heap_string_bits(kb)
                        && ((*r).summary() & crate::object::key_attrs::SUMMARY_NON_ENUMERABLE == 0
                            || crate::object::key_attrs::keys_entry(
                                (*r).keys as usize as *const crate::array::ArrayHeader,
                                pos,
                            ) & crate::object::key_attrs::ENTRY_NON_ENUMERABLE
                                == 0),
                    store,
                });
            }
            Err(_) => {
                out.truncate(start);
                return 7;
            }
        }
    }
    (*n).exotic = false;
    0
}

/// The checks of [`own_keys_why`] that come before its probe word: the
/// node's layout record, or the number of the check that gave up (1 a
/// deferred namespace, 2 an overflow table, 3 no record, 8 a kind whose
/// own keys are not its list, 4 an exotic read receiver). The chain image
/// test applies the same gate ([`image_desc`]).
unsafe fn own_keys_gate(n: *mut ChainNode) -> Result<*mut ShapeRecord, u8> {
    let dir = super::super::ordinary_dir_addr();
    let o = obj_of(n);
    if (*o).class_id == crate::object::deferred_namespace::DEFERRED_NAMESPACE_CLASS_ID {
        return Err(1);
    }
    let w = (*o).parent_class_id;
    if crate::object::overflow::has_overflow(o) {
        return Err(2);
    }
    let r = record_of(dir, LayoutWord(w));
    if r.is_null() {
        return Err(3);
    }
    match (*r).object_kind() {
        super::super::ShapeObjectKind::Ordinary => {}
        kind if inherited::listed(o, kind) => {}
        _ => return Err(8),
    }
    if crate::object::proto_validity::object_is_exotic_read_receiver(o as usize) {
        return Err(4);
    }
    Ok(r)
}

/// A pair load shares the high bit with spill data. Dispatch on the
/// action before decoding it. Private entries never receive a load.
#[inline(always)]
unsafe fn pair_bits(
    h: *const ObjectHeader,
    r: *const ShapeRecord,
    loc: u32,
    load: u32,
) -> Option<u64> {
    if load != NO_LOAD {
        return index_pair_bits(h, u64::from(load & !SPILL_LOAD));
    }
    accessor_slot_bits(h, r, loc)
}

/// The lookup's first prototype hop (`lookup::find`): what the desc of
/// `next` says about the key on the whole chain from `next`. Err names the
/// first hop still needing the ordinary walk, a possibly empty slot included.
#[inline(always)]
pub(super) unsafe fn inherited_own(
    dir: *const u8,
    next: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> Result<lookup::Own, *const ObjectHeader> {
    let d = desc_of(next);
    if d.is_null() {
        return Err(next);
    }
    match ChainDesc::lookup(d, key_bits, hash) {
        Found::Miss(b) if b.is_null() => Ok(lookup::Own::Absent),
        Found::Miss(b) => Err(obj_of(b)),
        Found::Text(_) => Err(next),
        Found::Hit(e) => {
            let h = obj_of((*e).holder);
            let r = record_of(dir, LayoutWord((*h).parent_class_id));
            if r.is_null() {
                return Err(h);
            }
            if (*e).act == act::ACCESSOR {
                return pair_bits(h, r, (*e).loc, (*e).load)
                    .map(lookup::Own::Pair)
                    .ok_or(h);
            }
            let v = hit_value(h, r, (*e).loc, (*e).load).to_bits();
            if v == TAG_HOLE {
                return Err(h);
            }
            Ok(lookup::Own::Value(v))
        }
    }
}

/// The store answer (`chain_desc::store`) of an own key whose entry is
/// `entry` (OrdinarySet steps 2-3 at its holder): an accessor names its pair,
/// non-writable data rejects, plain writable data is shadowed by the add; a
/// private entry, or writable data of a frozen holder, walks.
#[inline]
fn store_byte(entry: u8, frozen: bool) -> u8 {
    use crate::object::key_attrs::{ENTRY_ACCESSOR, ENTRY_NON_WRITABLE, ENTRY_PRIVATE};
    if entry & ENTRY_PRIVATE != 0 {
        cd::store::WALK
    } else if entry & ENTRY_ACCESSOR != 0 {
        cd::store::PAIR
    } else if entry & ENTRY_NON_WRITABLE != 0 {
        cd::store::REJECT
    } else if frozen {
        cd::store::WALK
    } else {
        cd::store::ADD
    }
}

/// What `[[Set]]` of a key the receiver does not own does on its chain, by
/// the desc of the receiver's [[Prototype]] ([`store_answer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoreAnswer {
    /// Nothing on the chain intercepts: the receiver takes an own data
    /// property (a plain writable holder is shadowed).
    Add,
    /// The nearest holder is non-writable data or an accessor without a
    /// setter: `[[Set]]` returns false.
    Reject,
    /// The nearest holder is an accessor: its setter closure's bits.
    Setter(u64),
    /// The desc does not settle it: the existing walk from this hop answers.
    Walk(*const ObjectHeader),
}

/// The store leaf: `next` is the receiver's [[Prototype]] and `d` its node's
/// desc, the receiver's own list proved the key absent. One exact lookup;
/// the setter is read from the holder's slot now (the desc holds no value).
/// `__proto__` never asks the desc. GC leaf: reads only.
#[inline(always)]
pub(crate) unsafe fn store_answer(
    dir: *const u8,
    next: *const ObjectHeader,
    d: *const ChainDesc,
    key_bits: u64,
    hash: u64,
) -> StoreAnswer {
    if hash == super::write::PROTO_KEY_HASH {
        return StoreAnswer::Walk(next);
    }
    match ChainDesc::lookup_first(d, key_bits, hash) {
        Some(Found::Miss(b)) if b.is_null() => StoreAnswer::Add,
        f => store_rest(dir, next, d, f, key_bits, hash),
    }
}

/// [`store_answer`] past a first-bucket absence: the rest of the probe, the
/// holder's hit, a boundary.
#[inline(never)]
unsafe fn store_rest(
    dir: *const u8,
    next: *const ObjectHeader,
    d: *const ChainDesc,
    f: Option<Found>,
    key_bits: u64,
    hash: u64,
) -> StoreAnswer {
    let f = match f {
        Some(f) => f,
        None => ChainDesc::lookup_rest(d, key_bits, hash),
    };
    let e = match f {
        Found::Hit(e) => e,
        Found::Text(_) => return StoreAnswer::Walk(next),
        Found::Miss(b) if b.is_null() => return StoreAnswer::Add,
        Found::Miss(b) => return miss_below(dir, b),
    };
    let h = if (*e).holder == (*d).node {
        next
    } else {
        obj_of((*e).holder)
    };
    let (store, loc, load) = ((*e).store, (*e).loc, (*e).load);
    let r = record_of(dir, LayoutWord((*h).parent_class_id));
    if r.is_null() {
        return StoreAnswer::Walk(h);
    }
    match store {
        cd::store::ADD | cd::store::REJECT => {
            // A hole slot is the key's absence at the holder: the walk
            // goes on from it.
            let v = hit_value(h, r, loc, load).to_bits();
            if v == TAG_HOLE {
                StoreAnswer::Walk(h)
            } else if store == cd::store::ADD {
                StoreAnswer::Add
            } else {
                StoreAnswer::Reject
            }
        }
        cd::store::PAIR => match pair_bits(h, r, loc, load)
            .and_then(|bits| crate::object::accessor_pair::pair_of_value(bits))
        {
            // Instance pairs expose the same callable wrapper as OrdinarySet.
            Some(a) if a.static_get | a.static_set == 0 => {
                if a.set != 0 {
                    StoreAnswer::Setter(a.set)
                } else if a.raw_set == 0 {
                    StoreAnswer::Reject
                } else {
                    StoreAnswer::Walk(h)
                }
            }
            _ => StoreAnswer::Walk(h),
        },
        _ => StoreAnswer::Walk(h),
    }
}

/// A miss below boundary node `b`. An exotic `b` holds own keys the desc
/// does not list: the walk starts at it. Any other `b` is open above (its
/// [[Prototype]] has no node, or is a link the probe does not follow) and
/// its own keys are the desc's, so the miss proves the key absent at `b`
/// too: the walk starts at the [[Prototype]] of `b`.
#[inline(never)]
unsafe fn miss_below(dir: *const u8, b: *mut ChainNode) -> StoreAnswer {
    let o = obj_of(b);
    if (*b).exotic {
        return StoreAnswer::Walk(o);
    }
    let r = record_of(dir, LayoutWord((*o).parent_class_id));
    if r.is_null() || !inherited::walks_from(o, r) {
        return StoreAnswer::Walk(o);
    }
    match inherited::prototype_of(dir, o, r) {
        inherited::Next::Object(p) => StoreAnswer::Walk(p),
        inherited::Next::End => StoreAnswer::Add,
        inherited::Next::Unknown => StoreAnswer::Walk(o),
    }
}

/// The store answer for receiver `obj_bits` and key `key_bits` (an atom or a
/// symbol, `hash` its hash) when the receiver's own layout proves the key
/// absent (an ordinary record whose list names every own key, no overflow,
/// the key not listed or a hole) and its [[Prototype]] has a desc; `None`
/// otherwise (the caller's existing path). Receiver-side state (frozen,
/// sealed, non-extensible) is the caller's: an inherited setter or rejection
/// does not depend on it, an `Add` still needs the receiver's admission.
/// GC leaf: reads only.
pub(crate) unsafe fn inherited_store_answer(
    dir: *const u8,
    obj_bits: u64,
    key_bits: u64,
    hash: u64,
) -> Option<StoreAnswer> {
    if obj_bits & TAG_MASK != POINTER_TAG || hash == super::write::PROTO_KEY_HASH {
        return None;
    }
    let payload = (obj_bits & POINTER_MASK) as usize;
    if payload < perry_abi::RECEIVER_HANDLE_FLOOR {
        return None;
    }
    let obj = payload as *const ObjectHeader;
    let word = (*obj).parent_class_id;
    let r = record_of(dir, LayoutWord(word));
    if r.is_null() || !(*r).kind_is(super::super::ShapeObjectKind::Ordinary) {
        return None;
    }
    // The list names every own key once the probe word is derived with
    // `PROBE_ATOMS` (derived here on the record's first probe, as the read
    // probe does).
    let pw = probe_word(r);
    if pw & (PROBE_READY | PROBE_DECLINE | PROBE_ATOMS) != PROBE_READY | PROBE_ATOMS
        || !inherited::walks_from(obj, r)
    {
        return None;
    }
    if word & crate::object::overflow::SHADOW_BIT != 0 {
        // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
        if !meta.is_null() && (*meta).overflow != 0 {
            return None;
        }
    }
    match own_position(r, key_bits, hash) {
        Err(true) => {}
        Ok(pos) if plain_data_at(r, pos) && value_at(obj, r, pos).to_bits() == TAG_HOLE => {}
        _ => return None,
    }
    let inherited::Next::Object(next) = inherited::prototype_of(dir, obj, r) else {
        return None;
    };
    let d = desc_of(next);
    if d.is_null() {
        return None;
    }
    Some(store_answer(dir, next, d, key_bits, hash))
}

/// [`inherited_store_answer`] for a property key value (`key`, as
/// `[[Set]]` receives it): its atom or symbol word first (`None` for a key
/// no atom names, an index text, a number).
pub(crate) unsafe fn inherited_store_answer_for_key(
    receiver: u64,
    key: u64,
) -> Option<StoreAnswer> {
    let (key_bits, hash) = super::computed::computed_key(key)?;
    inherited_store_answer(super::super::ordinary_dir_addr(), receiver, key_bits, hash)
}

/// [`store_answer`] at the holder `holder` (a recorded prototype word's
/// object): its desc, `None` when it has none.
pub(crate) unsafe fn holder_store_answer(
    holder: *const ObjectHeader,
    key: u64,
) -> Option<StoreAnswer> {
    let d = desc_of(holder);
    if d.is_null() {
        return None;
    }
    let (key_bits, hash) = super::computed::computed_key(key)?;
    Some(store_answer(
        super::super::ordinary_dir_addr(),
        holder,
        d,
        key_bits,
        hash,
    ))
}

/// The read leaf: `next` is the receiver's [[Prototype]] (the link of
/// `cur`) and `d` its node's desc, the receiver's own list and overflow
/// proved the key absent. One exact lookup in the desc; every answer the
/// desc does not settle continues in the hop loop at the hop it names, with
/// `cur` for the first hop (its decline is the loop's own), so no chain
/// reads slower than the loop.
#[inline(always)]
pub(super) unsafe fn read(
    dir: *const u8,
    cur: *const ObjectHeader,
    next: *const ObjectHeader,
    d: *const ChainDesc,
    key_bits: u64,
    hash: u64,
) -> f64 {
    match ChainDesc::lookup_first(d, key_bits, hash) {
        Some(f) => answer(dir, cur, next, d, f, key_bits, hash),
        None => read_rest(dir, cur, next, d, key_bits, hash),
    }
}

/// [`read`] past the desc's first bucket: the rest of the probe, then the
/// same answer. Out of line, so the leaf saves no registers for the probe.
#[cold]
#[inline(never)]
unsafe fn read_rest(
    dir: *const u8,
    cur: *const ObjectHeader,
    next: *const ObjectHeader,
    d: *const ChainDesc,
    key_bits: u64,
    hash: u64,
) -> f64 {
    let f = ChainDesc::lookup_rest(d, key_bits, hash);
    answer(dir, cur, next, d, f, key_bits, hash)
}

/// [`read`]'s answer to the desc's lookup `f`.
#[inline(always)]
unsafe fn answer(
    dir: *const u8,
    cur: *const ObjectHeader,
    next: *const ObjectHeader,
    d: *const ChainDesc,
    f: Found,
    key_bits: u64,
    hash: u64,
) -> f64 {
    match f {
        Found::Hit(e) => match inline_hit(next, d, e) {
            Some(v) => v,
            None => read_hit_rest(dir, cur, (*d).node, e, key_bits, hash),
        },
        Found::Text(_) => read_at(dir, cur, (*d).node, (*d).node, key_bits, hash),
        Found::Miss(b) if b.is_null() => inherited::chain_absent(),
        Found::Miss(b) => read_at(dir, cur, (*d).node, b, key_bits, hash),
    }
}

/// The data value of the desc's hit `e` when the holder's inline slot has it.
/// The entry names that slot (the desc is rebuilt at every publication of the
/// holder's layout), so it is read without the holder's record. A hit on the
/// first hop reads `next` itself, the object the desc was reached from.
#[inline(always)]
unsafe fn inline_hit(
    next: *const ObjectHeader,
    d: *const ChainDesc,
    e: *const cd::ChainEntry,
) -> Option<f64> {
    let load = (*e).load;
    if load & SPILL_LOAD != 0 {
        return None;
    }
    let holder = (*e).holder;
    let h = if holder == (*d).node {
        next
    } else {
        obj_of(holder)
    };
    let v = *((h as *const u8).add(std::mem::size_of::<ObjectHeader>() + load as usize * 8)
        as *const f64);
    (v.to_bits() != TAG_HOLE).then_some(v)
}

/// [`read`] from the object `next` for a reader that takes only a property
/// that is found: an absent key is the hole, never `undefined`. A slot's
/// value and an accessor's answer are tails, as in [`read`].
#[inline(always)]
pub(super) unsafe fn read_found(
    dir: *const u8,
    next: *const ObjectHeader,
    d: *const ChainDesc,
    key_bits: u64,
    hash: u64,
) -> f64 {
    match ChainDesc::lookup_first(d, key_bits, hash) {
        Some(f) => answer_found(dir, next, d, f, key_bits, hash),
        None => read_found_rest(dir, next, d, key_bits, hash),
    }
}

/// [`read_found`] past the desc's first bucket, as [`read_rest`].
#[cold]
#[inline(never)]
unsafe fn read_found_rest(
    dir: *const u8,
    next: *const ObjectHeader,
    d: *const ChainDesc,
    key_bits: u64,
    hash: u64,
) -> f64 {
    let f = ChainDesc::lookup_rest(d, key_bits, hash);
    answer_found(dir, next, d, f, key_bits, hash)
}

/// [`read_found`]'s answer to the desc's lookup `f`.
#[inline(always)]
unsafe fn answer_found(
    dir: *const u8,
    next: *const ObjectHeader,
    d: *const ChainDesc,
    f: Found,
    key_bits: u64,
    hash: u64,
) -> f64 {
    match f {
        Found::Hit(e) => match inline_hit(next, d, e) {
            Some(v) => v,
            None if (*e).act == act::ACCESSOR => {
                read_hit_rest(dir, std::ptr::null(), (*d).node, e, key_bits, hash)
            }
            None => read_found_hit(dir, (*d).node, e, key_bits, hash),
        },
        Found::Miss(b) if b.is_null() => hole(),
        Found::Text(_) | Found::Miss(_) => read_found_at(dir, next, key_bits, hash),
    }
}

/// [`read_found`]'s data hit that no inline slot answered: a spilled value, or
/// a hole, past which the walk goes on and can prove the key absent.
#[inline(never)]
unsafe fn read_found_hit(
    dir: *const u8,
    node: *mut ChainNode,
    e: *const cd::ChainEntry,
    key_bits: u64,
    hash: u64,
) -> f64 {
    found_or_hole(read_hit_rest(
        dir,
        std::ptr::null(),
        node,
        e,
        key_bits,
        hash,
    ))
}

/// [`read_found`] where the desc does not settle the key: the whole walk.
#[cold]
#[inline(never)]
unsafe fn read_found_at(
    dir: *const u8,
    next: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> f64 {
    found_or_hole(inherited::chain_from(
        dir,
        std::ptr::null(),
        next,
        key_bits,
        hash,
    ))
}

/// [`read`]'s hit that no inline slot answered: a position the record reads
/// without an inline load (`NO_LOAD`, or a spilled key's `SPILL_LOAD`), an
/// accessor, or a hole (the walk continues at the holder).
#[inline(never)]
unsafe fn read_hit_rest(
    dir: *const u8,
    cur: *const ObjectHeader,
    node: *mut ChainNode,
    e: *const cd::ChainEntry,
    key_bits: u64,
    hash: u64,
) -> f64 {
    // The entry's words are read before any getter runs: user code may
    // republish (and so free) the desc that holds it.
    let (holder, loc, load, entry_act) = ((*e).holder, (*e).loc, (*e).load, (*e).act);
    let h = obj_of(holder);
    if entry_act != act::ACCESSOR && load & SPILL_LOAD != 0 && load != NO_LOAD {
        // The entry names the spill slot: the holder's record is not needed.
        let slot = (load & !SPILL_LOAD) as usize;
        return match crate::object::spill::spill_get_present(h as usize, slot) {
            Some(bits) => f64::from_bits(bits),
            None => read_at(dir, cur, node, holder, key_bits, hash),
        };
    }
    let r = record_of(dir, LayoutWord((*h).parent_class_id));
    if entry_act == act::ACCESSOR {
        return pair_bits(h, r, loc, load).map_or_else(hole, |bits| pair_answer(bits));
    }
    if load & SPILL_LOAD != 0 {
        let v = hit_value(h, r, loc, load);
        if v.to_bits() != TAG_HOLE {
            return v;
        }
    }
    read_at(dir, cur, node, holder, key_bits, hash)
}

/// [`read`]'s continuation in the hop loop at `hop`, the hop the desc did
/// not settle (`cur` for the first hop, whose decline is the loop's own).
/// Out of line, so the desc answers carry none of its arguments.
#[cold]
#[inline(never)]
unsafe fn read_at(
    dir: *const u8,
    cur: *const ObjectHeader,
    node: *mut ChainNode,
    hop: *mut ChainNode,
    key_bits: u64,
    hash: u64,
) -> f64 {
    let c = if hop == node { cur } else { obj_of(node) };
    inherited::chain_loop(dir, c, obj_of(hop), key_bits, hash)
}

/// The `in` leaf: `obj` is a prototype hop of the receiver and `d` its
/// node's desc, the hops below it proved the exact string key absent. A hit is answered by the holder's
/// own hop (a hole slot or a private entry continue or decline there, as in
/// the walk); a miss is absence up to the null link, or the walk from the
/// boundary it names; a TEXT entry walks from `node`.
#[inline(always)]
pub(super) unsafe fn has(
    dir: *const u8,
    obj: *const ObjectHeader,
    d: *const ChainDesc,
    key_bits: u64,
    hash: u64,
    absent: i32,
) -> i32 {
    match ChainDesc::lookup(d, key_bits, hash) {
        Found::Hit(e) => {
            let holder = (*e).holder;
            let h = if holder == (*d).node {
                obj
            } else {
                obj_of(holder)
            };
            super::has::probe_has_walk_from(dir, h, key_bits, hash)
        }
        Found::Text(_) => super::has::probe_has_walk_from(dir, obj, key_bits, hash),
        Found::Miss(b) if b.is_null() => absent,
        Found::Miss(b) => super::has::probe_has_walk_from(dir, obj_of(b), key_bits, hash),
    }
}

/// GC: every node's `obj` word and every key word of its desc, rewritten like
/// the shape identity words. A desc copies its keys from the holders' lists;
/// a string atom or symbol key is a heap pointer that moves with its cell (its
/// hash, of the text or the symbol id, does not, so the entry keeps its bucket).
pub(crate) unsafe fn for_each_node_word(mut f: impl FnMut(*mut u64)) {
    let mut n = ALL.with(|a| a.get());
    while !n.is_null() {
        f(std::ptr::addr_of_mut!((*n).obj));
        let d = (*n).desc;
        if !d.is_null() {
            let es = ChainDesc::entries(d) as *mut cd::ChainEntry;
            for i in 0..=(*d).mask as usize {
                let key = std::ptr::addr_of_mut!((*es.add(i)).key_bits);
                if *key != cd::EMPTY_KEY {
                    f(key);
                }
            }
        }
        n = (*n).all_next;
    }
}

/// GC: free the nodes (and descs) of dead prototypes.
pub(crate) unsafe fn prune(is_dead_owner: &dyn Fn(usize) -> bool) {
    let mut n = ALL.with(|a| a.get());
    while !n.is_null() {
        let next = (*n).all_next;
        if is_dead_owner(obj_of(n) as usize) {
            set_waiting(n, false);
            let (p, q) = ((*n).all_prev, (*n).all_next);
            if p.is_null() {
                ALL.with(|a| a.set(q));
            } else {
                (*p).all_next = q;
            }
            if !q.is_null() {
                (*q).all_prev = p;
            }
            let mut c = (*n).first_child;
            while !c.is_null() {
                (*c).open_above = true;
                c = (*c).next_sibling;
            }
            super::builtin_receiver::forget_node(n);
            cd::free_node(n);
        }
        n = next;
    }
}

/// for-in past the receiver: `proto` (the receiver's [[Prototype]], already
/// read by the walk) has a node whose desc is complete to the null prototype
/// and holds no enumerable string key on any level, so the prototype levels
/// emit nothing. Any other answer keeps the per-level walk.
pub(crate) unsafe fn for_in_proves_empty(proto: f64) -> bool {
    let v = crate::value::JSValue::from_bits(proto.to_bits());
    if !v.is_pointer() {
        return false;
    }
    let o = v.as_pointer::<ObjectHeader>();
    let h = crate::gc::header_from_trusted_user_ptr(o.cast());
    if (*h).obj_type != crate::gc::GC_TYPE_OBJECT
        || (*h).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return false;
    }
    let d = desc_of(o);
    !d.is_null() && (*d).boundary.is_null() && (*d).enum_count == 0
}

/// Test view: the node's own keys as a fresh rebuild lists them (bits,
/// hash), and the reason it would be exotic; the node is left unchanged.
#[cfg(test)]
pub(crate) unsafe fn test_fresh_own_keys(obj: *const ObjectHeader) -> (u8, Vec<(u64, u64)>) {
    let n = node_of(obj);
    assert!(!n.is_null(), "no chain node");
    let ex = (*n).exotic;
    let mut out = Vec::new();
    let why = own_keys_why(n, &mut out);
    (*n).exotic = ex;
    (why, out.iter().map(|k| (k.key_bits, k.hash)).collect())
}

/// Test view: does the node's desc answer `key` as its own key?
#[cfg(test)]
pub(crate) unsafe fn test_desc_holds(obj: *const ObjectHeader, key_bits: u64, hash: u64) -> bool {
    let n = node_of(obj);
    !n.is_null()
        && matches!(ChainDesc::lookup((*n).desc, key_bits, hash),
            Found::Hit(e) if std::ptr::eq((*e).holder, n))
}

/// Test view: the node of `obj` as the live structure holds it, unchanged:
/// (exotic, node address, parent address, desc boundary address).
#[cfg(test)]
pub(crate) unsafe fn test_node_view(
    obj: *const ObjectHeader,
) -> Option<(bool, usize, usize, usize)> {
    let n = node_of(obj);
    if n.is_null() {
        return None;
    }
    let d = (*n).desc;
    let b = if d.is_null() {
        usize::MAX
    } else {
        (*d).boundary as usize
    };
    Some(((*n).exotic, n as usize, (*n).parent as usize, b))
}

/// Test view: the holder node address the node's desc answers `key` with,
/// or 0 when it answers no hit.
#[cfg(test)]
pub(crate) unsafe fn test_desc_holder(obj: *const ObjectHeader, key_bits: u64, hash: u64) -> usize {
    let n = node_of(obj);
    if n.is_null() {
        return 0;
    }
    match ChainDesc::lookup((*n).desc, key_bits, hash) {
        Found::Hit(e) => (*e).holder as usize,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    fn key(text: &str) -> *const crate::StringHeader {
        crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32)
    }

    /// The node comes with the 0 -> 1 transition; a repeat mark (`new F`
    /// re-marks F.prototype) leaves the node and the ALL list unchanged.
    #[test]
    fn a_repeat_mark_runs_no_chain_code() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _scope = crate::gc::RuntimeHandleScope::new();
        let _ = crate::object::js_get_global_this();
        unsafe {
            let o = crate::object::js_object_alloc(0, 2);
            crate::object::js_object_set_field_by_name(o, key("ra"), 1.0);
            crate::object::proto_validity::mark_object_as_prototype(o as usize);
            let (_, n1, _, _) = super::test_node_view(o).expect("no node after the first mark");
            let head = super::ALL.with(|a| a.get());
            assert_eq!(
                head as usize, n1,
                "the transition's node heads the ALL list"
            );
            crate::object::proto_validity::mark_object_as_prototype(o as usize);
            crate::object::proto_validity::mark_object_as_prototype_with_serial(
                o as usize,
                crate::object::proto_validity::next_prototype_serial(),
            );
            let (_, n2, _, _) = super::test_node_view(o).expect("the repeat mark dropped the node");
            assert_eq!(n2, n1, "a repeat mark replaced the node");
            assert_eq!(
                super::ALL.with(|a| a.get()),
                head,
                "a repeat mark touched the ALL list"
            );
        }
    }

    /// The slot names the desc: a key add on a marked prototype publishes a
    /// fresh desc, the slot names it, and it names the node back.
    #[test]
    fn the_slot_names_the_rebuilt_desc() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _scope = crate::gc::RuntimeHandleScope::new();
        let _ = crate::object::js_get_global_this();
        unsafe {
            let o = crate::object::js_object_alloc(0, 2);
            crate::object::js_object_set_field_by_name(o, key("sa"), 1.0);
            crate::object::proto_validity::mark_object_as_prototype(o as usize);
            let n = super::node_of(o);
            assert!(!n.is_null(), "no node");
            let d1 = super::desc_of(o);
            assert_eq!(d1, (*n).desc, "the slot does not name the node's desc");
            assert_eq!((*d1).node, n, "the desc does not name its node");
            crate::object::js_object_set_field_by_name(o, key("sb"), 2.0);
            let d2 = super::desc_of(o);
            assert_ne!(d2, d1, "a key add published no fresh desc");
            assert_eq!(d2, (*n).desc, "the slot names a stale desc");
            assert_eq!((*d2).node, n, "the fresh desc does not name its node");
            let (why, keys) = super::test_fresh_own_keys(o);
            if why == 0 {
                assert_eq!(keys.len(), 2, "own keys {keys:?}");
                for &(k, h) in &keys {
                    assert!(super::test_desc_holds(o, k, h), "desc lacks own key {k:#x}");
                }
            }
        }
    }

    fn intrinsic(name: &str) -> *const super::ObjectHeader {
        let v = crate::object::global_this::builtin_prototype_value(name);
        (v.to_bits() & crate::value::POINTER_MASK) as usize as *const _
    }

    /// fn__proto_own: once the realm is sealed, %Function.prototype%'s LIVE
    /// node (no manual mark, no fresh re-list) is listed, linked under
    /// %Object.prototype%'s node, complete to the null link, and answers every
    /// %Object.prototype% key it does not own from %Object.prototype%.
    #[test]
    fn sealed_function_prototype_desc_is_listed() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _scope = crate::gc::RuntimeHandleScope::new();
        let _ = crate::object::js_get_global_this();
        unsafe {
            let (op, fp) = (intrinsic("Object"), intrinsic("Function"));
            let (o_ex, o_node, _, o_bound) =
                super::test_node_view(op).expect("Object.prototype has no node");
            assert!(!o_ex, "Object.prototype node is exotic");
            assert_eq!(o_bound, 0, "Object.prototype desc has a boundary");
            let (f_ex, f_node, f_parent, f_bound) =
                super::test_node_view(fp).expect("Function.prototype has no node");
            assert!(!f_ex, "Function.prototype node is exotic");
            assert_eq!(
                f_parent, o_node,
                "Function.prototype not under Object.prototype"
            );
            assert_eq!(f_bound, 0, "Function.prototype desc has a boundary");
            // Read-only views of the keys: the live descs are what is tested.
            let (_, fkeys) = super::test_fresh_own_keys(fp);
            let (_, okeys) = super::test_fresh_own_keys(op);
            assert!(!okeys.is_empty(), "Object.prototype lists no keys");
            for &(k, h) in &fkeys {
                assert_eq!(super::test_desc_holder(fp, k, h), f_node, "own key {k:#x}");
            }
            for &(k, h) in okeys.iter().filter(|x| !fkeys.iter().any(|f| f.0 == x.0)) {
                assert_eq!(
                    super::test_desc_holder(fp, k, h),
                    o_node,
                    "inherited key {k:#x}"
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "store_desc_tests.rs"]
mod store_desc_tests;

#[cfg(test)]
#[path = "chain_image_tests.rs"]
mod chain_image_tests;

#[cfg(test)]
#[path = "store_clear_tests.rs"]
mod store_clear_tests;
