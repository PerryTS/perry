//! The probe's presence mode: `in`, `Object.hasOwn`, `hasOwnProperty`.
use super::*;

/// Whether `probe_has` must leave a layout accessor entry of `cur` to the
/// overflow probe: only an object with an overflow keeps its attributes (and
/// a deleted accessor's tombstone) there. The shadow bit's absence proves no
/// overflow (`LAYOUT_SHADOW_BIT`); a shadowed object without a table still
/// answers from the layout. Out of line so the data-entry path of
/// `probe_has` keeps its register shape.
#[cold]
#[inline(never)]
unsafe fn accessor_defers_to_overflow(cur: *const ObjectHeader) -> bool {
    (*cur).parent_class_id & crate::object::overflow::SHADOW_BIT != 0
        && crate::object::overflow::has_overflow(cur)
}

/// The probe's presence mode (`in`, `Object.hasOwn`,
/// `hasOwnProperty`): `1` when `key` is present on the object at `obj_bits`
/// (own, or along its prototype chain unless `own_only`), `0` when the
/// layouts prove it absent, `-1` when the probe cannot answer (an exotic
/// receiver, an index-like or uninterned key, a builtin prototype's unlisted
/// names, an unknown prototype). A hole slot is an absent key (the key view);
/// an accessor is present. GC leaf.
///
/// Own-only presence and chain presence are two instances
/// ([`probe_has_impl`]): every caller passes a literal, so this folds to one
/// call, and the own-only instance carries no prototype hop.
///
/// # Safety
/// `obj_bits` and `key_bits` any NaN-boxed values.
#[inline(always)]
pub(crate) unsafe fn probe_has(obj_bits: u64, key_bits: u64, own_only: bool) -> i32 {
    if own_only {
        probe_has_impl::<true>(obj_bits, key_bits)
    } else {
        probe_has_impl::<false>(obj_bits, key_bits)
    }
}

/// [`probe_has`] for one `OWN_ONLY`.
unsafe fn probe_has_impl<const OWN_ONLY: bool>(obj_bits: u64, key_bits: u64) -> i32 {
    if obj_bits & TAG_MASK != POINTER_TAG {
        return -1;
    }
    let payload = (obj_bits & POINTER_MASK) as usize;
    if payload < perry_abi::RECEIVER_HANDLE_FLOOR {
        return -1;
    }
    // A text no atom names is compared by text where a list has one, so a miss
    // proves absence for it too, but for the names `unnamed_text_key` refuses.
    let (key, hash, exact) = match computed_key(key_bits) {
        Some((k, h)) => (k, h, true),
        None if let Some((k, h)) = computed::unnamed_text_key(key_bits) => (k, h, true),
        None if crate::value::is_heap_string_bits(key_bits) => {
            let s = (key_bits & POINTER_MASK) as *const crate::StringHeader;
            let text =
                std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize);
            if index_like(text) {
                return -1;
            }
            (
                key_bits,
                crate::object::key_bytes_hash(text.as_ptr(), text.len()),
                false,
            )
        }
        None => return -1,
    };
    let dir = super::super::ordinary_dir_addr();
    // The keyed read's own-slot arm, asked for presence; a family record's
    // own absence answers has-own (an exact key: the record lists every own
    // key), and `in` walks on.
    if exact {
        let obj = payload as *const ObjectHeader;
        match computed::own_slot_holds(dir, obj, key) {
            computed::OwnSlot::Holds => return 1,
            computed::OwnSlot::NoRecord
                if crate::closure::shape::is_own_family_word((*obj).parent_class_id) =>
            {
                match super::own_store::family_own_presence(dir, obj, key, hash) {
                    computed::Presence::Present => return 1,
                    computed::Presence::Absent if OWN_ONLY => return 0,
                    _ => {}
                }
            }
            computed::OwnSlot::NoRecord | computed::OwnSlot::Unknown => {}
        }
    }
    probe_has_walk_in::<OWN_ONLY>(dir, payload, key, hash, exact)
}

/// [`probe_has`]'s presence walk for the resolved key `key` (its hash
/// `hash`; `exact` when it is the key's atom or symbol, so that a miss
/// proves absence) from the object at `payload`. Inlined into its two
/// callers ([`probe_has`] and the `in` operator's miss arm), so a miss pays
/// one frame, not two.
#[inline(always)]
pub(crate) unsafe fn probe_has_walk(
    dir: *const u8,
    payload: usize,
    key: u64,
    hash: u64,
    exact: bool,
    own_only: bool,
) -> i32 {
    if own_only {
        probe_has_walk_in::<true>(dir, payload, key, hash, exact)
    } else {
        probe_has_walk_in::<false>(dir, payload, key, hash, exact)
    }
}

