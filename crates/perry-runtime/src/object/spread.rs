//! Object spread in a literal, copied by the source's layout. The layout the
//! copy is born on is a step of the source's own shape (`ShapeSteps::spreads`):
//! it depends on the layout of the keys before the spread and on the room for
//! the keys after it, on nothing of the site. A source the layout does not
//! answer for takes the generic CopyDataProperties.
use super::header::meta_form_alloc_bytes;
use super::*;
use crate::codegen_abi::LayoutWord;

/// A POINTER value carrying an ordinary-band shape is an ObjectHeader (rule
/// 3). The slab record supplies both layout and the CopyDataProperties proof.
#[inline]
unsafe fn ordinary_shape(value: f64) -> Option<(*const ObjectHeader, u32)> {
    let bits = value.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::value::addr_class::is_plausible_heap_addr(addr)
        || !addr.is_multiple_of(std::mem::align_of::<crate::gc::GcHeader>())
    {
        return None;
    }
    let object = addr as *const ObjectHeader;
    let id = (*object).shape_word();
    if id.wrapping_sub(shapes::SHAPE_ID_BASE) >= crate::codegen_abi::LAYOUT_RECORD_SPAN {
        return None;
    }
    Some((object, id))
}

#[inline(never)]
#[optimize(size)]
unsafe fn source_record(value: f64) -> Option<(*const ObjectHeader, u32, shapes::ShapeRecordRef)> {
    let (object, id) = ordinary_shape(value)?;
    let record = shapes::shape_record_for_word(LayoutWord(id))?;
    record.spread_data().then_some((object, id, record))
}

/// The own key count of a source whose shape proves every key an enumerable
/// string-keyed data property ([`source_record`]); 0 for any other value.
pub(super) unsafe fn plain_data_key_count(value: f64) -> u32 {
    source_record(value).map_or(0, |(_, _, record)| record.logical_key_count())
}

/// The own key count of `value` when its shape proves every own key an
/// enumerable string-keyed data property ([`source_record`]: the
/// CopyDataProperties proof) and its key list in enumeration order (no
/// array-index or runtime-internal key name); None for any other value. With
/// [`plain_data_entry`], a runtime reader walks such an object's entries in
/// key order without a by-name lookup per key.
pub(crate) unsafe fn plain_data_len(value: f64) -> Option<u32> {
    plain_data_record(value).map(|(_, record)| record.logical_key_count())
}

#[inline]
unsafe fn plain_data_record(value: f64) -> Option<(*const ObjectHeader, shapes::ShapeRecordRef)> {
    let (object, _, record) = source_record(value)?;
    record
        .keys_in_enumeration_order()
        .then_some((object, record))
}

/// Entry `position` (key bits, value bits) of a value [`plain_data_len`]
/// admits, in key order; None when `value` no longer proves plain data or
/// has fewer keys. The proof is taken again on every call, so a caller holds
/// no object across its own allocations.
pub(crate) unsafe fn plain_data_entry(value: f64, position: u32) -> Option<(u64, u64)> {
    let (object, record) = plain_data_record(value)?;
    if position >= record.logical_key_count() {
        return None;
    }
    let keys = record.keys() as usize as *const ArrayHeader;
    let (slots, len) = crate::object::keys_array_dense_slots(keys);
    if position as usize >= len {
        return None;
    }
    let key = (*slots.add(position as usize)).to_bits();
    let slot = key_attrs::key_storage_slot(keys, position) as usize;
    let bits = if slot < record.live_inline_slot_count() as usize {
        *fields(object).add(slot)
    } else {
        js_object_get_field(object, slot as u32).bits()
    };
    Some((key, bits))
}

/// Whether `value` is an ordinary-band object whose shape proves it owns no
/// symbol-keyed property.
pub(super) unsafe fn proves_no_symbols(value: f64) -> bool {
    ordinary_shape(value)
        .and_then(|(_, id)| shapes::shape_record_for_word(LayoutWord(id)))
        .is_some_and(|record| record.proves_no_symbols())
}

#[inline]
unsafe fn fields(object: *const ObjectHeader) -> *const u64 {
    object
        .cast::<u8>()
        .add(std::mem::size_of::<ObjectHeader>())
        .cast()
}

