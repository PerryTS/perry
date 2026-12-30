use super::*;

/// Only 1 means stored. Code 2 asks the collecting exit to resolve the
/// chain, including when a family layout cannot take an ordinary edge.
pub(super) const ADD_DECLINED: i32 = 0;
pub(super) const ADD_ADMITTED: i32 = 1;
pub(super) const ADD_INTERCEPTED: i32 = 2;
/// The add is admitted and its canonical key-add edge is published, but the
/// edge's slot lies past the receiver's inline slots: nothing changed, and
/// the spill growth (an allocation, so not the leaf's) makes the same
/// transition (`perry_store_or_put`). A caller that only tells a store (1)
/// from everything else reads it as a decline.
pub(super) const ADD_GROW: i32 = 3;

/// May the store probe fill hole slot `pos` (an absent key, the key view) of
/// `obj` (record `r`, key list `keys`) in place? That fill is the key's add
/// (`layout_desc::family_add`'s in-order case): the object takes new keys
/// (extensible, no overflow or stable-tombstone record ordering it, no
/// object inherits from it), no key after `pos` in the list is present (the
/// key position is then the insertion order; on a trailing list the slot
/// before `pos` answers it, `layout_desc::fill_out_of_order`), and nothing on the prototype
/// chain intercepts the add ([`chain_add_verdict`]). Any other fill is
/// `[[Set]]`'s (`layout_desc::family_store`). The verdict is an
/// [`ADD_ADMITTED`]-family code. GC leaf.
#[inline(never)]
pub(super) unsafe fn hole_fill_verdict(
    dir: *const u8,
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    keys: *const crate::array::ArrayHeader,
    pos: u32,
    key_bits: u64,
    hash: u64,
) -> i32 {
    let gc = crate::gc::header_from_trusted_user_ptr(obj as *const u8);
    if (*gc)._reserved
        & (crate::gc::OBJ_FLAG_SEALED
            | crate::gc::OBJ_FLAG_NO_EXTEND
            | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES
            // An arguments object's named capacity is not its allocation's:
            // refused here, so the hole test below reads the physical one.
            | crate::gc::OBJ_FLAG_ARGUMENTS)
        != 0
        || (*obj).parent_class_id & crate::object::overflow::SHADOW_BIT != 0
    {
        return ADD_DECLINED;
    }
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if !meta.is_null() && (*meta).flags & crate::object::OBJECT_META_FLAG_IS_PROTOTYPE != 0 {
        return ADD_DECLINED;
    }
    // `[[Set]]` adds a plain data property. A layout whose shape summary
    // names any attributed key leaves the add to `[[Set]]`
    // (`layout_desc::family_add`, which fills only a plain key in place):
    // an attributed key's slot is filled by its definition.
    use crate::object::key_attrs::{
        SUMMARY_ACCESSOR, SUMMARY_NON_CONFIGURABLE, SUMMARY_NON_ENUMERABLE, SUMMARY_NON_WRITABLE,
    };
    if (*r).summary()
        & (SUMMARY_ACCESSOR
            | SUMMARY_NON_WRITABLE
            | SUMMARY_NON_ENUMERABLE
            | SUMMARY_NON_CONFIGURABLE)
        != 0
        || crate::object::layout_desc::fill_out_of_order(
            obj,
            (*r).enum_facts(),
            keys,
            (*r).logical_key_count,
            pos,
            crate::object::object_physical_capacity(obj),
        )
    {
        return ADD_DECLINED;
    }
    chain_add_verdict(dir, obj, r, key_bits, hash)
}

