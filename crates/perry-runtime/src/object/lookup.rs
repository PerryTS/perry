//! The property lookup that finishes: one walk over an object and its
//! prototypes, by each layout's own facts ([`own`], [`next`]), and the read
//! that calls the getter it finds ([`get`]).
//!
//! The walk is a leaf: it allocates nothing and runs no user code. What it
//! cannot decide is [`Own::Other`] / [`Step::Other`]: a receiver or a
//! prototype whose keys are not exactly its list and overflow, or a link that
//! names no heap object. The reduced complete read answers those.
use super::inherited::READ_BEYOND_LIST;
use super::*;

/// A property key as the layouts hold it: a property atom (STRING-tagged) or
/// a symbol, or a text no atom names ([`computed::unnamed_text_key`]), and its hash.
#[derive(Clone, Copy)]
pub(crate) struct Key {
    pub(crate) bits: u64,
    pub(crate) hash: u64,
}

impl Key {
    /// # Safety
    /// `atom` is a live property atom.
    #[inline(always)]
    pub(crate) unsafe fn of_atom(atom: *const crate::StringHeader) -> Key {
        Key {
            bits: STRING_TAG | atom as u64,
            hash: crate::string::property_atom_hash(atom),
        }
    }

    /// [`Key::of_value`] for a key value that is its own word already: an atom
    /// or a symbol. A text whose atom the site's probe has just looked for is
    /// not looked up again.
    ///
    /// # Safety
    /// `bits` is a live value.
    #[inline]
    pub(crate) unsafe fn of_named(bits: u64) -> Option<Key> {
        if crate::value::is_heap_string_bits(bits) {
            let s = (bits & POINTER_MASK) as *const crate::StringHeader;
            if s.is_null() || !crate::string::is_property_atom(s) {
                return None;
            }
        } else if bits & TAG_MASK != POINTER_TAG {
            return None;
        }
        Key::of_value(bits)
    }

    /// The key a run-time key value names, when it has an atom and is no
    /// array index text ([`computed_key`]).
    ///
    /// # Safety
    /// `bits` is a live value.
    #[inline]
    pub(crate) unsafe fn of_value(bits: u64) -> Option<Key> {
        computed_key(bits).map(|(bits, hash)| Key { bits, hash })
    }
}

/// What an object's own keys say about a key.
pub(crate) enum Own {
    /// The data value.
    Value(u64),
    /// The accessor's pair word (`accessor_pair::getter_half_of_value`).
    Pair(u64),
    /// No such key. Not the same answer as a stored `undefined`.
    Absent,
    /// The complete read decides.
    Other,
}

/// Where the walk goes from an object that lacks the key.
enum Step {
    Object(*const ObjectHeader),
    End,
    Other,
}

/// The own `key` of the prototype `obj` ([`own_in`]). One that reads beyond
/// its list declines before the list is asked.
unsafe fn own(dir: *const u8, obj: *const ObjectHeader, key: Key) -> Own {
    let r = record_of(dir, LayoutWord((*obj).parent_class_id));
    if r.is_null() || !(*r).present() || reads_beyond_list(obj) {
        return Own::Other;
    }
    own_in(obj, r, key)
}

/// Has `obj` own keys that neither its list nor its overflow holds?
#[inline(always)]
unsafe fn reads_beyond_list(obj: *const ObjectHeader) -> bool {
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    !meta.is_null() && ((*meta).flags & READ_BEYOND_LIST != 0 || (*meta).elements != 0)
}

/// What the overflow of `obj` says about `key`; `None` without an overflow or
/// an entry of that key.
#[inline(always)]
unsafe fn overflow_own(obj: *const ObjectHeader, key: Key) -> Option<Own> {
    if (*obj).parent_class_id & crate::object::overflow::SHADOW_BIT == 0 {
        return None;
    }
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if meta.is_null() || (*meta).overflow == 0 {
        return None;
    }
    let t = (*meta).overflow as usize as *const crate::object::overflow::Table;
    let i = crate::object::overflow::find_hashed(t, key.bits, key.hash)?;
    let accessor = *crate::object::overflow::attrs_at(t, i) as u8
        & crate::object::key_attrs::ENTRY_ACCESSOR_MASK
        != 0;
    Some(match crate::object::overflow::get_from_probe(t, obj, i) {
        Some(pair) if accessor => Own::Pair(pair),
        Some(v) if v != TAG_HOLE => Own::Value(v),
        _ => Own::Other,
    })
}