#[inline]
unsafe fn copy_value(object: *mut ObjectHeader, slot: usize, bits: u64) {
    let address = fields(object).cast_mut().add(slot);
    if bits & 0x7ff0_0000_0000_0000 != 0x7ff0_0000_0000_0000 {
        // GC_STORE_AUDIT(POINTER_FREE): a finite Number in fresh storage.
        address.write(bits);
        return;
    }
    if crate::value::is_heap_ref_bits(bits) {
        // Allocate-black and old births still shade/remember their edges.
        crate::gc::runtime_store_jsvalue_slot_layout_deferred(
            object as usize,
            address as usize,
            slot,
            bits,
        );
    } else {
        // GC_STORE_AUDIT(INIT): pointer-free value in fresh object storage.
        address.write(bits);
    }
}

/// The position among the first `count` keys of `keys` that names `key`.
unsafe fn key_position(keys: *const u64, count: u32, key: u64) -> Option<u32> {
    let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
    let bytes = crate::string::js_string_key_bytes(JSValue::from_bits(key), &mut scratch)?;
    (0..count).find(|&at| {
        let other = *keys.add(at as usize);
        other == key || crate::string::js_string_key_matches_bytes(JSValue::from_bits(other), bytes)
    })
}

/// An object whose own keys are all enumerable string-keyed data, with the
/// key list and the inline bound its layout gives.
#[derive(Clone, Copy)]
struct Copied {
    object: *const ObjectHeader,
    record: shapes::ShapeRecordRef,
    word: u32,
    count: u32,
    inline: u32,
    /// Some key is stored at a slot other than its position.
    slots_keyed: bool,
    /// Bit `at`: the object lacks the key at that position.
    absent: u64,
}

impl Copied {
    unsafe fn new(object: *const ObjectHeader, word: u32, record: shapes::ShapeRecordRef) -> Self {
        let count = record.logical_key_count();
        Copied {
            object,
            record,
            word,
            count,
            inline: record.live_inline_slot_count(),
            slots_keyed: key_attrs::keys_have_slots(record.keys() as usize as *const _, count),
            absent: 0,
        }
    }

    #[inline]
    fn is_absent(&self, position: u32) -> bool {
        self.absent.checked_shr(position).unwrap_or(0) & 1 != 0
    }

    /// Every value, in key order, to the slots of `result` from `first` on.
    #[inline(always)]
    unsafe fn copy_into(&self, result: *mut ObjectHeader, first: u32) {
        if self.slots_keyed || self.count > self.inline {
            for position in 0..self.count {
                copy_value(result, (first + position) as usize, self.value(position));
            }
            return;
        }
        for position in 0..self.count as usize {
            copy_value(
                result,
                first as usize + position,
                *fields(self.object).add(position),
            );
        }
    }

    /// The key words. Null for an object without keys.
    #[inline]
    unsafe fn keys(&self) -> *const u64 {
        if self.count == 0 {
            return ptr::null();
        }
        crate::array::array_elements_ptr(self.record.keys() as usize as *const ArrayHeader)
            .cast_const()
    }

    #[inline(always)]
    unsafe fn value(&self, position: u32) -> u64 {
        let slot = if self.slots_keyed {
            key_attrs::key_storage_slot(self.record.keys() as usize as *const _, position)
        } else {
            position
        };
        field_get_set::object_field_at_with_live(self.object, slot, self.inline).bits()
    }
}

/// The birth width of a spread result: its own `count` keys plus the `tail`
/// keys the literal defines after this spread part, so those definitions fill
/// inline slots instead of spilling. A later key that repeats a copied key
/// overwrites it and leaves its reserved slot as undefined slack.
#[inline]
fn birth_width(count: u32, tail: u32) -> usize {
    (count as usize)
        .saturating_add(tail as usize)
        .max(INLINE_SLOT_FLOOR)
}

/// The object literal `{ prefix, ...source, tail keys }` up to and with the
/// spread. `prefix` is the object of the keys before it, or undefined; `tail`
/// is the number of literal keys after it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_spread_fresh(prefix: f64, source: f64, tail: u32) -> f64 {
    spread(prefix, source, tail)
}

#[inline(always)]
unsafe fn spread(prefix: f64, source: f64, tail: u32) -> f64 {
    if let Some(result) = copy_by_layout(prefix, source, tail) {
        return result;
    }
    if prefix.to_bits() == crate::value::TAG_UNDEFINED {
        if let Some(result) = accessor_spread(source, tail) {
            return result;
        }
    }
    generic(prefix, source, tail)
}

