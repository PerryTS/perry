//! Charter step 3, accessor stage: an accessor property's getter/setter pair
//! lives in the VALUE SLOT of the key on the object that owns it (V8's
//! `AccessorPair`), not in an address-keyed side table.
//!
//! The key's attribute entry (`key_attrs.rs`) says the key is an accessor;
//! the slot says which functions. So a read that resolves to an accessor on
//! a prototype is: compare the receiver's ShapeId, load the holder's slot,
//! call the getter — the shape proves the entry, the slot names the function.
//!
//! # Representation
//!
//! A pair is a small runtime-internal `GC_TYPE_ARRAY` of [`PAIR_LEN`] words:
//!
//! | word | holds |
//! |---|---|
//! | [`PAIR_GET`] | the getter as a NaN-boxed closure, or `undefined` |
//! | [`PAIR_SET`] | the setter as a NaN-boxed closure, or `undefined` |
//! | [`PAIR_RAW_GET`] | a class getter's compiled entry (its address bits, see below), or 0 |
//! | [`PAIR_RAW_SET`] | a class setter's compiled entry (its address bits, see below), or 0 |
//!
//! A compiled entry has one of two calling conventions, and the word says
//! which. An INSTANCE accessor's entry takes the receiver as a parameter
//! (`fn(this) -> value` / `fn(this, v)`); its word is the bare address. A
//! STATIC accessor's entry (a ClassBody `static get`/`static set`, installed
//! on the class function object) takes no receiver (`fn() -> value` /
//! `fn(v)`, `this` armed by the caller); its word carries
//! [`STATIC_ENTRY_BIT`] above the address. Decoding splits the two into
//! different [`Accessor`] fields, so a reader that calls with the receiver
//! as a parameter (`raw_get`/`raw_set`) is never handed a static entry.
//!
//! The two closure words are ordinary traced slots. The raw entries are code
//! addresses stored as their plain bits: an address below 2^48 has none of the
//! NaN-box tag bits set, so the collector reads the word as a (subnormal) JS
//! Number and never follows it, and a cache hit uses it without conversion. A class accessor keeps both forms: the closure is what
//! reflection hands out (`getOwnPropertyDescriptor(C.prototype, k).get`), the
//! raw entry is what an inline cache calls with the receiver as `this`.
//!
//! A pair is NEVER a JS value. It is reachable only through a slot whose
//! key's entry carries `ENTRY_ACCESSOR`, and every reader of such a slot goes
//! through [`slot_accessor`]; a raw slot reader that has not asked the key's
//! entry must treat an accessor key's slot as having no data value (see
//! `key_attrs::object_slot_data`).

use crate::array::ArrayHeader;
use crate::value::{POINTER_MASK, POINTER_TAG, TAG_MASK, TAG_UNDEFINED};

pub(crate) use perry_abi::{
    ACCESSOR_PAIR_GET as PAIR_GET, ACCESSOR_PAIR_LEN as PAIR_LEN,
    ACCESSOR_PAIR_RAW_GET as PAIR_RAW_GET, ACCESSOR_PAIR_RAW_SET as PAIR_RAW_SET,
    ACCESSOR_PAIR_SET as PAIR_SET,
};

/// The functions of one accessor property.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Accessor {
    /// NaN-boxed getter closure bits, 0 when absent.
    pub get: u64,
    /// NaN-boxed setter closure bits, 0 when absent.
    pub set: u64,
    /// An instance class getter's compiled entry `fn(this) -> value`, 0 when
    /// absent.
    pub raw_get: usize,
    /// An instance class setter's compiled entry `fn(this, v)`, 0 when absent.
    pub raw_set: usize,
    /// A static class getter's compiled entry `fn() -> value` (`this` armed
    /// by the caller), 0 when absent. Never set together with `raw_get`.
    pub static_get: usize,
    /// A static class setter's compiled entry `fn(v)` (`this` armed by the
    /// caller), 0 when absent. Never set together with `raw_set`.
    pub static_set: usize,
}

/// Largest code address a raw word can hold: below it no NaN-box tag bit is
/// set, so the word is a Number to the collector.
const RAW_ADDRESS_LIMIT: u64 = 1 << 48;