/// May a store site fill the hole at inline slot `slot` of `obj` (record `r`)
/// in place, as the add of the key stored there? The site (`expr/layout_read.rs`,
/// `begin_store`) proved the key a plain writable data key of `r` at that slot
/// whose lane takes the value, read the hole, and stores nowhere else. This is
/// [`hole_fill_verdict`] without the key: it admits only an object with no
/// metadata record, and a chain that intercepts no key but `__proto__`, which
/// no site asks about. 0 leaves the store to the site's call.
///
/// It only reads, so the site may ask again. GC leaf: no allocation, no
/// collection, no user code, no throw.
///
/// # Safety
/// `obj` is a live ordinary-layout object with the record `r`, `slot` one of
/// its inline slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_hole_fill_admits(
    obj: *const ObjectHeader,
    r: *const ShapeRecord,
    slot: u32,
) -> i32 {
    use crate::object::key_attrs::{
        SUMMARY_ACCESSOR, SUMMARY_NON_CONFIGURABLE, SUMMARY_NON_ENUMERABLE, SUMMARY_NON_WRITABLE,
    };
    let gc = crate::gc::header_from_trusted_user_ptr(obj as *const u8);
    if (*gc)._reserved
        & (crate::gc::OBJ_FLAG_FROZEN
            | crate::gc::OBJ_FLAG_SEALED
            | crate::gc::OBJ_FLAG_NO_EXTEND
            | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES
            | crate::gc::OBJ_FLAG_ARGUMENTS
            | crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO)
        != 0
        || (*obj).parent_class_id & crate::object::overflow::SHADOW_BIT != 0
        || !(*r).kind_is(super::super::ShapeObjectKind::Ordinary)
        || (*r).summary()
            & (SUMMARY_ACCESSOR
                | SUMMARY_NON_WRITABLE
                | SUMMARY_NON_ENUMERABLE
                | SUMMARY_NON_CONFIGURABLE)
            != 0
    {
        return 0;
    }
    // No record: no prototype role, no recorded prototype, no overflow.
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    if !crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _)).is_null() {
        return 0;
    }
    let out_of_order = if (*r).enum_facts() & super::super::shapes_store::EF_TRAIL != 0 {
        // Key position `slot` is slot `slot` on a trailing list.
        slot != 0 && *(obj.add(1) as *const u64).add(slot as usize - 1) == crate::value::TAG_HOLE
    } else {
        crate::object::layout_desc::slot_fill_out_of_order(
            obj,
            (*r).keys as usize as *const crate::array::ArrayHeader,
            (*r).logical_key_count,
            slot,
            crate::object::object_physical_capacity(obj),
        )
    };
    if out_of_order {
        return 0;
    }
    if realm_default_link(obj, r) {
        return i32::from(!crate::object::descriptor_state::object_proto_may_intercept_any());
    }
    match prototype_of(super::super::ordinary_dir_addr(), obj, r) {
        Next::End => 1,
        Next::Object(next) => {
            let d = super::chain_glue::desc_of(next);
            i32::from(!d.is_null() && (*d).store_clear)
        }
        Next::Unknown => 0,
    }
}

/// [`hole_fill_verdict`] admits the fill.
#[inline(always)]
pub(super) unsafe fn hole_fill_admitted(
    dir: *const u8,
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    keys: *const crate::array::ArrayHeader,
    pos: u32,
    key_bits: u64,
    hash: u64,
) -> bool {
    hole_fill_verdict(dir, obj, r, keys, pos, key_bits, hash) == ADD_ADMITTED
}

/// The store probe's key add: `obj` (record `r`, an ordinary layout that
/// proves `key_bits` absent, no overflow) takes `key` as a new own data
/// property when its flags let it grow, nothing on its prototype chain
/// intercepts the add ([`chain_admits_add`], from the layout words alone),
/// and the canonical key-add edge from its layout is published with an
/// inline slot for the key (`field_set_by_name::leaf_key_add`): 1. Else,
/// having changed nothing, the add verdict ([`ADD_DECLINED`]: `[[Set]]`
/// adds it; [`ADD_INTERCEPTED`]: resolve the chain at the collecting exit;
/// [`ADD_GROW`]: the edge's slot needs the spill grown).
///
/// GC leaf, like the probe that calls it.
#[inline(never)]
pub(super) unsafe fn probe_add(
    dir: *const u8,
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    key_bits: u64,
    hash: u64,
    bits: u64,
) -> i32 {
    if !crate::value::is_heap_string_bits(key_bits) {
        return ADD_DECLINED;
    }
    let verdict = add_verdict(dir, obj, r, key_bits, hash);
    if verdict != ADD_ADMITTED {
        return verdict;
    }
    // The step on `r`'s own edge; without one, the key-add path as before.
    if crate::object::key_add_edge::step(obj, r, key_bits, hash, bits) {
        return ADD_ADMITTED;
    }
    match crate::object::leaf_key_add_verdict(
        obj,
        (key_bits & POINTER_MASK) as *const crate::StringHeader,
        bits,
    ) {
        crate::object::LeafKeyAdd::Added => ADD_ADMITTED,
        crate::object::LeafKeyAdd::Declined => ADD_DECLINED,
        crate::object::LeafKeyAdd::Capacity => ADD_GROW,
    }
}