crate::cteval!(pure);
/// [`js_object_spread_fresh`] for a spread that comes first in its literal.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_spread_fresh_leading(
    _prefix: f64,
    source: f64,
    tail: u32,
) -> f64 {
    spread(f64::from_bits(crate::value::TAG_UNDEFINED), source, tail)
}

/// The most keys [`accessor_spread`] collects before its result is born.
const ACCESSOR_SPREAD_MAX_KEYS: u32 = 4096;

/// A leading spread of an ordinary source with accessors (a module namespace
/// built by `Object.defineProperty(exports, k, { get, enumerable })`),
/// CopyDataProperties driven by the source's layout (NXPA6 DESIGN.md §1):
/// one walk of the layout's key list, each key's entry and slot read by
/// position, each getter called from the pair in its slot. A getter may
/// change the source; every change to its own keys or their attributes moves
/// its layout word (the shared key list is immutable), so the spec's per-key
/// re-check is "the word is unchanged", and once it moved the remaining keys
/// take the by-name step. The result is born with the collected key list.
/// `None` (nothing ran) for every other source: the generic copy.
#[cold]
#[inline(never)]
#[optimize(size)]
unsafe fn accessor_spread(source: f64, tail: u32) -> Option<f64> {
    let (src, word) = ordinary_shape(source)?;
    // A class id is admitted when the identity is a plain record (an object
    // literal's shape class: no class prototype, ordinary kind). Its
    // runtime-internal keys are still hidden, by name, as every enumeration
    // of a class-id object hides them.
    if word & overflow::SHADOW_BIT != 0
        || !overflow::table(src).is_null()
        || !shapes::object_is_plain_record(src)
    {
        return None;
    }
    let header = crate::gc::header_from_trusted_user_ptr(src.cast());
    if !crate::gc_type_is_object!((*header).obj_type)
        || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || (*header)._reserved
            & (crate::gc::OBJ_FLAG_STABLE_TOMBSTONES | crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO)
            != 0
        || !key_attrs::attrs_live_in_keys_of_bits(source.to_bits())
    {
        return None;
    }
    let record = shapes::shape_record_for_word(LayoutWord(word))?;
    let summary = record.summary();
    let count = record.logical_key_count();
    let keys = record.keys() as usize as *mut ArrayHeader;
    if !record.kind_is(shapes::ShapeObjectKind::Ordinary)
        || summary & key_attrs::SUMMARY_ACCESSOR == 0
        || summary & (key_attrs::SUMMARY_PRIVATE | key_attrs::SUMMARY_HOLES) != 0
        || count == 0
        || count > ACCESSOR_SPREAD_MAX_KEYS
        || keys.is_null()
    {
        return None;
    }
    // The layout's key list is a shared canonical backing: its keys and
    // attribute entries never change in place.
    if crate::value::addr_class::try_read_gc_header(keys as usize)?.gc_flags
        & crate::gc::GC_FLAG_SHAPE_SHARED
        == 0
        || crate::array::subclass_elements::own_elements(src as usize).is_some()
        || super::string_wrapper::length(src as usize).is_some()
        || crate::process::is_process_env_object(source)
    {
        return None;
    }
    let proof = canonical_keys::SharedLayout::of_receiver(src.cast_mut())?;
    let slots_keyed = key_attrs::keys_have_slots(keys, count);
    let inline = record.live_inline_slot_count();
    let scope = crate::gc::RuntimeHandleScope::new();
    let source_h = scope.root_nanbox_f64(source);
    let src_h = scope.root_raw_const_ptr(src);
    let keys_h = scope.root_raw_mut_ptr(keys);
    // The key list is taken before any getter runs (CopyDataProperties step
    // 3): the string part is the record's list, the symbol part this snapshot.
    let symbols = super::assign::symbol_key_snapshot(&scope, &source_h, proves_no_symbols(source));
    // [[OwnPropertyKeys]] lists the array indices first, in ascending order.
    let order = if record.enum_bits() & key_attrs::ENUM_INDEX_KEY != 0 {
        ecma_own_key_order(record.keys_view())
    } else {
        None
    };
    let mut taken: Vec<u32> = Vec::with_capacity(count as usize);
    let mut values = Vec::with_capacity(count as usize);
    let mut getter_ran = false;
    let mut by_name = false;
    for at in 0..count {
        let position = order.as_ref().map_or(at, |order| order[at as usize]);
        let key = keys_h.with_mut_ptr::<ArrayHeader, _>(|keys| {
            *crate::array::array_elements_ptr(keys).add(position as usize)
        });
        if !JSValue::from_bits(key).is_any_string() {
            continue;
        }
        let value = src_h.with_const_ptr::<ObjectHeader, _>(|src| {
            if (*src).class_id != 0 {
                let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                if crate::string::js_string_key_bytes(JSValue::from_bits(key), &mut buf)
                    .is_some_and(field_get_set::is_internal_runtime_key_bytes)
                {
                    return None;
                }
            }
            // CopyDataProperties step 4.c's re-check, after any getter.
            by_name = by_name || (*src).shape_word() != word;
            if by_name {
                getter_ran = true;
                return super::assign::own_enumerable_value_by_name(src, key).map(|v| v.to_bits());
            }
            keys_h.with_mut_ptr::<ArrayHeader, _>(|keys| {
                let entry = key_attrs::keys_entry(keys, position);
                if entry & key_attrs::ENTRY_NON_ENUMERABLE != 0 {
                    return None;
                }
                let slot = if slots_keyed {
                    key_attrs::key_storage_slot(keys, position)
                } else {
                    position
                };
                let bits = field_get_set::object_field_at_with_live(src, slot, inline).bits();
                if entry & key_attrs::ENTRY_ACCESSOR == 0 {
                    return Some(bits);
                }
                getter_ran = true;
                let acc = super::accessor_pair::getter_half_of_value(bits);
                match field_get_set::call_getter(src, acc) {
                    Some(value) => Some(value.to_bits()),
                    // A static class entry: the complete read calls it.
                    None => {
                        super::assign::own_enumerable_value_by_name(src, key).map(|v| v.to_bits())
                    }
                }
            })
        });
        let Some(value) = value else {
            continue;
        };
        taken.push(position);
        values.push(scope.root_nanbox_u64(value));
    }
    let result = if taken.is_empty() {
        crate::value::js_nanbox_pointer(js_object_alloc_plain(tail) as i64)
    } else {
        let _suppress = crate::gc::GcSuppressScope::new();
        let census = crate::snap_census::first_use();
        let n = taken.len() as u32;
        let list = key_attrs::alloc_key_list(n, true, false);
        let dst = crate::array::array_elements_ptr(list);
        keys_h.with_mut_ptr::<ArrayHeader, _>(|keys| {
            let words = crate::array::array_elements_ptr(keys);
            for (at, &position) in taken.iter().enumerate() {
                // GC_STORE_AUDIT(INIT): unpublished key list under suppression.
                *dst.add(at) = *words.add(position as usize);
            }
        });
        (*list).length = n;
        super::rebuild_array_layout_from_slots(list);
        let result_keys = canonical_keys::canonicalize(&proof, list, n).view();
        let shape = intern_result(result_keys, field_rep::REP_ANY, tail);
        drop(census);
        let object = allocate_fields(result_keys.count(), tail);
        shapes::store_kind::premark_plain_ordinary(object);
        shapes::stamp_object_shape_id_with_carrier_note(object, LayoutWord(shape));
        for (slot, value) in values.iter().enumerate() {
            copy_value(object, slot, value.get_nanbox_u64());
        }
        crate::value::js_nanbox_pointer(object as i64)
    };
    if symbols.is_none() {
        return Some(result);
    }
    let target_h = scope
        .root_raw_mut_ptr((result.to_bits() & crate::value::POINTER_MASK) as *mut ObjectHeader);
    super::assign::copy_symbol_keys(true, &target_h, &src_h, &source_h, symbols, getter_ran);
    Some(target_h.with_mut_ptr::<ObjectHeader, _>(|t| crate::value::js_nanbox_pointer(t as i64)))
}