/// Marks a raw word's entry as a STATIC accessor's (`fn()` / `fn(v)`, no
/// receiver parameter). It sits just above the address bits and below every
/// NaN-box tag bit, so the word is still a Number to the collector.
pub(crate) const STATIC_ENTRY_BIT: u64 = RAW_ADDRESS_LIMIT;

/// The word for one half: its instance entry `raw`, or its static entry
/// `stat` tagged with [`STATIC_ENTRY_BIT`]; a half has at most one.
#[inline]
fn raw_word(raw: usize, stat: usize) -> u64 {
    debug_assert!(raw == 0 || stat == 0);
    debug_assert!((raw as u64) < RAW_ADDRESS_LIMIT && (stat as u64) < RAW_ADDRESS_LIMIT);
    if raw != 0 && (raw as u64) < RAW_ADDRESS_LIMIT {
        raw as u64
    } else if stat != 0 && (stat as u64) < RAW_ADDRESS_LIMIT {
        stat as u64 | STATIC_ENTRY_BIT
    } else {
        0
    }
}

/// A raw word's INSTANCE entry, 0 when it holds none (or a static one).
#[inline]
fn raw_of(word: u64) -> usize {
    if word < RAW_ADDRESS_LIMIT {
        word as usize
    } else {
        0
    }
}

/// A raw word's STATIC entry, 0 when it holds none (or an instance one).
#[inline]
fn static_of(word: u64) -> usize {
    if word & !(RAW_ADDRESS_LIMIT - 1) == STATIC_ENTRY_BIT {
        (word & (RAW_ADDRESS_LIMIT - 1)) as usize
    } else {
        0
    }
}

#[inline]
fn closure_word(bits: u64) -> u64 {
    if bits == 0 {
        TAG_UNDEFINED
    } else {
        bits
    }
}

#[inline]
fn closure_of(word: u64) -> u64 {
    if word & TAG_MASK == POINTER_TAG && word & POINTER_MASK != 0 {
        word
    } else {
        0
    }
}

/// Allocate a pair holding `acc`.
///
/// # Safety
/// May collect: the caller roots what it holds. `acc`'s closures are live.
pub(crate) unsafe fn pair_new(acc: Accessor) -> *mut ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let get = scope.root_nanbox_u64(closure_word(acc.get));
    let set = scope.root_nanbox_u64(closure_word(acc.set));
    let pair = crate::array::js_array_alloc_key_list(PAIR_LEN as u32, false);
    let w = crate::array::array_elements_ptr(pair);
    // GC_STORE_AUDIT(INIT): an unpublished array; its layout is rebuilt from
    // the slots below, after `length` covers them, before anything can read it.
    *w.add(PAIR_GET) = get.get_nanbox_u64();
    *w.add(PAIR_SET) = set.get_nanbox_u64();
    *w.add(PAIR_RAW_GET) = raw_word(acc.raw_get, acc.static_get);
    *w.add(PAIR_RAW_SET) = raw_word(acc.raw_set, acc.static_set);
    (*pair).length = PAIR_LEN as u32;
    crate::object::gc_slots::rebuild_array_layout_from_slots(pair);
    debug_assert!(
        !crate::gc::image_cells::is_image_cell(pair as usize),
        "accessor_pair: image cell parent"
    );
    if crate::arena::pointer_in_old_gen(pair as usize) {
        for i in [PAIR_GET, PAIR_SET] {
            let slot = w.add(i);
            crate::gc::runtime_write_barrier_slot(pair as usize, slot as usize, *slot);
        }
    }
    pair
}

/// A layout accessor's stored value. Only pair allocation can produce it.
pub struct LayoutPair<const GET: bool, const SET: bool>(*mut ArrayHeader);

impl<const GET: bool, const SET: bool> super::slot_value::SlotValue for LayoutPair<GET, SET> {
    fn bits(self) -> f64 {
        crate::value::js_nanbox_pointer(self.0 as i64)
    }
}

impl LayoutPair<true, false> {
    pub(crate) unsafe fn get(get: *mut crate::closure::ClosureHeader) -> Self {
        Self(pair_new(Accessor {
            get: crate::value::js_nanbox_pointer(get as i64).to_bits(),
            ..Default::default()
        }))
    }
}