/// [`probe_add`]'s proof, for any key word (an atom or a symbol): `obj` may
/// take the key as a new own data property by its flags, its meta and the
/// layouts of its prototype chain, as an add verdict ([`ADD_ADMITTED`]).
/// GC leaf; changes nothing.
pub(super) unsafe fn add_verdict(
    dir: *const u8,
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    key_bits: u64,
    hash: u64,
) -> i32 {
    let gc = crate::gc::header_from_trusted_user_ptr(obj as *const u8);
    if (*gc)._reserved
        & (crate::gc::OBJ_FLAG_SEALED
            | crate::gc::OBJ_FLAG_NO_EXTEND
            | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES
            | crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO)
        != 0
        || (*obj).class_id == crate::object::NATIVE_MODULE_CLASS_ID
    {
        return ADD_DECLINED;
    }
    if crate::object::layout_desc::is_family_object(obj) {
        return ADD_INTERCEPTED;
    }
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if !meta.is_null()
        && ((*meta).elements != 0
            || (*meta).flags
                & (crate::object::OBJECT_META_FLAG_IS_PROTOTYPE
                    | crate::object::meta_flags::OBJECT_META_FLAG_SEALED_INTRINSIC
                    | crate::object::OBJECT_META_FLAG_NATIVE_ALIAS)
                != 0)
    {
        return ADD_DECLINED;
    }
    // The shadow bit (`shadow.rs`) does not refuse the add. The caller
    // proved the object has no overflow (the bit's other meaning), so its
    // layout lists every own key; the add's publication carries the bit and
    // sets it when the new key is a shadow name
    // (`shadow::publish_key_add_word`). A class-id-0 object takes the bit at
    // its first key that names any class member of the program: in a large
    // program that is nearly every zod schema, after `check` or `parse`.
    // An own descriptor on another key does not touch this add: the probe
    // proved `key` absent from a complete own list, and an ordinary object's
    // attributes live in that list (`key_attrs`), so no own descriptor covers
    // it. `OBJ_FLAG_HAS_DESCRIPTORS` is the object-wide, set-only flag; the
    // per-key answer is the key list (zod v4 defines `_zod` non-enumerable,
    // then adds ~60 methods by assignment). A typed array keeps its synthetic
    // attributes elsewhere, and an arguments object's are born with its
    // layout, so both keep the full `[[Set]]`.
    if (*gc)._reserved & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS != 0
        && ((*gc)._reserved & crate::gc::OBJ_FLAG_ARGUMENTS != 0
            || !crate::object::key_attrs::attrs_live_in_keys_of_bits(POINTER_TAG | obj as u64))
    {
        return ADD_DECLINED;
    }
    if object_prototype(dir) == Some(obj as *const ObjectHeader) {
        return ADD_DECLINED;
    }
    chain_add_verdict(dir, obj, r, key_bits, hash)
}

/// [`add_verdict`] admits the add.
#[inline(always)]
pub(super) unsafe fn add_admitted(
    dir: *const u8,
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    key_bits: u64,
    hash: u64,
) -> bool {
    add_verdict(dir, obj, r, key_bits, hash) == ADD_ADMITTED
}

/// [`probe_add`]'s question for the generic store's own key-add lane
/// (`shape_store::try_warm_transition`): may `obj` take `key` (a heap string)
/// as a new own data property, by its layout and the layouts of its
/// prototype chain? `Some(true)`: proven (the key is absent from a complete
/// own list, no overflow, nothing on the chain intercepts); `Some(false)`:
/// proven intercepted (an own or inherited setter or non-writable); `None`:
/// the layouts cannot say.
///
/// # Safety
/// `obj` a live ordinary `ObjectHeader`; `key` a live heap string.
pub(crate) unsafe fn layouts_admit_add(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<bool> {
    let (key_bits, hash) = computed_key(STRING_TAG | key as u64)?;
    let dir = super::super::ordinary_dir_addr();
    let r = record_of(dir, LayoutWord((*obj).parent_class_id));
    if r.is_null() || !(*r).object_kind().is_ordinary_layout() {
        return None;
    }
    // This optional store proof reuses read indexes; deriving one for every
    // growing prefix makes wide key additions quadratic. The caller's
    // shape-chain proof handles cold layouts without materializing an index.
    if (*r).probe == 0 {
        return None;
    }
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if !meta.is_null() && (*meta).overflow != 0 {
        return None;
    }
    if own_position(r, key_bits, hash) != Err(true) {
        return None;
    }
    chain_admits_add(dir, obj, r, key_bits, hash).then_some(true)
}

/// The property-atom hash of `__proto__` (FNV-1a, `key_bytes_hash`).
pub(crate) const PROTO_KEY_HASH: u64 = {
    let bytes = b"__proto__";
    let mut h: u64 = 0xcbf29ce484222325;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x100000001b3);
        i += 1;
    }
    h
};