/// [`ordinary_shape`] for a structural spread source: the layout word
/// without the overflow shadow bit, so a layout object with a table (a `{}`
/// built by adds) is admitted by its band and record like any other.
#[inline]
unsafe fn spread_source(value: f64) -> Option<(*const ObjectHeader, u32)> {
    let bits = value.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::value::addr_class::is_plausible_heap_addr(addr)
        || !addr.is_multiple_of(std::mem::align_of::<crate::gc::GcHeader>())
    {
        return None;
    }
    let object = addr as *const ObjectHeader;
    let id = (*object).shape_word() & !overflow::SHADOW_BIT;
    if id.wrapping_sub(shapes::SHAPE_ID_BASE) >= 2 << crate::codegen_abi::LAYOUT_BAND_SHIFT {
        return None;
    }
    Some((object, id))
}

/// `source` copied after `prefix` when their layouts prove that every own key
/// is enumerable string-keyed data. `None` (nothing was written) for
/// accessors, symbols, hidden keys, exotic kinds and per-object descriptors.
#[inline]
unsafe fn copy_by_layout(prefix: f64, source: f64, tail: u32) -> Option<f64> {
    let (object, word) = spread_source(source)?;
    let record = shapes::shape_record_for_word(LayoutWord(word))?;
    if (*crate::gc::header_from_trusted_user_ptr(object.cast()))._reserved
        & (crate::gc::OBJ_FLAG_STABLE_TOMBSTONES | crate::gc::OBJ_FLAG_HAS_DESCRIPTORS)
        != 0
    {
        return None;
    }
    let inline = record.live_inline_slot_count();
    if prefix.to_bits() != crate::value::TAG_UNDEFINED
        || !record.spread_same_layout()
        || record.logical_key_count().saturating_add(tail) > inline
        || !overflow::table(object).is_null()
    {
        return copy_to_target(prefix, object, word, record, tail);
    }
    let result = born_on(LayoutWord(word), record);
    if result.is_null() {
        return copy_suppressed(prefix, source, tail);
    }
    for slot in 0..inline as usize {
        copy_value(result, slot, *fields(object).add(slot));
    }
    initialize_slack(result, inline as usize, birth_width(inline, 0));
    Some(crate::value::js_nanbox_pointer(result as i64))
}

