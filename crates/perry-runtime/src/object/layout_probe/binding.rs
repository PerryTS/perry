//! The read of a global environment binding: a property the global object or
//! its prototypes have, or a decline. It never answers absence.
use super::*;

/// [`perry_probe_get`] for a global environment binding's read, which must
/// tell an absent property from a stored `undefined` (HasBinding): it never
/// answers absence, only a property it finds. An own property of an object
/// with a key index, which a global object is, is answered where it is found.
/// Every other read takes the walk of [`perry_probe_get`]; its `undefined`
/// is an answer only when [`has::probe_has`] (a GC leaf) finds the property.
///
/// # Safety
/// As [`perry_probe_get`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_probe_get_binding(
    dir: *const u8,
    obj_biased: i64,
    key_bits: u64,
    hash: u64,
) -> f64 {
    // Census builds: a global binding's read names its key (§2.10.13).
    #[cfg(perry_gc_instruments)]
    let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
    #[cfg(perry_gc_instruments)]
    let _gkey = crate::snap_census::global_key(
        (obj_biased as usize).wrapping_add(perry_abi::RECEIVER_HANDLE_FLOOR),
        || crate::string::js_string_key_bytes(crate::JSValue::from_bits(key_bits), &mut scratch),
    );
    let obj = (obj_biased as usize).wrapping_add(perry_abi::RECEIVER_HANDLE_FLOOR);
    if let Some(v) = listed_binding(dir, obj as *const ObjectHeader, key_bits, hash) {
        return v;
    }
    let v = verify::unheld(obj, key_bits, || probe_get(dir, obj_biased, key_bits, hash));
    if v.to_bits() == crate::value::TAG_UNDEFINED
        && probe_has(POINTER_TAG | obj as u64, key_bits, false) != 1
    {
        return hole();
    }
    v
}

/// [`perry_probe_get_binding`] for an object whose key list has its index
/// ready: one lookup tells an own `undefined` from an absent key, so the value
/// is not followed by a second walk. An `undefined` from the prototypes is
/// declined. `None` for every other object, and for a deleted key's hole.
#[inline(always)]
unsafe fn listed_binding(
    dir: *const u8,
    obj: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> Option<f64> {
    let word = (*obj).parent_class_id;
    let r = record_of(dir, LayoutWord(word));
    if r.is_null()
        || word & crate::object::overflow::SHADOW_BIT != 0
        || (*r).probe & (PROBE_READY | PROBE_DECLINE | PROBE_CHECKED) != PROBE_READY
        || (*obj).class_id == crate::object::deferred_namespace::DEFERRED_NAMESPACE_CLASS_ID
    {
        return None;
    }
    let v = match own_entry_load(r, key_bits, hash) {
        Ok((_, pair, _)) if pair != NO_PAIR => return Some(accessor_answer_slot(obj, pair)),
        Ok((pos, _, load)) if load & SPILL_LOAD != 0 => value_at(obj, r, pos),
        Ok((_, _, load)) => {
            *((obj as *const u8).add(std::mem::size_of::<ObjectHeader>() + load as usize * 8)
                as *const f64)
        }
        Err(true) => return Some(found_or_hole(own_miss(dir, obj, key_bits, hash, r))),
        Err(false) => return None,
    };
    (v.to_bits() != TAG_HOLE).then_some(v)
}

/// A walk's answer for a reader that takes only a property that is found:
/// `undefined`, which an absent key answers too, is declined.
#[inline(always)]
pub(super) fn found_or_hole(v: f64) -> f64 {
    if v.to_bits() == crate::value::TAG_UNDEFINED {
        return hole();
    }
    v
}