/// One prototype hop `next` of [`chain_admits_add`]'s walk: `Err(answer)`
/// when `next`'s own layout (or overflow) decides the add (a plain writable
/// data property of the name is shadowed: admitted; an accessor or a
/// non-writable one intercepts), `Ok(record)` to continue at `next`'s
/// [[Prototype]]. GC leaf.
#[inline(always)]
unsafe fn hop_admits_add(
    dir: *const u8,
    next: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> Result<*mut ShapeRecord, bool> {
    let w = (*next).parent_class_id;
    // An unwritten `%Object.prototype%` ends the chain, and its one
    // accessor is `__proto__` (a key of that hash takes the walk).
    if hash != PROTO_KEY_HASH
        && w < crate::object::layout_desc::UNSHADOWED_WORD_END
        && object_prototype(dir) == Some(next)
    {
        return Err(true);
    }
    let rn = record_of(dir, LayoutWord(w));
    if rn.is_null() {
        return Err(false);
    }
    // A host object's own properties are its host's answer: [[Set]] through
    // a NativeHost prototype is the host's internal method, so neither its
    // list nor its overflow decides the add (the read walks decline it by its
    // probe word, `positional_layout`).
    #[cfg(feature = "native-host-objects")]
    if (*rn).kind_is(super::super::ShapeObjectKind::NativeHost) {
        return Err(false);
    }
    // A layout that holds no accessor, no non-writable and no private
    // key cannot intercept the add whatever it holds (a plain writable
    // data property of the name is shadowed by it): its key list is not
    // asked. Its overflow, below, still is.
    let blocks = (*rn).summary()
        & (crate::object::key_attrs::SUMMARY_BLOCKS_STORE
            | crate::object::key_attrs::SUMMARY_PRIVATE)
        != 0;
    match if blocks {
        own_position(rn, key_bits, hash)
    } else {
        Err(true)
    } {
        Ok(pos) => {
            let keys = (*rn).keys as usize as *const crate::array::ArrayHeader;
            let entry = crate::object::key_attrs::keys_entry(keys, pos);
            if !crate::object::key_attrs::entry_is_plain_writable_data(entry) {
                return Err(false);
            }
            if value_at(next, rn, pos).to_bits() != TAG_HOLE {
                return Err(true);
            }
        }
        Err(false) => return Err(false),
        Err(true) => {}
    }
    if w & crate::object::overflow::SHADOW_BIT != 0 {
        // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(next as *mut _));
        if !meta.is_null() && (*meta).overflow != 0 {
            let t = (*meta).overflow as usize as *const crate::object::overflow::Table;
            if let Some(i) = crate::object::overflow::find_hashed(t, key_bits, hash) {
                return Err(crate::object::key_attrs::entry_is_plain_writable_data(
                    *crate::object::overflow::attrs_at(t, i) as u8,
                ));
            }
        }
    }
    Ok(rn)
}

/// Does `obj`'s prototype chain let `[[Set]]` add `key` as an own data
/// property of `obj` (record `r`)? No accessor and no non-writable property
/// of that name on any prototype before one that holds it as plain writable
/// data (which the add shadows), proved from the layouts: [`ADD_ADMITTED`].
/// [`ADD_INTERCEPTED`] when the desc names the nearest holder as an accessor
/// or non-writable data; [`ADD_DECLINED`] whenever the layouts cannot prove
/// it. GC leaf.
///
/// The realm-default answer is in line at each caller (no frame of its own);
/// every other chain is [`chain_add_walk`]'s.
#[inline(always)]
pub(super) unsafe fn chain_add_verdict(
    dir: *const u8,
    obj: *const ObjectHeader,
    r: *const ShapeRecord,
    key_bits: u64,
    hash: u64,
) -> i32 {
    // A receiver on the realm-default link: its chain is `%Object.prototype%`
    // alone, and that link's authority answers every key but `__proto__`
    // (as in the `Next::Unknown` arm below and `table_add_admitted`): a
    // sealed or unmaterialized intrinsic blocks no add (DEC 250 locks it).
    if hash != PROTO_KEY_HASH
        && walks_from(obj, r)
        && realm_default_link(obj, r)
        && !crate::object::descriptor_state::object_proto_may_intercept_any()
    {
        return ADD_ADMITTED;
    }
    chain_add_walk(dir, obj, r, key_bits, hash)
}

/// [`chain_add_verdict`] past its realm-default answer: the receiver's
/// prototype chain, from its desc or hop by hop. GC leaf.
#[inline(never)]
unsafe fn chain_add_walk(
    dir: *const u8,
    obj: *const ObjectHeader,
    r: *const ShapeRecord,
    key_bits: u64,
    hash: u64,
) -> i32 {
    if !walks_from(obj, r) {
        return ADD_DECLINED;
    }
    let next = match prototype_of(dir, obj, r) {
        Next::Object(p) => p,
        Next::End => return ADD_ADMITTED,
        // The realm-default link before `%Object.prototype%`'s address is
        // memoized (the probe's cell): the generic store's authority for
        // that link answers (`descriptor_state::layout_store_may_intercept`
        // on a realm-default record), without its per-key read.
        Next::Unknown => {
            return i32::from(
                hash != PROTO_KEY_HASH
                    && realm_default_link(obj, r)
                    && !crate::object::descriptor_state::object_proto_may_intercept_any(),
            );
        }
    };
    // ChainDesc: one exact lookup in the first prototype's descriptor; what
    // it does not settle continues in the hop loop at the hop it names.
    let d = super::chain_glue::desc_of(next);
    if !d.is_null() {
        use super::chain_glue::StoreAnswer;
        // Nothing on this chain intercepts a key other than `__proto__`
        // (`ChainDesc::store_clear`): the add is admitted without a lookup.
        if hash != PROTO_KEY_HASH && (*d).store_clear {
            return ADD_ADMITTED;
        }
        return match super::chain_glue::store_answer(dir, next, d, key_bits, hash) {
            StoreAnswer::Add => ADD_ADMITTED,
            StoreAnswer::Reject | StoreAnswer::Setter(_) => ADD_INTERCEPTED,
            StoreAnswer::Walk(h) => i32::from(chain_admits_from(dir, h, key_bits, hash)),
        };
    }
    i32::from(chain_admits_from(dir, next, key_bits, hash))
}

/// [`chain_add_verdict`] admits the add.
#[inline(always)]
pub(super) unsafe fn chain_admits_add(
    dir: *const u8,
    obj: *const ObjectHeader,
    r: *const ShapeRecord,
    key_bits: u64,
    hash: u64,
) -> bool {
    chain_add_verdict(dir, obj, r, key_bits, hash) == ADD_ADMITTED
}

/// [`chain_add_verdict`]'s hop loop from prototype hop `next`: each hop's own
/// layout ([`hop_admits_add`]), then its link. GC leaf.
#[inline(never)]
unsafe fn chain_admits_from(
    dir: *const u8,
    mut next: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> bool {
    for _ in 0..MAX_HOPS {
        let rc = match hop_admits_add(dir, next, key_bits, hash) {
            Ok(rn) => rn,
            Err(answer) => return answer,
        };
        let cur = next;
        if !walks_from(cur, rc) {
            return false;
        }
        next = match prototype_of(dir, cur, rc) {
            Next::Object(p) => p,
            Next::End => return true,
            Next::Unknown => {
                return hash != PROTO_KEY_HASH
                    && realm_default_link(cur, rc)
                    && !crate::object::descriptor_state::object_proto_may_intercept_any();
            }
        };
    }
    false
}

/// What a function object's own data put of `key` may do, from the layouts
/// alone (GPP4: a function's own keys are its bag's layout, which is its
/// keyed Function shape's key list).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FunctionPut {
    /// `key` is an own data property the put may overwrite in place.
    Overwrite,
    /// `key` is absent from the complete own list, and (for `[[Set]]`)
    /// nothing on the function's chain intercepts the add.
    Add,
    /// The layouts cannot say: the general put runs.
    Decline,
}

/// [`FunctionPut`] for the function whose bag is `bag` (non-null) and whose
/// [[Prototype]] is `link` (`TAG_NULL` or the prototype's pointer bits, read
/// from the function's shape), for the interned key `key`. `define` is
/// CreateDataProperty (the chain is never asked; an existing key must carry
/// default attributes), else `[[Set]]` (an existing key must be writable
/// data; an absent key needs the chain's admission, [`chain_admits_add`]
/// starting at `link`). GC leaf: reads layouts and slots only.
///
/// # Safety
/// `bag` is a live function bag; `key` a live interned heap string.
pub(crate) unsafe fn function_put_plan(
    bag: *const ObjectHeader,
    link: u64,
    key: *const crate::StringHeader,
    define: bool,
) -> FunctionPut {
    let Some((key_bits, hash)) = computed_key(STRING_TAG | key as u64) else {
        return FunctionPut::Decline;
    };
    let dir = super::super::ordinary_dir_addr();
    let w = (*bag).parent_class_id;
    // An overflow holds keys the layout does not list.
    if w & crate::object::overflow::SHADOW_BIT != 0 {
        return FunctionPut::Decline;
    }
    let r = record_of(dir, LayoutWord(w));
    if r.is_null() || !(*r).object_kind().is_ordinary_layout() || (*r).hole_count != 0 {
        return FunctionPut::Decline;
    }
    match own_position(r, key_bits, hash) {
        Ok(pos) => {
            let keys = (*r).keys as usize as *const crate::array::ArrayHeader;
            let entry = crate::object::key_attrs::keys_entry(keys, pos);
            let admitted = if define {
                entry == 0
            } else {
                crate::object::key_attrs::entry_is_plain_writable_data(entry)
            };
            if admitted && value_at(bag, r, pos).to_bits() != TAG_HOLE {
                FunctionPut::Overwrite
            } else {
                FunctionPut::Decline
            }
        }
        Err(false) => FunctionPut::Decline,
        Err(true) if define || link_admits_add(dir, link, key_bits, hash) => FunctionPut::Add,
        Err(true) => FunctionPut::Decline,
    }
}

/// [`chain_admits_add`] for a receiver that is not an ordinary object (a
/// function), from its [[Prototype]] `link`: `TAG_NULL` ends the chain, an
/// ordinary object is the walk's first hop. GC leaf.
unsafe fn link_admits_add(dir: *const u8, link: u64, key_bits: u64, hash: u64) -> bool {
    if link == crate::value::TAG_NULL {
        return true;
    }
    if link & TAG_MASK != POINTER_TAG
        || ((link & POINTER_MASK) as usize) < perry_abi::RECEIVER_HANDLE_FLOOR
    {
        return false;
    }
    let next = (link & POINTER_MASK) as *const ObjectHeader;
    let header = crate::gc::header_from_trusted_user_ptr(next.cast());
    if (*header).obj_type != crate::gc::GC_TYPE_OBJECT
        || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return false;
    }
    match hop_admits_add(dir, next, key_bits, hash) {
        Ok(rn) => chain_admits_add(dir, next, rn, key_bits, hash),
        Err(answer) => answer,
    }
}