/// [`copy_by_layout`] where it has to make a layout or to leave the open
/// block. A collection owed there waits until the result is written: before
/// that the objects have no roots, the slots hold what was in the memory, and
/// nothing carries a new layout, which a full trace then retires.
#[cold]
#[inline(never)]
#[optimize(size)]
unsafe fn copy_suppressed(prefix: f64, source: f64, tail: u32) -> Option<f64> {
    let _suppress = crate::gc::GcSuppressScope::new();
    copy_by_layout(prefix, source, tail)
}

/// [`copy_by_layout`] of a source whose own layout is not the result's: the
/// result is born on the layout the source's shape steps to.
#[inline(never)]
unsafe fn copy_to_target(
    prefix: f64,
    object: *const ObjectHeader,
    word: u32,
    record: shapes::ShapeRecordRef,
    tail: u32,
) -> Option<f64> {
    if !record.spread_by_layout() {
        return None;
    }
    let leading = prefix.to_bits() == crate::value::TAG_UNDEFINED;
    let mut source = Copied::new(object, word, record);
    let table = overflow::table(object);
    if !table.is_null() {
        return if leading && record.spread_same_layout() {
            clone_table(&source, table, tail)
        } else {
            None
        };
    }
    if record.summary() & key_attrs::SUMMARY_HOLES != 0 {
        if source.count > source.inline {
            return None;
        }
        for at in 0..source.count {
            if source.value(at) == crate::value::TAG_HOLE {
                source.absent |= 1u64.checked_shl(at)?;
            }
        }
    }
    let before = if leading {
        None
    } else {
        let (object, word) = ordinary_shape(prefix)?;
        let record = shapes::shape_record_for_word(LayoutWord(word))?;
        let before = Copied::new(object, word, record);
        if !record.spread_same_layout() || before.slots_keyed {
            return None;
        }
        Some(before)
    };
    let step = shapes::SpreadStep {
        prefix: before.map_or(0, |before| before.word),
        tail,
        absent: source.absent,
    };
    let again = || copy_suppressed(prefix, crate::value::js_nanbox_pointer(object as i64), tail);
    let target = match record.spread_target(step) {
        Some(target) => target,
        None if crate::gc::gc_is_suppressed() => mint_result(before, &source, step),
        None => return again(),
    };
    let result = born_on(target.layout_word(), target);
    if result.is_null() {
        return again();
    }
    let mut next = 0;
    if let Some(before) = &before {
        before.copy_into(result, 0);
        next = before.count;
    }
    let present = source.count - source.absent.count_ones();
    let repeating = before.filter(|_| target.logical_key_count() < next + present);
    if repeating.is_none() && source.absent == 0 {
        source.copy_into(result, next);
        next += present;
    } else {
        for position in (0..source.count).filter(|&at| !source.is_absent(at)) {
            let repeated = repeating.and_then(|before| {
                let key = *source.keys().add(position as usize);
                key_position(before.keys(), before.count, key)
            });
            let slot = repeated.unwrap_or_else(|| {
                next += 1;
                next - 1
            });
            copy_value(result, slot as usize, source.value(position));
        }
    }
    let width = birth_width(target.live_inline_slot_count(), 0);
    initialize_slack(result, next as usize, width);
    Some(crate::value::js_nanbox_pointer(result as i64))
}