#[cfg(test)]
impl LayoutPair<false, true> {
    pub(crate) unsafe fn set(set: *mut crate::closure::ClosureHeader) -> Self {
        Self(pair_new(Accessor {
            set: crate::value::js_nanbox_pointer(set as i64).to_bits(),
            ..Default::default()
        }))
    }
}

impl LayoutPair<true, true> {
    /// Both closures and the receiver are rooted by the caller.
    pub(crate) unsafe fn both(
        get: *mut crate::closure::ClosureHeader,
        set: *mut crate::closure::ClosureHeader,
    ) -> Self {
        Self(pair_new(Accessor {
            get: crate::value::js_nanbox_pointer(get as i64).to_bits(),
            set: crate::value::js_nanbox_pointer(set as i64).to_bits(),
            ..Default::default()
        }))
    }
}

/// The accessor a pair value (a NaN-boxed pointer to a pair) holds, or
/// `None` when `value` is not a pair — an accessor key whose slot was never
/// given one reads as an accessor with neither half.
///
/// # Safety
/// `value` is the slot value of a key whose entry carries `ENTRY_ACCESSOR`.
pub(crate) unsafe fn pair_of_value(value: u64) -> Option<Accessor> {
    if value & TAG_MASK != POINTER_TAG {
        return None;
    }
    let pair = (value & POINTER_MASK) as *const ArrayHeader;
    let header = crate::value::addr_class::pointer_value_header(value)?;
    if crate::gc_type_is_not_array!(header.obj_type) || (*pair).length as usize != PAIR_LEN {
        return None;
    }
    let w = crate::array::array_elements_ptr(pair);
    let (raw_get_word, raw_set_word) = (*w.add(PAIR_RAW_GET), *w.add(PAIR_RAW_SET));
    Some(Accessor {
        get: closure_of(*w.add(PAIR_GET)),
        set: closure_of(*w.add(PAIR_SET)),
        raw_get: raw_of(raw_get_word),
        raw_set: raw_of(raw_set_word),
        static_get: static_of(raw_get_word),
        static_set: static_of(raw_set_word),
    })
}

/// The getter half of the pair `value` holds, as its two raw words: the
/// [`PAIR_GET`] word (a NaN-boxed closure, or not a pointer when absent) and
/// the [`PAIR_RAW_GET`] word (see [`raw_get_is_class_entry`]). `None` when
/// `value` is not a pair. Two loads; the caller decodes only what it needs.
///
/// # Safety
/// `value` is the slot value of a key whose entry carries `ENTRY_ACCESSOR`.
#[inline(always)]
pub(crate) unsafe fn pair_getter_words(value: u64) -> Option<(u64, u64)> {
    let header = crate::value::addr_class::pointer_value_header(value)?;
    let pair = (value & POINTER_MASK) as *const ArrayHeader;
    if crate::gc_type_is_not_array!(header.obj_type) || (*pair).length as usize != PAIR_LEN {
        return None;
    }
    let w = crate::array::array_elements_ptr(pair);
    Some((*w.add(PAIR_GET), *w.add(PAIR_RAW_GET)))
}

/// The getter half of the accessor a pair value holds (the setter half
/// empty), [`Accessor::default`] when `value` is not a pair, as
/// [`pair_of_value`] reads it: what a read's getter call needs, two loads.
///
/// # Safety
/// As [`pair_getter_words`].
#[inline(always)]
pub(crate) unsafe fn getter_half_of_value(value: u64) -> Accessor {
    match pair_getter_words(value) {
        Some((get, raw)) => Accessor {
            get: closure_of(get),
            raw_get: raw_of(raw),
            static_get: static_of(raw),
            ..Accessor::default()
        },
        None => Accessor::default(),
    }
}

/// Does a pair's [`PAIR_RAW_GET`] word carry a class getter entry (instance
/// or static)?
#[inline(always)]
pub(crate) fn raw_get_is_class_entry(raw: u64) -> bool {
    raw_of(raw) != 0 || static_of(raw) != 0
}

/// Is a pair's [`PAIR_GET`] word a getter closure?
#[inline(always)]
pub(crate) fn get_word_is_closure(word: u64) -> bool {
    closure_of(word) != 0
}