/// May `[[Set]]` add the interned key `key` to a function whose
/// [[Prototype]] is `link` and which has no own key of that name
/// ([`link_admits_add`])? GC leaf.
///
/// # Safety
/// `key` is a live interned heap string; `link` is `TAG_NULL` or live.
pub(crate) unsafe fn function_link_admits_add(link: u64, key: *const crate::StringHeader) -> bool {
    let Some((key_bits, hash)) = computed_key(STRING_TAG | key as u64) else {
        return false;
    };
    link_admits_add(super::super::ordinary_dir_addr(), link, key_bits, hash)
}

/// [`function_link_admits_add`] for a symbol key (`symbol_bits`, a symbol
/// value) added to an object whose [[Prototype]] is `link`, keyed as
/// [`super::symbol_store`] keys it. GC leaf.
///
/// # Safety
/// `symbol_bits` is a live symbol value; `link` is `TAG_NULL` or live.
pub(crate) unsafe fn symbol_link_admits_add(link: u64, symbol_bits: u64) -> bool {
    let symbol = (symbol_bits & POINTER_MASK) as *const crate::symbol::SymbolHeader;
    link_admits_add(
        super::super::ordinary_dir_addr(),
        link,
        symbol_bits,
        (*symbol).id,
    )
}

#[cfg(test)]
#[path = "../layout_probe_write_tests.rs"]
mod tests;