/// `obj`'s own `key`, for an object with the present ordinary record `r`: its
/// list, then (shadow bit) its overflow. A key whose slot holds the hole is
/// absent from the list. An object whose keys are not all in its list and
/// overflow answers a key it lists and nothing about one it does not.
#[inline(always)]
unsafe fn own_in(obj: *const ObjectHeader, r: *mut ShapeRecord, key: Key) -> Own {
    if (*obj).class_id == crate::object::deferred_namespace::DEFERRED_NAMESPACE_CLASS_ID {
        return Own::Other;
    }
    // An Array subclass instance serves `length` beside its list.
    if key.hash == LENGTH_HASH
        && (*obj).class_id != 0
        && crate::array::is_array_subclass_class_id((*obj).class_id)
    {
        return Own::Other;
    }
    // A list that is not positional is not read here. A list word that is
    // neither string nor symbol equals no key, so a miss is absence with or
    // without `PROBE_ATOMS`.
    let pw = probe_word(r);
    if pw == 0 || pw & PROBE_DECLINE != 0 {
        return Own::Other;
    }
    if let Ok((pos, pair)) = own_entry(r, key.bits, key.hash) {
        if pair != NO_PAIR || !plain_data_at(r, pos) {
            // The attributes of an object with an overflow live in its entries.
            if let Some(own) = overflow_own(obj, key) {
                return own;
            }
            // A private entry has no pair to read: the private read's.
            return accessor_in(obj, r, pos, pair).map_or(Own::Other, Own::Pair);
        }
        let v = value_at(obj, r, pos).to_bits();
        if v != TAG_HOLE {
            return Own::Value(v);
        }
    }
    if reads_beyond_list(obj) {
        return Own::Other;
    }
    if let Some(own) = overflow_own(obj, key) {
        return own;
    }
    let kind = (*r).object_kind();
    if kind == super::super::ShapeObjectKind::Ordinary || listed(obj, kind) {
        Own::Absent
    } else {
        Own::Other
    }
}

/// `obj`'s [[Prototype]], for an object that [`own`] answered `Absent`.
unsafe fn next(dir: *const u8, obj: *const ObjectHeader, key: Key) -> Step {
    let r = record_of(dir, LayoutWord((*obj).parent_class_id));
    match prototype_of(dir, obj, r) {
        Next::Object(p) => Step::Object(p),
        Next::End => Step::End,
        // An `%Object.prototype%` not born yet that will not list the key.
        Next::Unknown
            if own_store::past_object_default(dir, obj, r, key.bits, key.hash).to_bits()
                != TAG_HOLE =>
        {
            Step::End
        }
        Next::Unknown => Step::Other,
    }
}

/// The first holder of `key` on `obj` and its prototypes, without running
/// anything. `Absent`: the whole chain proves it. An ordinary chain is no
/// cycle, so the walk has no hop bound.
///
/// # Safety
/// `obj` is a live object above the handle band.
pub(crate) unsafe fn find(obj: *const ObjectHeader, key: Key) -> Own {
    if (obj as usize) < perry_abi::RECEIVER_HANDLE_FLOOR
        || crate::gc_type_is_not_object!(
            (*crate::gc::header_from_trusted_user_ptr(obj.cast())).obj_type
        )
    {
        return Own::Other;
    }
    let dir = super::super::ordinary_dir_addr();
    let r = record_of(dir, LayoutWord((*obj).parent_class_id));
    if r.is_null() || !(*r).present() {
        return Own::Other;
    }
    // A receiver of another kind is no ordinary object: its complete read.
    let kind = (*r).object_kind();
    if kind != super::super::ShapeObjectKind::Ordinary && !listed(obj, kind) {
        return Own::Other;
    }
    match own_in(obj, r, key) {
        Own::Absent => match find_past(dir, obj, key) {
            // No layout lists such a member, so its absence says nothing.
            Own::Absent if spells_a_private_name(key) => Own::Other,
            found => found,
        },
        found => found,
    }
}

/// Does `key` begin with `#`? The complete read finds two things under such a
/// key that no layout lists: the member a compiled private access requests
/// (`private_member_access::private_namespace_bytes`), whose stored name
/// depends on the running class evaluation, and a class method whose public
/// name begins with `#` (`"#m"() {}`). Asked of absent keys only.
unsafe fn spells_a_private_name(key: Key) -> bool {
    if !crate::value::is_heap_string_bits(key.bits) {
        return false;
    }
    let atom = (key.bits & POINTER_MASK) as *const crate::StringHeader;
    (*atom).byte_len != 0 && *crate::string::string_data(atom) == b'#'
}