/// [`probe_has_walk_in`] at `cur`, a function object with no ordinary
/// record: on an own family word, a compiled body's or a bound function's
/// record lists every own key, its identity is the next hop (the chain
/// continues there); off one, a compiled body whose own keys moved to its
/// bag, a built-in or a class function object answers by its store
/// ([`store_walk`], [`builtin_walk`], [`class_walk`]); else (a record
/// that cannot say) the complete operation answers.
#[cold]
#[inline(never)]
unsafe fn family_walk<const OWN_ONLY: bool>(
    dir: *const u8,
    cur: *const ObjectHeader,
    key: u64,
    hash: u64,
    exact: bool,
) -> i32 {
    if !crate::closure::shape::is_own_family_word((*cur).parent_class_id) {
        return store_walk::<OWN_ONLY>(dir, cur, key, hash, exact);
    }
    let absent = if exact { 0 } else { -1 };
    let Some(c) = super::own_store::own_family_closure(cur) else {
        return -1;
    };
    match super::own_store::family_has_own(dir, c, key, hash) {
        Ok(true) => return 1,
        Ok(false) => {}
        Err(()) => return -1,
    }
    if OWN_ONLY {
        return absent;
    }
    let proto = match super::own_store::family_prototype(dir, c) {
        Some(proto) => proto,
        // Not born yet: past it by its declared layout, or decline.
        None => match super::own_store::family_past_unborn(dir, c, key, hash) {
            Some(super::own_store::Past::At(p)) => p,
            Some(super::own_store::Past::End) => return absent,
            None => return -1,
        },
    };
    walk_past_function(dir, proto, key, hash, exact)
}

/// `key in obj` past an own absence that the family record of `obj_bits`
/// (a function object on its own family word, [`own_store::family_own_presence`])
/// proved for the resolved key `key` (hash `hash`): [`family_walk`]'s chain
/// half, from the record's [[Prototype]], born or not yet. The answers of
/// [`probe_has`]: 1 present, 0 absent, -1 the complete operation answers.
///
/// # Safety
/// `obj_bits` a pointer above the handle floor; `key` and `hash` as
/// `keyed_presence_key` resolved them.
#[inline(always)]
pub(crate) unsafe fn family_in_chain(obj_bits: u64, key: u64, hash: u64) -> i32 {
    let dir = super::super::ordinary_dir_addr();
    let cur = (obj_bits & POINTER_MASK) as usize as *const ObjectHeader;
    let Some(c) = super::own_store::own_family_closure(cur) else {
        return -1;
    };
    let proto = match super::own_store::family_prototype(dir, c) {
        Some(proto) => proto,
        None => match super::own_store::family_past_unborn(dir, c, key, hash) {
            Some(super::own_store::Past::At(p)) => p,
            Some(super::own_store::Past::End) => return 0,
            None => return -1,
        },
    };
    walk_past_function(dir, proto, key, hash, true)
}

/// [`computed::no_record_store_has`]: [`store_walk`] for an exact key.
///
/// # Safety
/// As [`store_walk`].
#[inline(always)]
pub(super) unsafe fn store_has<const OWN_ONLY: bool>(
    dir: *const u8,
    cur: *const ObjectHeader,
    key: u64,
    hash: u64,
) -> i32 {
    store_walk::<OWN_ONLY>(dir, cur, key, hash, true)
}

/// [`family_walk`] off a family word: a compiled body's function object on
/// a described Function shape with a bag answers by its store
/// ([`super::own_store::store_has_own`]: the bag's keys and the `prototype`
/// its slot holds), and its shape's identity is the next hop; a built-in
/// body answers by [`builtin_walk`]; anything else (another exotic,
/// FunctionDictionary) leaves it to the complete operation.
#[cold]
#[inline(never)]
unsafe fn store_walk<const OWN_ONLY: bool>(
    dir: *const u8,
    cur: *const ObjectHeader,
    key: u64,
    hash: u64,
    exact: bool,
) -> i32 {
    // A runtime body (no compiled code) is a class function object's or a
    // built-in function object's: its own walk, chosen before this one sets
    // up its frame. `cur` is a closure with a body (`maybe_store_closure`).
    let info = (*cur.cast::<crate::closure::ClosureHeader>()).info;
    if (*info).flags & crate::codegen_abi::FN_COMPILED_BODY == 0 {
        if crate::closure::shape::is_class_info(info) {
            return class_walk::<OWN_ONLY>(dir, cur, key, hash, exact);
        }
        return builtin_walk::<OWN_ONLY>(dir, cur, key, hash, exact);
    }
    let absent = if exact { 0 } else { -1 };
    let Some(c) = super::own_store::described_store_closure(cur) else {
        return -1;
    };
    match super::own_store::store_has_own(dir, c, key, hash) {
        Ok(true) => return 1,
        Ok(false) => {}
        Err(()) => return -1,
    }
    if OWN_ONLY {
        return absent;
    }
    let proto = match super::own_store::store_next(dir, c, key, hash) {
        Some(super::own_store::Past::At(p)) => p,
        Some(super::own_store::Past::End) => return absent,
        None => return -1,
    };
    walk_past_function(dir, proto, key, hash, exact)
}

