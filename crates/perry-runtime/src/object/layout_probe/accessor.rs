//! Resolve the live accessor at the collecting exit, after receiver migration.
use super::*;

/// The accessor `[[Get]]` of `key` on `obj` would call, when the probe's
/// walk finds the key as an accessor of `obj` or of the first prototype that
/// holds it (every object before it proving the key absent). `None` for
/// everything else, which the caller's complete operation answers. Not a
/// leaf contract of its own: it reads exactly what [`perry_probe_get`] reads.
///
/// # Safety
/// `obj` is a live object above the handle band; `key` a live string.
pub(crate) unsafe fn probe_accessor(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<crate::object::accessor_pair::Accessor> {
    if key.is_null() || (obj as usize) < perry_abi::RECEIVER_HANDLE_FLOOR {
        return None;
    }
    let atom = if crate::string::is_property_atom(key) {
        key
    } else {
        crate::string::existing_property_atom(key)?
    };
    probe_accessor_word(
        obj,
        STRING_TAG | atom as u64,
        crate::string::property_atom_hash(atom),
    )
}

/// [`probe_accessor`] for a key word as a site passes it: a property atom
/// (STRING-tagged) or a symbol, and its hash.
///
/// # Safety
/// `obj` is a live object above the handle band.
#[inline]
pub(crate) unsafe fn probe_accessor_word(
    obj: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> Option<crate::object::accessor_pair::Accessor> {
    probe_accessor_slot(obj, key_bits, hash)
        .map(|bits| crate::object::accessor_pair::pair_of_value(bits).unwrap_or_default())
}

/// The layout walk of [`probe_accessor_word`], answering the holder's
/// accessor slot word (the pair value; a word that is no pair reads as the
/// accessor with neither half). A read decodes only the getter half
/// (`accessor_pair::getter_half_of_value`).
///
/// # Safety
/// `obj` is a live object above the handle band.
pub(crate) unsafe fn probe_accessor_slot(
    obj: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> Option<u64> {
    if (obj as usize) < perry_abi::RECEIVER_HANDLE_FLOOR {
        return None;
    }
    let dir = super::super::ordinary_dir_addr();
    let header = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if crate::gc_type_is_not_object!((*header).obj_type) {
        return None;
    }
    let mut cur = obj;
    let mut rc = record_of(dir, LayoutWord((*cur).parent_class_id)) as *const ShapeRecord;
    if rc.is_null() || !(*rc).present() {
        return None;
    }
    for hop in 0..=MAX_HOPS {
        if hop > 0
            || (*rc).kind_is(super::super::ShapeObjectKind::Ordinary)
            || listed(cur, (*rc).object_kind())
        {
            match own_entry(rc as *mut ShapeRecord, key_bits, hash) {
                Ok((pos, pair)) => {
                    if pair != NO_PAIR || !plain_data_at(rc, pos) {
                        return accessor_in(cur, rc, pos, pair);
                    }
                    if value_at(cur, rc, pos).to_bits() != TAG_HOLE {
                        return None;
                    }
                }
                Err(false) => return None,
                Err(true) => {}
            }
            if (*cur).parent_class_id & crate::object::overflow::SHADOW_BIT != 0 {
                match overflow_accessor(cur, key_bits, hash) {
                    OverflowKey::Absent => {}
                    OverflowKey::Accessor(bits) => return Some(bits),
                    OverflowKey::Data => return None,
                }
            }
        } else {
            return None;
        }
        if !walks_from(cur, rc) {
            return None;
        }
        let next = match prototype_of(dir, cur, rc) {
            Next::Object(p) => p,
            _ => return None,
        };
        let next = if hop == 0 {
            match chain_glue::inherited_pair(dir, next, key_bits, hash) {
                Ok(pair) => return pair,
                Err(resume) => resume,
            }
        } else {
            next
        };
        let rn = record_of(dir, LayoutWord((*next).parent_class_id)) as *const ShapeRecord;
        if rn.is_null() || !(*rn).present() {
            return None;
        }
        match (*rn).object_kind() {
            super::super::ShapeObjectKind::Ordinary => {}
            kind if listed(next, kind) => {}
            _ => {
                // A builtin prototype's list holds what the program defined
                // on it; an accessor found there is that accessor.
                return match own_entry(rn as *mut ShapeRecord, key_bits, hash) {
                    Ok((pos, pair)) => accessor_in(next, rn, pos, pair),
                    Err(_) => None,
                };
            }
        }
        cur = next;
        rc = rn;
    }
    None
}

/// What `obj`'s overflow holds for `key_bits` (atom hash `hash`).
enum OverflowKey {
    /// No overflow, or the overflow proves the key absent.
    Absent,
    /// An accessor entry: its slot word (the pair; 0 when unreadable).
    Accessor(u64),
    /// A data entry.
    Data,
}

/// The overflow's entry for `key_bits`, as [`probe_accessor_word`] needs it:
/// an accessor entry is the walk's answer exactly as a key-list accessor is.
unsafe fn overflow_accessor(obj: *const ObjectHeader, key_bits: u64, hash: u64) -> OverflowKey {
    // A1_UNPROVEN: record-first: probe receiver before its record (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if meta.is_null() || (*meta).overflow == 0 {
        return OverflowKey::Absent;
    }
    let t = (*meta).overflow as usize as *const crate::object::overflow::Table;
    let Some(i) = crate::object::overflow::find_hashed(t, key_bits, hash) else {
        return OverflowKey::Absent;
    };
    if *crate::object::overflow::attrs_at(t, i) as u8
        & crate::object::key_attrs::ENTRY_ACCESSOR_MASK
        == 0
    {
        return OverflowKey::Data;
    }
    OverflowKey::Accessor(crate::object::overflow::get_from_probe(t, obj, i).unwrap_or(0))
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
    Some(bits)
}
