//! `const { a, b, ...rest } = source`: a leading spread of `source` that lacks
//! the keys the pattern names. The result is born on the step the source's shape
//! takes for those keys' positions, and the agent's table keeps the positions
//! per source layout and pattern.
use super::*;

/// The upper half of a rest's [`SpreadWay::key`]. No layout word is 1.
const REST: u64 = 1 << 32;

/// The rest object of `source` without the keys of `names`, a constant of the
/// program with every name in [`SpreadKeys::after`].
///
/// # Safety
/// `source` is a live JavaScript value, and `names` is that constant.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_rest_keys(source: f64, names: *const SpreadNames) -> f64 {
    let keys = SpreadKeys {
        packed: names as usize,
        counts: (*names).counts,
    };
    if let Some(rest) = known_rest(source, keys).or_else(|| first_rest(source, keys)) {
        return crate::value::js_nanbox_pointer(rest as i64);
    }
    rest_by_name(source, keys)
}

/// The object `source` is and its layout word, when no mark of its own takes it
/// out of what its layout proves.
#[inline]
unsafe fn rest_source(source: f64) -> Option<(*const ObjectHeader, u32)> {
    let (object, word) = spread_source(source)?;
    let marks = (*crate::gc::header_from_trusted_user_ptr(object.cast()))._reserved
        & (crate::gc::OBJ_FLAG_STABLE_TOMBSTONES | crate::gc::OBJ_FLAG_HAS_DESCRIPTORS);
    (marks == 0 && overflow::table(object).is_null()).then_some((object, word))
}

/// The copy of a row [`first_rest`] left, in the open block.
#[inline]
unsafe fn known_rest(source: f64, keys: SpreadKeys) -> Option<*mut ObjectHeader> {
    let (object, _) = rest_source(source)?;
    let way = Spreads::get(u64::from((*object).parent_class_id) | REST, keys)?;
    let size = meta_form_alloc_bytes(way.width as usize);
    let raw = crate::arena::arena_alloc_gc_no_collect(size, 8, crate::gc::GC_TYPE_OBJECT);
    if raw.is_null() {
        return None;
    }
    let result = raw.cast();
    finish_header(result, LayoutWord((way.layout >> 32) as u32));
    let mut slot = 0;
    for position in 0..way.count as usize {
        if way.map >> position & 1 == 0 {
            copy_value(result, slot, *fields(object).add(position));
            slot += 1;
        }
    }
    initialize_slack(result, slot, way.width as usize);
    Some(result)
}

#[cold]
#[inline(never)]
#[optimize(size)]
unsafe fn first_rest(source: f64, keys: SpreadKeys) -> Option<*mut ObjectHeader> {
    let (object, word) = rest_source(source)?;
    let record = shapes::shape_record_for_word(LayoutWord(word))?;
    if !record.spread_by_layout() {
        return None;
    }
    let source = Copied::new(object, word, record);
    let mut excluded = 0;
    for name in keys.names() {
        let named = (0..source.count).find(|&at| {
            let key = JSValue::from_bits(*source.keys().add(at as usize));
            crate::string::js_string_key_matches_bytes(key, name)
        });
        if let Some(position) = named {
            excluded |= 1u64.checked_shl(position)?;
        }
    }
    // As in `copy_suppressed`: the result has no root before it is written.
    let _suppress = crate::gc::GcSuppressScope::new();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let plain = SpreadKeys::room_for(0);
    let (rest, _) = copy_to_target(
        undefined,
        object,
        word,
        record,
        plain,
        ptr::null(),
        excluded,
    )?;
    let rest = crate::value::js_nanbox_get_pointer(rest) as *mut ObjectHeader;
    // The step keeps the target's layout while the source's shape lives, so
    // without a step there is no row.
    let step = shapes::SpreadStep {
        prefix: 0,
        keys: plain,
        absent: excluded,
    };
    if let Some((target, _)) = record.spread_target(step)
        && record.summary() & key_attrs::SUMMARY_HOLES == 0
        && source.count <= source.inline.min(u64::BITS)
        && !source.slots_keyed
        && birth_width(target.live_inline_slot_count(), 0) <= COPY_SLOTS
    {
        let row = SpreadWay {
            count: source.count as u8,
            width: birth_width(target.live_inline_slot_count(), 0) as u8,
            map: excluded,
            ..SpreadWay::of(
                u64::from((*object).parent_class_id) | REST,
                (*rest).shape_word(),
            )
        };
        shapes::note_cache_carrier_record(target);
        Spreads::learn(row, keys);
    }
    Some(rest)
}

/// [`js_object_rest`] with the names as the array it takes.
#[cold]
#[inline(never)]
#[optimize(size)]
unsafe fn rest_by_name(source: f64, keys: SpreadKeys) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let names: Vec<_> = keys
        .names()
        .into_iter()
        .map(|name| {
            let atom = crate::string::property_atom_from_bytes(name).cast_mut();
            scope.root_nanbox_u64(JSValue::string_ptr(atom).bits())
        })
        .collect();
    let array = crate::array::js_array_alloc_literal(names.len() as u32);
    let values: Vec<f64> = names.iter().map(|name| name.get_nanbox_f64()).collect();
    crate::array::fill_newborn_array(array, values.as_ptr(), values.len() as u32);
    let rest = js_object_rest(source.get_nanbox_f64(), array);
    crate::value::js_nanbox_pointer(rest as i64)
}