/// [`store_walk`] for a function object that is no compiled store closure:
/// a built-in function object (ECMA-262 clause 18: its store holds
/// `length`, `name`, a constructor's `prototype` and its statics) answers by
/// its store ([`super::own_store::builtin_store_closure`]) and its
/// [[Prototype]] is the next hop ([`super::own_store::builtin_next`]);
/// anything else (a bound function, a compiled body on FunctionDictionary,
/// a built-in with a state record) leaves it to the complete operation.
#[cold]
#[inline(never)]
unsafe fn builtin_walk<const OWN_ONLY: bool>(
    dir: *const u8,
    cur: *const ObjectHeader,
    key: u64,
    hash: u64,
    exact: bool,
) -> i32 {
    let absent = if exact { 0 } else { -1 };
    let Some(c) = super::own_store::builtin_store_closure(cur) else {
        return -1;
    };
    match super::own_store::store_has_own(dir, c, key, hash) {
        Ok(true) => return 1,
        Ok(false) => {
            if super::own_store::builtin_prototype_undecided(c, hash) {
                return -1;
            }
        }
        Err(()) => return -1,
    }
    if OWN_ONLY {
        return absent;
    }
    let proto = match super::own_store::builtin_next(dir, c, key, hash) {
        Some(super::own_store::Past::At(p)) => p,
        Some(super::own_store::Past::End) => return absent,
        None => return -1,
    };
    walk_past_function(dir, proto, key, hash, exact)
}

/// [`store_walk`] for a class function object: its own string keys are its
/// store's ([`super::own_store::class_has_own`]) and its [[Prototype]] is
/// its parent capture ([`super::own_store::class_next`]: a parent class, a
/// built-in constructor, `%Function.prototype%`, or `null`); a native class
/// or one whose mint is running leaves it to the complete operation.
#[cold]
#[inline(never)]
unsafe fn class_walk<const OWN_ONLY: bool>(
    dir: *const u8,
    cur: *const ObjectHeader,
    key: u64,
    hash: u64,
    exact: bool,
) -> i32 {
    let absent = if exact { 0 } else { -1 };
    let Some(c) = super::own_store::class_store_closure(cur.cast()) else {
        return -1;
    };
    match super::own_store::class_has_own(dir, c, key, hash) {
        Ok(true) => return 1,
        Ok(false) => {}
        Err(()) => return -1,
    }
    if OWN_ONLY {
        return absent;
    }
    let proto = match super::own_store::class_next(c) {
        Some(super::own_store::Past::At(p)) => p,
        Some(super::own_store::Past::End) => return absent,
        None => return -1,
    };
    walk_past_function(dir, proto, key, hash, exact)
}

/// The presence walk past a function receiver that lacks the key as own,
/// from `proto`, its [[Prototype]]: by the hop's chain descriptor or the
/// ordinary walk.
#[inline(always)]
unsafe fn walk_past_function(
    dir: *const u8,
    proto: *const ObjectHeader,
    key: u64,
    hash: u64,
    exact: bool,
) -> i32 {
    let absent = if exact { 0 } else { -1 };
    if exact && crate::value::is_heap_string_bits(key) {
        let desc = super::chain_glue::desc_of(proto);
        if !desc.is_null() {
            return super::chain_glue::has(dir, proto, desc, key, hash, absent);
        }
    }
    probe_has_walk_in::<false>(dir, proto as usize, key, hash, exact)
}