/// The accessor stored in `obj`'s slot for key position `pos`.
///
/// # Safety
/// `obj` is a live `ObjectHeader` and `pos` a key position whose entry
/// carries `ENTRY_ACCESSOR`.
pub(crate) unsafe fn slot_accessor(obj: *const crate::object::ObjectHeader, pos: u32) -> Accessor {
    let (keys, live) = crate::object::object_keys_and_live_slot_count(obj);
    slot_accessor_with_live(obj, keys.arr(), pos, live)
}

/// Read an already-resolved accessor lane without resolving its holder again.
/// The caller's current shape/key proof supplies the slot and inline bound;
/// no allocation or safepoint may intervene before this read.
#[inline]
pub(crate) unsafe fn slot_accessor_with_live(
    obj: *const crate::object::ObjectHeader,
    keys: *const crate::ArrayHeader,
    pos: u32,
    live: u32,
) -> Accessor {
    let table = crate::object::overflow::table(obj);
    let value = if table.is_null() {
        let slot = crate::object::key_attrs::key_storage_slot(keys, pos);
        crate::object::field_get_set::object_field_at_with_live(obj, slot, live).bits()
    } else {
        crate::object::overflow::get_from(table, obj, pos).unwrap_or(crate::value::TAG_UNDEFINED)
    };
    pair_of_value(value).unwrap_or_default()
}

/// The accessor `obj`'s own key `key` holds, from the key's slot, when its
/// entry says it is one (charter step 3).
///
/// # Safety
/// `obj` is a live object whose attributes live with its keys.
pub(crate) unsafe fn own_accessor(obj: usize, key: &[u8]) -> Option<Accessor> {
    let obj = obj as *const crate::object::ObjectHeader;
    let record = crate::object::shapes::object_shape_record(obj)?;
    if crate::object::key_attrs::object_summary(obj) & crate::object::key_attrs::SUMMARY_ACCESSOR
        == 0
    {
        return None;
    }
    let keys = crate::object::object_keys_from_shape_record(obj, record);
    if keys.is_null()
        || !crate::object::key_attrs::keys_may_carry(keys.arr(), keys.count(), key, true)
    {
        return None;
    }
    let pos = crate::object::keys_find_slot_by_bytes(keys, keys.count(), key)?;
    if !crate::object::key_attrs::key_is_accessor_at(keys.arr(), pos) {
        return None;
    }
    Some(slot_accessor_with_live(
        obj,
        keys.arr(),
        pos,
        record.live_inline_slot_count(),
    ))
}

/// Store `acc` (or, for `None`, `undefined`) in the value slot of `obj`'s
/// own key `key`, whose entry the funnel has already made say so. Runs in a
/// no-move window: installers hold the receiver as a raw address.
///
/// # Safety
/// `obj` is a live object whose attributes live with its keys, and `key` is
/// one of its own keys.
pub(crate) unsafe fn store_own_accessor_bytes(obj: usize, key: &[u8], acc: Option<Accessor>) {
    let _no_move = crate::gc::GcSuppressScope::new();
    let value = match acc {
        Some(acc) => crate::value::js_nanbox_pointer(pair_new(acc) as i64),
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    };
    // The agent atom of the name when one exists (a builtin global name is an
    // image atom), so an atom-keyed list stays one; no atom is minted here.
    let hash = crate::object::key_bytes_hash(key.as_ptr(), key.len());
    let key_str = match crate::string::atom_lookup(key, hash) {
        Some(atom) if crate::string::is_property_atom(atom) => atom as *mut crate::StringHeader,
        _ => crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32),
    };
    crate::object::object_ops::define_property_force_store_value(
        obj as *mut crate::object::ObjectHeader,
        key_str,
        value,
    );
}

#[inline]
pub(crate) fn pair_from(acc: &crate::object::AccessorDescriptor) -> Accessor {
    Accessor {
        get: acc.get,
        set: acc.set,
        ..Accessor::default()
    }
}

#[inline]
pub(crate) fn descriptor_from(acc: Accessor) -> crate::object::AccessorDescriptor {
    crate::object::AccessorDescriptor {
        get: acc.get,
        set: acc.set,
    }
}

#[cfg(test)]
#[path = "accessor_pair_tests.rs"]
mod accessor_pair_tests;
