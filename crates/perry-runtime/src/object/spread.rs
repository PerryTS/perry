//! Object spread in a literal, copied by the source's layout. The layout the
//! copy is born on is a step of the source's own shape (`ShapeSteps::spreads`):
//! it depends on the layout of the object so far and on the static keys around
//! the spread. The agent remembers the steps it took lately ([`Spreads`]), and
//! the emitted code makes a copy it finds there without a call to this module. A
//! source the layout does not answer for takes the generic
//! CopyDataProperties.
use super::header::meta_form_alloc_bytes;
use super::*;
use crate::codegen_abi::LayoutWord;
use crate::object::shapes::LayoutFacts;
use shapes::{SpreadKeys, SpreadNames};

mod rest;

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

/// Whether the shape of `value` proves that reading its own keys runs no code
/// of the program and that they are all it has ([`source_record`]).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_is_plain_data(value: f64) -> i32 {
    i32::from(source_record(value).is_some())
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

/// The first store into slot `slot` of the newborn `object`, whose birth
/// (`born_on`) left it unwritten.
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
        crate::gc::runtime_store_newborn_jsvalue_slot(object as usize, address as usize, bits);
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
///
/// # Safety
/// `prefix` and `source` must be live JavaScript values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_spread_fresh(prefix: f64, source: f64, tail: u32) -> f64 {
    let keys = SpreadKeys::room_for(tail);
    spread_with_keys(prefix, source, keys, ptr::null()).0
}

/// One spread of an object literal with the static keys around it
/// ([`SpreadKeys`]). `prefix` is what the literal is so far, or undefined; only
/// then are there keys before the spread, and `before` holds their values. The
/// result has a slot for every key after the spread: `after` receives them,
/// one byte each, for the values that are evaluated next, with 255 for a key
/// that has to be defined by name.
///
/// # Safety
/// `names` is the literal's constant, `before` holds the values
/// it counts, and `after` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_spread_keys(
    prefix: f64,
    source: f64,
    names: *const SpreadNames,
    before: *const f64,
    after: *mut u64,
) -> f64 {
    let keys = SpreadKeys {
        packed: names as usize,
        counts: (*names).counts,
    };
    let (object, slots) = spread_with_keys(prefix, source, keys, before);
    // GC_STORE_AUDIT(POINTER_FREE): slot numbers, in the caller's frame.
    after.write(slots);
    object
}

/// Define the key of a literal that [`js_object_spread_keys`] gave `slot`.
///
/// # Safety
/// `object` is that literal, unfinished, and the slot is its key's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_literal_store(object: f64, key: f64, value: f64, slot: u32) {
    if slot == NO_SLOT as u32 {
        js_object_literal_define(object, key, value);
        return;
    }
    let object = crate::value::js_nanbox_get_pointer(object) as *mut ObjectHeader;
    js_object_set_field(object, slot, JSValue::from_bits(value.to_bits()));
}

/// The slot byte of a key that is defined by name.
const NO_SLOT: u64 = perry_abi::spread_table::NO_SLOT;