/// [`probe_has_walk`] for one `OWN_ONLY`: the own-only instance answers at
/// the receiver and has no prototype hop, so none of the chain arms (the
/// link, the descriptor lookup) lives in its code.
#[inline(always)]
unsafe fn probe_has_walk_in<const OWN_ONLY: bool>(
    dir: *const u8,
    payload: usize,
    key: u64,
    hash: u64,
    exact: bool,
) -> i32 {
    let absent = if exact { 0 } else { -1 };
    let mut cur = payload as *const ObjectHeader;
    for _ in 0..MAX_HOPS {
        if (*cur).class_id == crate::object::deferred_namespace::DEFERRED_NAMESPACE_CLASS_ID {
            return -1;
        }
        let w = (*cur).parent_class_id;
        let r = record_of(dir, LayoutWord(w));
        if r.is_null() {
            // A compiled body's or a bound function object on its family
            // word: its own walk, out of line so the ordinary walk keeps its
            // registers.
            // A compiled body's function object whose own keys moved to its
            // bag (a keyed Function shape) takes the same call, after the
            // family word missed: its store's walk.
            if crate::closure::shape::is_own_family_word(w)
                || super::own_store::maybe_store_closure(cur)
            {
                return family_walk::<OWN_ONLY>(dir, cur, key, hash, exact);
            }
            return -1;
        }
        match own_position(r, key, hash) {
            Ok(pos) => {
                let keys = (*r).keys as usize as *const crate::array::ArrayHeader;
                let entry = crate::object::key_attrs::keys_entry(keys, pos);
                // A private name shares its spelling with a public key; the
                // complete operation tells them apart.
                if entry & crate::object::key_attrs::ENTRY_PRIVATE != 0 {
                    return -1;
                }
                // The attributes of an object with an overflow live in its
                // entries, not in its layout (`overflow::set_entry_attrs`),
                // and a deleted accessor leaves only its tombstone there: the
                // layout's accessor entry answers only when there is no
                // overflow, else the overflow probe below does.
                if entry & crate::object::key_attrs::ENTRY_ACCESSOR_MASK != 0 {
                    if !accessor_defers_to_overflow(cur) {
                        return 1;
                    }
                } else {
                    let slot = crate::object::key_attrs::key_storage_slot(keys, pos);
                    let v = if slot < (*r).live_inline_slot_count {
                        *((cur as *const u8)
                            .add(std::mem::size_of::<ObjectHeader>() + slot as usize * 8)
                            as *const u64)
                    } else {
                        crate::object::spill::spill_get_present(cur as usize, slot as usize)
                            .unwrap_or(TAG_HOLE)
                    };
                    if v != TAG_HOLE {
                        return 1;
                    }
                }
                // A hole slot: the key is absent here; a re-add lives in the
                // overflow.
            }
            Err(false) => return -1,
            // A class prototype's symbol-keyed members are shaped keys of its
            // list (`install_prototype_symbol_member` defines each one on the
            // prototype as its ClassBody evaluation names it), so its list
            // proves a symbol absent like any other key.
            Err(true) => {}
        }
        if w & crate::object::overflow::SHADOW_BIT != 0 {
            // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
            let meta = crate::meta_read!(crate::meta_obj_runtime_born!(cur as *mut _));
            if !meta.is_null() && (*meta).overflow != 0 {
                let t = (*meta).overflow as usize as *const crate::object::overflow::Table;
                if let Some(i) = crate::object::overflow::find_hashed(t, key, hash) {
                    return if *crate::object::overflow::attrs_at(t, i) as u8
                        & crate::object::key_attrs::ENTRY_PRIVATE
                        != 0
                    {
                        -1
                    } else {
                        1
                    };
                }
            }
        }
        // Absence on `cur` is proven only by a layout that lists every own
        // key (the builtin prototypes are static layouts).
        if !walks_from(cur, r) {
            return -1;
        }
        if OWN_ONLY {
            // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
            // An Array subclass's elements store holds its own index keys and
            // `length`, which no key list names.
            let meta = crate::meta_read!(crate::meta_obj_runtime_born!(cur as *mut _));
            if !meta.is_null() && (*meta).elements != 0 {
                return -1;
            }
            return absent;
        }
        cur = match prototype_of(dir, cur, r) {
            Next::Object(p) => p,
            Next::End => return absent,
            // An `%Object.prototype%` not born yet that will not list the key.
            Next::Unknown
                if super::own_store::past_object_default(dir, cur, r, key, hash).to_bits()
                    != TAG_HOLE =>
            {
                return absent;
            }
            Next::Unknown => return -1,
        };
        // ChainDesc: an exact string key's presence at and above a marked
        // prototype is one lookup in its descriptor. A symbol keeps the walk.
        if exact && crate::value::is_heap_string_bits(key) {
            let desc = super::chain_glue::desc_of(cur);
            if !desc.is_null() {
                return super::chain_glue::has(dir, cur, desc, key, hash, absent);
            }
        }
    }
    -1
}

/// [`probe_has_walk`] from the prototype hop `from` (a descriptor's holder or
/// boundary), out of line for [`super::chain_glue::has`].
#[inline(never)]
pub(super) unsafe fn probe_has_walk_from(
    dir: *const u8,
    from: *const ObjectHeader,
    key: u64,
    hash: u64,
) -> i32 {
    probe_has_walk_in::<false>(dir, from as usize, key, hash, true)
}