/// The layout of `before`'s keys, then `source`'s that are not among them,
/// with room for the tail: the step [`copy_to_target`] did not find on the
/// source's shape. Room the source has past its own keys counts toward the
/// tail, so `s = { ...s, k: v }` in a loop keeps one layout. The caller holds
/// collection off until an object carries the layout.
#[cold]
#[inline(never)]
#[optimize(size)]
unsafe fn mint_result(
    before: Option<Copied>,
    source: &Copied,
    step: shapes::SpreadStep,
) -> shapes::ShapeRecordRef {
    debug_assert!(crate::gc::gc_is_suppressed());
    let _census = crate::snap_census::first_use();
    let record = source.record;
    let mut inline = source.inline;
    let (keys, rep) = if before.is_none() && record.summary() == 0 && !source.slots_keyed {
        let rep = field_rep::normalized_without_special(record.rep());
        (
            record.keys_view_of(source.count),
            rep & field_rep::lanes_below(source.count),
        )
    } else {
        let mut words = Vec::new();
        if let Some(before) = before {
            inline = 0;
            words.extend((0..before.count as usize).map(|at| *before.keys().add(at)));
        }
        // The source's keys are distinct: one can repeat only a prefix key,
        // whose place it keeps.
        let first = words.len() as u32;
        for at in (0..source.count).filter(|&at| !source.is_absent(at)) {
            let key = *source.keys().add(at as usize);
            if key_position(words.as_ptr(), first, key).is_none() {
                words.push(key);
            }
        }
        let proof = canonical_keys::SharedLayout::of_receiver(source.object.cast_mut()).unwrap();
        let list = key_attrs::alloc_key_list(words.len() as u32, true, false);
        // GC_STORE_AUDIT(INIT): unpublished canonical key list under suppression.
        ptr::copy_nonoverlapping(
            words.as_ptr(),
            crate::array::array_elements_ptr(list),
            words.len(),
        );
        (*list).length = words.len() as u32;
        super::rebuild_array_layout_from_slots(list);
        let keys = canonical_keys::canonicalize(&proof, list, words.len() as u32).view();
        (keys, field_rep::REP_ANY)
    };
    let room = inline.saturating_sub(keys.count()).max(step.tail);
    let minted = shapes::shapes_minted();
    let target = LayoutWord(intern_result(keys, rep, room));
    // A layout made just now may be this copy's alone (`{ ...acc, [k]: v }`
    // in a loop): only one that was there already is worth a step.
    if shapes::shapes_minted() == minted {
        record.note_spread_target(step, target);
    }
    shapes::shape_record_for_word(target).unwrap()
}

/// A copy of a default-prototype source whose keys are in an overflow table,
/// all plain: born on the source's layout word with a verbatim copy of the
/// table (index keys keep the table's order, which every enumeration orders
/// numerically first).
#[inline(never)]
unsafe fn clone_table(source: &Copied, table: *const overflow::Table, tail: u32) -> Option<f64> {
    if source.count > source.inline {
        return None;
    }
    // Slot-referencing table entries may hold values in inline slots past the
    // layout's own bound: copy every slot they reach.
    let slots = source
        .inline
        .max(overflow::plain_enumerable_strings(table)?);
    let _suppress = crate::gc::GcSuppressScope::new();
    let result = allocate_fields(slots, tail);
    finish_header(result, LayoutWord(source.word));
    for slot in 0..slots as usize {
        copy_value(result, slot, *fields(source.object).add(slot));
    }
    overflow::clone_plain_into(result, table);
    Some(crate::value::js_nanbox_pointer(result as i64))
}