unsafe fn spread_with_keys(
    prefix: f64,
    source: f64,
    keys: SpreadKeys,
    before: *const f64,
) -> (f64, u64) {
    if let Some(copied) = copy_by_layout(prefix, source, keys, before) {
        return copied;
    }
    if prefix.to_bits() != crate::value::TAG_UNDEFINED {
        return (js_object_literal_spread(prefix, source), u64::MAX);
    }
    if keys.before() != 0 {
        let target = born_with_keys_before(keys, before);
        return (js_object_literal_spread(target, source), u64::MAX);
    }
    let room = keys.after() + keys.room();
    let value = JSValue::from_bits(source.to_bits());
    if value.is_undefined() || value.is_null() || value.is_bool() {
        let empty = js_object_alloc_plain(room);
        return (crate::value::js_nanbox_pointer(empty as i64), u64::MAX);
    }
    if let Some(result) = accessor_spread(source, room) {
        return (result, u64::MAX);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    // The source's own key count is unknown here (a proxy, an accessor or
    // dictionary source, an array, a primitive): reserve the literal's own
    // keys only.
    let target = crate::value::js_nanbox_pointer(js_object_alloc_plain(room) as i64);
    let result = js_object_literal_spread(target, source.get_nanbox_f64());
    (result, u64::MAX)
}

/// The object of the `values` of a literal's keys before its spread, with room
/// for the keys after it: what the literal is before a source that cannot be
/// copied by layout. Nothing collects here, so the callers need no roots.
unsafe fn born_with_keys_before(keys: SpreadKeys, values: *const f64) -> f64 {
    let known = Spreads::get(KEYS_BEFORE, keys).and_then(|way| {
        // No step keeps this layout: it is asked for, and an id is never reused.
        let word = (way.layout >> 32) as u32;
        shapes::shape_record_for_word(LayoutWord(word)).map(|record| (word, record))
    });
    let born = known.map(|(word, record)| (born_on(LayoutWord(word), record), record));
    if let Some((result, record)) = born.filter(|(result, _)| !result.is_null()) {
        for at in 0..keys.before() as usize {
            copy_value(result, at, (*values.add(at)).to_bits());
        }
        let width = birth_width(record.live_inline_slot_count(), 0);
        initialize_slack(result, keys.before() as usize, width);
        return crate::value::js_nanbox_pointer(result as i64);
    }
    let _suppress = crate::gc::GcSuppressScope::new();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let none = crate::value::js_nanbox_pointer(js_object_alloc_plain(0) as i64);
    let (result, _) = copy_by_layout(undefined, none, keys.only_before(), values)
        .expect("an object without keys is copied by its layout");
    let object = crate::value::js_nanbox_get_pointer(result) as *const ObjectHeader;
    Spreads::learn(SpreadWay::of(KEYS_BEFORE, (*object).shape_word()), keys);
    result
}

/// The [`SpreadWay::key`] of [`born_with_keys_before`]'s entry. Every layout
/// word has `LAYOUT_TAG`, so it answers for no source.
const KEYS_BEFORE: u64 = 1;

/// The copies this agent made lately, for the emitted copy (`perry-codegen`'s
/// `expr::object_spread`, which reads this layout): a step of a shape, by the
/// source's layout, the prefix object's and the literal. A row answers for a
/// source on its layout only. The target is a cache carrier when a row takes
/// it, and a complete trace keeps it while the source's shape lives
/// (`ShapeSteps::spreads`); a partial one may have missed that shape, and the
/// table goes ([`forget_copies`]). So a row never names a layout that is gone.
/// A copy is in one of the rows from its own on (`spread_table::PROBES`),
/// before the first empty one, or in none: no row is emptied alone.
struct Spreads(*mut SpreadWay);

crate::perry_thread_local! {
    static SPREADS: std::cell::RefCell<Spreads> =
        const { std::cell::RefCell::new(Spreads(ptr::null_mut())) };
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct SpreadWay {
    /// The source's layout word, and above it the prefix object's or 0. 0 for
    /// an empty row.
    key: u64,
    /// The address of the literal's [`SpreadNames`], with [`NOT_PLAIN`].
    literal: usize,
    /// The GC header of the result.
    header: u64,
    /// The result's layout word, above its class id 0.
    layout: u64,
    /// How many of the source's slots are copied.
    count: u8,
    /// The slot of the first, [`NO_SLOT`] when `map` has the slot of each.
    base: u8,
    /// The slots of the result.
    width: u8,
    /// The slots below have a value of a key before or of the source.
    filled: u8,
    /// How many of the slots come from the keys before.
    prefix: u8,
    /// [`MAY_LACK_KEY`] and [`MAY_OVERFLOW`].
    checks: u8,
    after: u64,
    map: u64,
    /// The page heap's bump state for the result and the bytes of its cell
    /// (`spread_table::birth`).
    birth: u64,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    use perry_abi::spread_table as abi;
    use std::mem::{offset_of, size_of};
    assert!(size_of::<SpreadWay>() == abi::ROW_BYTES);
    assert!(
        offset_of!(SpreadWay, key) == abi::KEY && offset_of!(SpreadWay, literal) == abi::LITERAL
    );
    assert!(offset_of!(SpreadWay, header) == abi::HEADER);
    assert!(offset_of!(SpreadWay, layout) == abi::LAYOUT);
    assert!(offset_of!(SpreadWay, count) == abi::FACTS);
    assert!(offset_of!(SpreadWay, base) == abi::FACTS + abi::BASE as usize / 8);
    assert!(offset_of!(SpreadWay, width) == abi::FACTS + abi::WIDTH as usize / 8);
    assert!(offset_of!(SpreadWay, filled) == abi::FACTS + abi::FILLED as usize / 8);
    assert!(offset_of!(SpreadWay, prefix) == abi::FACTS + abi::PREFIX as usize / 8);
    assert!(offset_of!(SpreadWay, checks) == abi::FACTS + abi::CHECK_BITS as usize / 8);
    assert!(offset_of!(SpreadWay, after) == abi::AFTER && offset_of!(SpreadWay, map) == abi::MAP);
    assert!(offset_of!(SpreadWay, birth) == abi::BIRTH);
    assert!(cfg!(target_endian = "little"));
};

/// The bit of [`SpreadWay::literal`] for a row the emitted copy has to look at
/// closer: one with checks or with a map.
const NOT_PLAIN: usize = perry_abi::spread_table::NOT_PLAIN;
/// A source lacks a key where its slot holds the hole: that is another copy.
const MAY_LACK_KEY: u8 = perry_abi::spread_table::MAY_LACK_KEY;
/// The source's word has the shadow bit: it has an overflow unless it has no
/// meta record.
const MAY_OVERFLOW: u8 = perry_abi::spread_table::MAY_OVERFLOW;

/// The most slots of a result that the emitted copy makes.
const COPY_SLOTS: usize = 62;

/// [`MAY_OVERFLOW`] for a source whose word alone does not rule out an overflow
/// table; the caller found none, but another object may share the word.
unsafe fn shadow_check(source: *const ObjectHeader) -> u8 {
    if overflow::shadowed(source) {
        MAY_OVERFLOW
    } else {
        0
    }
}

impl SpreadWay {
    /// A row that only holds a layout for this module.
    fn of(key: u64, layout: u32) -> SpreadWay {
        SpreadWay {
            key,
            literal: 0,
            header: 0,
            layout: u64::from(layout) << 32,
            count: 0,
            base: 0,
            width: 0,
            filled: 0,
            prefix: 0,
            checks: 0,
            after: u64::MAX,
            map: 0,
            birth: 0,
        }
    }
}

impl SpreadWay {
    /// A young cell may carry this row's layout and nothing else name it: note
    /// it for the open marking cycle. A retired layout has no record.
    unsafe fn note_layout(&self) {
        let word = LayoutWord((self.layout >> 32) as u32);
        if shapes::shape_record_for_word(word).is_some() {
            shapes::log_stamped_shape_keys(word.0);
        }
    }
}

impl Spreads {
    /// The rows a copy may be in.
    fn rows(key: u64, keys: SpreadKeys) -> impl Iterator<Item = usize> {
        let first = perry_abi::spread_table::row(key as u32, (key >> 32) as u32, keys.counts);
        (0..perry_abi::spread_table::PROBES)
            .map(move |at| (first + at) % perry_abi::spread_table::ROWS)
    }

    fn get(key: u64, keys: SpreadKeys) -> Option<SpreadWay> {
        SPREADS.with(|table| {
            let table = table.borrow();
            if table.0.is_null() {
                return None;
            }
            // SAFETY: the table has `ROWS` rows.
            Self::rows(key, keys)
                .map(|at| unsafe { *table.0.add(at) })
                .take_while(|way| way.key != 0)
                .find(|way| way.key == key && way.literal & !NOT_PLAIN == keys.packed)
        })
    }

    /// Remember `way` for the literal of `keys`, when they are all of its keys.
    unsafe fn learn(mut way: SpreadWay, keys: SpreadKeys) {
        let constant = keys.packed as *const SpreadNames;
        if constant.is_null() || (*constant).counts != keys.counts {
            return;
        }
        let plain = way.checks == 0 && u64::from(way.base) != NO_SLOT;
        way.literal = keys.packed | if plain { 0 } else { NOT_PLAIN };
        let total = crate::gc::GC_HEADER_SIZE + meta_form_alloc_bytes(way.width as usize);
        way.header = u64::from(crate::gc::GC_TYPE_OBJECT)
            | u64::from(crate::gc::GC_FLAG_ARENA) << 8
            | u64::from(crate::gc::OBJ_FLAG_PLAIN_ORDINARY) << 16
            | (total as u64) << 32;
        way.birth = perry_abi::spread_table::birth(total);
        SPREADS.with(|table| {
            let table = &mut *table.borrow_mut();
            if table.0.is_null() {
                table.0 = std::alloc::alloc_zeroed(Self::memory()).cast();
                assert!(!table.0.is_null(), "no memory for the spread table");
                crate::agent_ptrs::publish_spreads(table.0.cast_const().cast());
            }
            let free = Self::rows(way.key, keys).find(|&at| {
                let old = &*table.0.add(at);
                old.key == 0 || (old.key == way.key && old.literal & !NOT_PLAIN == keys.packed)
            });
            let at = free.or_else(|| Self::rows(way.key, keys).next()).unwrap();
            table.put(at, way);
        });
    }

    /// Row `at` becomes `way`. The emitted copy stamps a row's layout without a
    /// note: the table carries it. What it stops naming is noted here.
    unsafe fn put(&self, at: usize, way: SpreadWay) {
        let old = &*self.0.add(at);
        if old.key != 0
            && old.layout != way.layout
            && !crate::pheap::cmark::sabotaged(crate::pheap::cmark::SAB_NORAWNOTE)
        {
            old.note_layout();
        }
        // GC_STORE_AUDIT(POINTER_FREE): layout words and an address of the program, in
        // native memory.
        self.0.add(at).write(way);
    }

    fn memory() -> std::alloc::Layout {
        std::alloc::Layout::array::<SpreadWay>(perry_abi::spread_table::ROWS).unwrap()
    }
}

/// Drop the agent's table. A copy asks for its step's target again, and takes
/// a row again.
pub(super) fn forget_copies() {
    SPREADS.with(|table| *table.borrow_mut() = Spreads(ptr::null_mut()));
}

/// A row of the table names the layout `id`, in place of the one that did.
#[cfg(test)]
pub(crate) fn test_spread_row(id: u32) {
    SPREADS.with(|table| unsafe {
        let mut table = table.borrow_mut();
        if table.0.is_null() {
            // SAFETY: `ROWS` rows, zeroed as `learn` makes them.
            table.0 = std::alloc::alloc_zeroed(Spreads::memory()).cast();
            crate::agent_ptrs::publish_spreads(table.0.cast_const().cast());
        }
        table.put(0, SpreadWay::of(1, id));
    });
}

/// The end of a marking cycle, while its log is open: a young cell no
/// collection has scanned may carry the layout of any row, also of one whose
/// source layout is dead. Each is noted, and the table is dropped: what no
/// copy asks for again is held for this one cycle only.
pub(crate) fn note_copies_at_cycle_end() {
    SPREADS.with(|table| {
        let table = table.borrow();
        if table.0.is_null() {
            return;
        }
        for at in 0..perry_abi::spread_table::ROWS {
            // SAFETY: the table has `ROWS` rows; a layout word is a live or a
            // retired row's, which the note tells apart.
            unsafe {
                let way = &*table.0.add(at);
                if way.key != 0 {
                    way.note_layout();
                }
            }
        }
    });
    forget_copies();
}

/// Whether a row has a copy onto `layout`.
#[cfg(test)]
pub(super) use rest::js_object_rest_keys;

#[cfg(test)]
pub(super) fn remembers(layout: LayoutWord) -> bool {
    SPREADS.with(|table| {
        let table = table.borrow();
        !table.0.is_null()
            && (0..perry_abi::spread_table::ROWS)
                // SAFETY: the table has `ROWS` rows.
                .map(|at| unsafe { *table.0.add(at) })
                .any(|way| way.key != 0 && way.layout == u64::from(layout.0) << 32)
    })
}

impl Drop for Spreads {
    fn drop(&mut self) {
        if !self.0.is_null() {
            crate::agent_ptrs::publish_spreads(ptr::null());
            // SAFETY: allocated by `learn` with this layout.
            unsafe { std::alloc::dealloc(self.0.cast(), Self::memory()) };
        }
    }
}

crate::cteval!(pure);
/// [`js_object_spread_fresh`] for a spread that comes first in its literal.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_spread_fresh_leading(
    _prefix: f64,
    source: f64,
    tail: u32,
) -> f64 {
    js_object_spread_fresh(f64::from_bits(crate::value::TAG_UNDEFINED), source, tail)
}

/// Does an `Object.assign` of `source` into a new object, with no prototype in
/// the way, copy what a leading spread copies? The layout proves plain data
/// keys only, so nothing the program wrote runs, and no key is `__proto__`,
/// which an assignment does not define.
pub(super) unsafe fn assigns_as_spread(source: f64) -> bool {
    let Some((object, _, record)) = source_record(source) else {
        return false;
    };
    let keys = ObjectKeys::new(
        record.keys() as usize as *mut ArrayHeader,
        record.logical_key_count(),
    );
    !overflow::has_overflow(object)
        && !(0..keys.count())
            .any(|at| crate::proto_key_guard::key_is_proto(f64::from_bits(keys.get(at).bits())))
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
    let mut values = crate::gc::RootedSlice::with_capacity(count as usize);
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
                match field_get_set::call_getter(crate::value::js_nanbox_pointer(src as i64), acc) {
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
/// is enumerable string-keyed data, and the slots of the keys after it. `None`
/// (nothing was written) for accessors, symbols, hidden keys, exotic kinds and
/// per-object descriptors.
#[inline]
unsafe fn copy_by_layout(
    prefix: f64,
    source: f64,
    keys: SpreadKeys,
    before: *const f64,
) -> Option<(f64, u64)> {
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
        || keys.before() + keys.after() != 0
        || !record.spread_same_layout()
        || record.logical_key_count().saturating_add(keys.room()) > inline
        || !overflow::table(object).is_null()
    {
        return copy_to_target(prefix, object, word, record, keys, before, 0);
    }
    let result = born_on(LayoutWord(word), record);
    if result.is_null() {
        return copy_suppressed(prefix, source, keys, before);
    }
    for slot in 0..inline as usize {
        copy_value(result, slot, *fields(object).add(slot));
    }
    let width = birth_width(inline, 0);
    initialize_slack(result, inline as usize, width);
    if width <= COPY_SLOTS {
        let way = SpreadWay {
            count: inline as u8,
            width: width as u8,
            filled: inline as u8,
            checks: shadow_check(object),
            ..SpreadWay::of(u64::from((*object).parent_class_id), word)
        };
        Spreads::learn(way, keys);
    }
    Some((crate::value::js_nanbox_pointer(result as i64), u64::MAX))
}

/// [`copy_by_layout`] where it has to make a layout or to leave the open
/// block. A collection owed there waits until the result is written: before
/// that the objects have no roots, the slots hold what was in the memory, and
/// nothing carries a new layout, which a full trace then retires.
#[cold]
#[inline(never)]
#[optimize(size)]
unsafe fn copy_suppressed(
    prefix: f64,
    source: f64,
    keys: SpreadKeys,
    before: *const f64,
) -> Option<(f64, u64)> {
    let _suppress = crate::gc::GcSuppressScope::new();
    copy_by_layout(prefix, source, keys, before)
}

/// [`copy_by_layout`] of a source whose own layout is not the result's: the
/// result is born on the layout the source's shape steps to. Bit `at` of
/// `excluded`: the copy leaves the key at that position out, which only a
/// caller that holds collection off may ask for.
#[inline(never)]
unsafe fn copy_to_target(
    prefix: f64,
    object: *const ObjectHeader,
    word: u32,
    record: shapes::ShapeRecordRef,
    keys: SpreadKeys,
    values: *const f64,
    excluded: u64,
) -> Option<(f64, u64)> {
    debug_assert!(excluded == 0 || crate::gc::gc_is_suppressed());
    if !record.spread_by_layout() {
        return None;
    }
    let leading = prefix.to_bits() == crate::value::TAG_UNDEFINED;
    let mut source = Copied::new(object, word, record);
    source.absent = excluded;
    let table = overflow::table(object);
    if !table.is_null() {
        return if excluded == 0 && leading && keys.before() == 0 && record.spread_same_layout() {
            clone_table(&source, table, keys.after() + keys.room()).map(|copy| (copy, u64::MAX))
        } else {
            None
        };
    }
    let optional = record.summary() & key_attrs::SUMMARY_HOLES != 0;
    if optional {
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
        keys,
        absent: source.absent,
    };
    let again = || {
        let source = crate::value::js_nanbox_pointer(object as i64);
        copy_suppressed(prefix, source, keys, values)
    };
    let known = record.spread_target(step);
    let (record, target, kept) = match known {
        Some((record, target)) => (record, target, true),
        None if crate::gc::gc_is_suppressed() => mint_result(before, &source, step),
        None => return again(),
    };
    let result = born_on(target.layout, record);
    if result.is_null() {
        return again();
    }
    let first = before.map_or(keys.before(), |before| before.count);
    match &before {
        Some(before) => before.copy_into(result, 0),
        None => {
            for at in 0..first as usize {
                copy_value(result, at, (*values.add(at)).to_bits());
            }
        }
    }
    let width = birth_width(record.live_inline_slot_count(), 0);
    let mut map = 0;
    if target.base != u32::MAX {
        source.copy_into(result, target.base);
        initialize_slack(
            result,
            first.max(target.base + source.count) as usize,
            width,
        );
    } else {
        initialize_slack(result, first as usize, width);
        let positions = crate::array::array_elements_ptr(record.keys() as usize as *const _);
        // A key of the source is the next one after the keys before it, or
        // repeats one of those (`mint_result`).
        let mut next = first;
        for position in (0..source.count).filter(|&at| !source.is_absent(at)) {
            let key = *source.keys().add(position as usize);
            let left = record.logical_key_count() - next;
            let slot = match key_position(positions.add(next as usize), left.min(1), key) {
                Some(_) => {
                    next += 1;
                    next - 1
                }
                None => key_position(positions, first, key)?,
            };
            copy_value(result, slot as usize, source.value(position));
            if position < 8 {
                map |= u64::from(slot) << (8 * position);
            }
        }
    }
    let in_place = |copied: &Copied| copied.count <= copied.inline && !copied.slots_keyed;
    if kept
        && source.absent == 0
        && width <= COPY_SLOTS
        && in_place(&source)
        && before
            .as_ref()
            .is_none_or(|before| in_place(before) && !overflow::shadowed(before.object))
        && (target.base != u32::MAX || source.count <= 8)
    {
        let key = u64::from((*object).parent_class_id) | u64::from(step.prefix) << 32;
        let way = SpreadWay {
            count: source.count as u8,
            base: target.base.min(NO_SLOT as u32) as u8,
            width: width as u8,
            filled: first.max(target.base.saturating_add(source.count)).min(255) as u8,
            prefix: first as u8,
            checks: shadow_check(object) | if optional { MAY_LACK_KEY } else { 0 },
            after: target.after,
            map,
            ..SpreadWay::of(key, target.layout.0)
        };
        shapes::note_cache_carrier_record(record);
        Spreads::learn(way, keys);
    }
    Some((crate::value::js_nanbox_pointer(result as i64), target.after))
}

/// The layout of `before`'s keys or those of `step` before the spread, then
/// `source`'s, then those after the spread, each key once, with room for the
/// keys to come: the step [`copy_to_target`] did not find on the source's
/// shape. Room the source has past its own keys counts toward that, so
/// `s = { ...s, [k]: v }` in a loop keeps one layout. The flag tells whether the
/// source's shape has the step from now on. The caller holds collection off
/// until an object carries the layout.
#[cold]
#[inline(never)]
#[optimize(size)]
unsafe fn mint_result(
    before: Option<Copied>,
    source: &Copied,
    step: shapes::SpreadStep,
) -> (shapes::ShapeRecordRef, shapes::SpreadTarget, bool) {
    debug_assert!(crate::gc::gc_is_suppressed());
    let _census = crate::snap_census::first_use();
    let record = source.record;
    let mut inline = source.inline;
    let mut room = step.keys.room();
    let mut base = 0;
    let mut after = u64::MAX;
    let own_keys = step.keys.before() + step.keys.after();
    let keys_changed = own_keys != 0 || source.absent != 0;
    let (keys, rep) =
        if before.is_none() && !keys_changed && record.summary() == 0 && !source.slots_keyed {
            let rep = field_rep::normalized_without_special(record.rep());
            (
                record.keys_view_of(source.count),
                rep & field_rep::lanes_below(source.count),
            )
        } else {
            let names = step.keys.names();
            let (names_before, names_after) = names.split_at(step.keys.before() as usize);
            let names_after = &names_after[..step.keys.after() as usize];
            if room == 0 {
                // No key is added in this literal: the source's slack stays its own.
                inline = 0;
            }
            let atom = |name: &&[u8]| {
                JSValue::string_ptr(crate::string::property_atom_from_bytes(name).cast_mut()).bits()
            };
            let mut words: Vec<u64> = names_before.iter().map(atom).collect();
            if let Some(before) = before {
                inline = 0;
                words.extend((0..before.count as usize).map(|at| *before.keys().add(at)));
            }
            // The source's keys are distinct: one can repeat only a key before
            // the spread, whose place it keeps.
            let first = words.len() as u32;
            let mut slots = Vec::with_capacity(source.count as usize);
            for at in (0..source.count).filter(|&at| !source.is_absent(at)) {
                let key = *source.keys().add(at as usize);
                let known = key_position(words.as_ptr(), first, key);
                slots.push(known.unwrap_or_else(|| {
                    words.push(key);
                    words.len() as u32 - 1
                }));
            }
            base = slots.first().copied().unwrap_or(0);
            if source.absent != 0 || !slots.iter().copied().eq(base..base + slots.len() as u32) {
                base = u32::MAX;
            }
            if words.len() + names_after.len() < NO_SLOT as usize {
                for (at, name) in names_after.iter().enumerate() {
                    let key = atom(name);
                    let known = key_position(words.as_ptr(), words.len() as u32, key);
                    let slot = known.unwrap_or_else(|| {
                        words.push(key);
                        words.len() as u32 - 1
                    });
                    after &= !((NO_SLOT ^ u64::from(slot)) << (8 * at));
                }
            } else {
                room += names_after.len() as u32;
            }
            let proof =
                canonical_keys::SharedLayout::of_receiver(source.object.cast_mut()).unwrap();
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
    let room = inline.saturating_sub(keys.count()).max(room);
    let minted = shapes::shapes_minted();
    let layout = LayoutWord(intern_result(keys, rep, room));
    let target = shapes::SpreadTarget {
        layout,
        base,
        after,
    };
    // A layout made just now may be this copy's alone (`{ ...acc, [k]: v }`
    // in a loop): only one that was there already is worth a step.
    let kept = shapes::shapes_minted() == minted;
    if kept {
        record.note_spread_target(step, target);
    }
    (shapes::shape_record_for_word(layout).unwrap(), target, kept)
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
    let width = birth_width(slots, tail);
    let size = meta_form_alloc_bytes(width);
    let result = crate::arena::arena_alloc_gc(size, 8, crate::gc::GC_TYPE_OBJECT).cast();
    finish_header(result, LayoutWord(source.word));
    for slot in 0..slots as usize {
        copy_value(result, slot, *fields(source.object).add(slot));
    }
    initialize_slack(result, slots as usize, width);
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
        LayoutFacts {
            logical_key_count: keys.count(),
            live_inline_slot_count: keys.count().saturating_add(tail),
            semantic_generation: 0,
            object_kind: shapes::ShapeObjectKind::Ordinary,
            hole_count: 0,
            proto_id: shapes::PROTO_ID_DEFAULT,
        },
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