/// [`find`] past `obj`, whose own keys lack `key`. Out of line, so a receiver
/// that has the key keeps no walk state.
#[inline(never)]
unsafe fn find_past(dir: *const u8, obj: *const ObjectHeader, key: Key) -> Own {
    let mut cur = match next(dir, obj, key) {
        // The first prototype's descriptor names the holder at once.
        Step::Object(p) => match chain_glue::inherited_own(dir, p, key.bits, key.hash) {
            Ok(found) => return found,
            Err(resume) => resume,
        },
        Step::End => return Own::Absent,
        Step::Other => return Own::Other,
    };
    loop {
        match own(dir, cur, key) {
            Own::Absent => {}
            found => return found,
        }
        cur = match next(dir, cur, key) {
            Step::Object(p) => p,
            Step::End => return Own::Absent,
            Step::Other => return Own::Other,
        };
    }
}

/// The accessor `[[Get]]` of `key` on `obj` would call, or `None` when the
/// first holder is data, there is none, or the walk cannot say.
///
/// # Safety
/// As [`find`].
pub(crate) unsafe fn accessor(
    obj: *const ObjectHeader,
    key: Key,
) -> Option<crate::object::accessor_pair::Accessor> {
    match find(obj, key) {
        Own::Pair(pair) => {
            Some(crate::object::accessor_pair::pair_of_value(pair).unwrap_or_default())
        }
        _ => None,
    }
}

/// `[[Get]]` of `key` on `obj` with `receiver` as `this`. `None` when the
/// complete read must answer; no user code has run then. It can run a
/// getter, collect and throw. Nothing is rooted here: between the walk and
/// the getter's call nothing allocates, and the call takes over `receiver`.
///
/// # Safety
/// As [`find`]; `receiver` is a live value.
#[inline(always)]
pub(crate) unsafe fn get(obj: *const ObjectHeader, key: Key, receiver: f64) -> Option<f64> {
    match find(obj, key) {
        Own::Value(v) => Some(f64::from_bits(v)),
        Own::Absent => Some(f64::from_bits(crate::value::TAG_UNDEFINED)),
        Own::Pair(pair) => {
            // A read calls the getter half only: decode just that half.
            let acc = crate::object::accessor_pair::getter_half_of_value(pair);
            if verify::on() {
                verify::accessor(obj as usize, key.bits, &acc);
            }
            if diag_enabled() && crate::value::is_heap_string_bits(key.bits) {
                diag_accessor((key.bits & POINTER_MASK) as *const crate::StringHeader);
            }
            crate::object::field_get_set::call_getter(receiver, acc)
        }
        Own::Other => None,
    }
}

/// The accessor slot word at key position `pos` of `obj` (record `r`): one
/// load where the record's index names the slot ([`ACCESSOR_ENTRY`] word
/// `pair`, [`index_pair_bits`]), else ([`NO_PAIR`]) [`accessor_slot_bits`].
#[inline(always)]
pub(super) unsafe fn accessor_in(
    obj: *const ObjectHeader,
    r: *const ShapeRecord,
    pos: u32,
    pair: u64,
) -> Option<u64> {
    if pair == NO_PAIR {
        return accessor_slot_bits(obj, r, pos);
    }
    index_pair_bits(obj, pair)
}

/// The slot value of the public accessor at key position `pos` of `obj` (record
/// `r`), if that key is an accessor of a positional layout.
#[inline(always)]
pub(super) unsafe fn accessor_slot_bits(
    obj: *const ObjectHeader,
    r: *const ShapeRecord,
    pos: u32,
) -> Option<u64> {
    if !positional_layout(&*r) || (*r).summary() & crate::object::key_attrs::SUMMARY_ACCESSOR == 0 {
        return None;
    }
    let keys = (*r).keys as usize as *const crate::array::ArrayHeader;
    let attrs = crate::object::key_attrs::keys_entry(keys, pos);
    if attrs & crate::object::key_attrs::ENTRY_ACCESSOR_MASK == 0
        || attrs & crate::object::key_attrs::ENTRY_PRIVATE != 0
    {
        return None;
    }
    let slot = crate::object::key_attrs::key_storage_slot(keys, pos);
    let bits = if slot < (*r).live_inline_slot_count {
        *((obj as *const u8).add(std::mem::size_of::<ObjectHeader>() + slot as usize * 8)
            as *const u64)
    } else {
        crate::object::spill::spill_get_present(obj as usize, slot as usize)?
    };
    // A hole is a pair that moved to the overflow table.
    (bits != crate::value::TAG_HOLE).then_some(bits)
}

#[cfg(test)]
#[path = "lookup_tests.rs"]
mod tests;