#[cold]
#[inline(never)]
#[optimize(size)]
/// `tail` slots past the keys are the result's reserved inline slack: they
/// are part of its inline bound, as for a keyless birth of that width.
unsafe fn intern_result(keys: ObjectKeys, rep: u64, tail: u32) -> u32 {
    shapes::publish_shape_result(shapes::shape_descriptor_intern_with_rep(
        keys,
        keys.count(),
        keys.count().saturating_add(tail),
        0,
        shapes::ShapeObjectKind::Ordinary,
        0,
        shapes::PROTO_ID_DEFAULT,
        0,
        rep,
        &[],
        None,
        0,
    ))
    .0
}

/// Cold minting and collecting cache hits use the same unpublished allocator.
/// Keep its allocation/initialization sequence out of both cold callers. It
/// initializes every slot of the [`birth_width`], the slack included.
#[cold]
#[inline(never)]
#[optimize(size)]
fn allocate_fields(count: u32, tail: u32) -> *mut ObjectHeader {
    let width = u32::try_from(birth_width(count, tail)).unwrap_or(u32::MAX);
    super::alloc_basic::object_alloc_unpublished(0, width)
}

/// An object on layout `word` (record `record`), its slots not yet written.
/// Null when that takes more than the open block and nothing holds collection
/// off: see [`copy_suppressed`].
#[inline]
pub(super) unsafe fn born_on(
    word: LayoutWord,
    record: shapes::ShapeRecordRef,
) -> *mut ObjectHeader {
    let size = meta_form_alloc_bytes(birth_width(record.live_inline_slot_count(), 0));
    let raw = crate::arena::arena_alloc_gc_no_collect(size, 8, crate::gc::GC_TYPE_OBJECT);
    if raw.is_null() {
        return born_on_slow(word, record, size);
    }
    finish_header(raw.cast(), word);
    raw.cast()
}

#[cold]
#[inline(never)]
unsafe fn born_on_slow(
    word: LayoutWord,
    record: shapes::ShapeRecordRef,
    size: usize,
) -> *mut ObjectHeader {
    if !crate::gc::gc_is_suppressed() {
        return ptr::null_mut();
    }
    let raw = crate::arena::arena_alloc_gc(size, 8, crate::gc::GC_TYPE_OBJECT);
    finish_header(raw.cast(), word);
    if !crate::arena::pointer_in_nursery(raw as usize) {
        super::key_add_edge::note_old_carrier(word, record.keys());
    }
    raw.cast()
}

#[inline]
unsafe fn finish_header(object: *mut ObjectHeader, word: LayoutWord) {
    (*object).class_id = 0;
    super::layout_desc::debug_assert_word_admits(object, 0, word);
    (*object).parent_class_id = word.0;
    shapes::log_stamped_shape_keys(word.0);
    // GC_STORE_AUDIT(INIT): unpublished fresh object has no metadata.
    *crate::meta_slot_of!(crate::meta_obj_runtime_born!(object)) = ptr::null_mut();
    shapes::store_kind::premark_plain_ordinary(object);
}

/// The slots of `object`, which has `width`, from `count` on.
#[inline]
pub(super) unsafe fn initialize_slack(object: *mut ObjectHeader, count: usize, width: usize) {
    for slot in count..width {
        // GC_STORE_AUDIT(INIT): untraced birth-width slack is undefined.
        fields(object)
            .cast_mut()
            .add(slot)
            .write(crate::value::TAG_UNDEFINED);
    }
}

#[cold]
#[inline(never)]
#[optimize(size)]
unsafe fn generic(prefix: f64, source: f64, tail: u32) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    // The source's own key count is unknown here (a proxy, an accessor or
    // dictionary source, an array, a primitive): reserve the literal's tail only.
    let target = if prefix.to_bits() == crate::value::TAG_UNDEFINED {
        crate::value::js_nanbox_pointer(js_object_alloc_plain(tail) as i64)
    } else {
        prefix
    };
    js_object_literal_spread(target, source.get_nanbox_f64())
}
