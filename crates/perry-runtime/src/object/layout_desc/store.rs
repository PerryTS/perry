use super::*;

/// The word in storage slot `slot` of `obj` (a declared layout's births
/// allocate its slots inline; a slot past the inline storage is the spill's),
/// or `0` (not the hole) when the object has no storage for it.
#[inline(always)]
pub(super) unsafe fn family_slot_word(obj: *const ObjectHeader, slot: u32) -> u64 {
    if slot < super::super::object_inline_capacity(obj) {
        return *((obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64)
            .add(slot as usize);
    }
    super::super::spill::spill_get_present(obj as usize, slot as usize).unwrap_or(0)
}

/// Would a fill of absent position `pos` of `obj`'s list (`facts`: its
/// record's ENUM facts byte) in place put a key out of order? On a TRAILING
/// list (`shapes_store::EF_TRAIL`, R-HOLES-TRAIL) the present optional keys
/// are a prefix of the optional positions and every required key precedes
/// them, so the answer is the slot word before `pos` alone: the hole there
/// (the fill would leave a hole before a present key) or not (every later
/// key is absent). Any other list asks [`later_late_key_present`].
#[inline(always)]
pub(crate) unsafe fn fill_out_of_order(
    obj: *const ObjectHeader,
    facts: u8,
    keys: *const crate::array::ArrayHeader,
    count: u32,
    pos: u32,
    cap: u32,
) -> bool {
    if facts & super::super::shapes::shapes_store::EF_TRAIL != 0 {
        // EF_SLOTS: position `pos - 1` is slot `pos - 1`, inline.
        return pos != 0 && family_slot_word(obj, pos - 1) == crate::value::TAG_HOLE;
    }
    later_late_key_present(obj, keys, count, pos, cap)
}

/// [`fill_out_of_order`] for the key stored at slot `slot` of the first
/// `count` keys of `keys`, whose position the caller does not know. `true`
/// when no key is stored there.
///
/// # Safety
/// As [`fill_out_of_order`].
pub(crate) unsafe fn slot_fill_out_of_order(
    obj: *const ObjectHeader,
    keys: *const crate::array::ArrayHeader,
    count: u32,
    slot: u32,
    cap: u32,
) -> bool {
    let (words, len) = super::super::key_attrs::storage_slot_words(keys);
    let pos = (0..count).find(|&p| {
        slot == if (p as usize) < len {
            super::super::key_attrs::slot_of_word(*words.add(p as usize), p)
        } else {
            p
        }
    });
    pos.is_none_or(|pos| later_late_key_present(obj, keys, count, pos, cap))
}

/// Is a key after position `pos` of `obj`'s list present (its slot
/// written) that a fill of `pos` in place would put out of order?
/// OrdinaryOwnPropertyKeys (10.1.11.1) orders each category on its own:
/// integer indices, then strings in creation order, then symbols in creation
/// order. A present later key of the other category (a symbol after a
/// string hole, a string after a symbol hole) is ordered apart from the
/// filled key, so it does not refuse the fill; a later key of the same
/// category does (a string key that is an integer index counts as a string:
/// it refuses a string fill). A private field (`key_attrs::entry_is_private`,
/// e.g. the native payload slot) is no property key: it has no enumeration
/// order, so a written one never puts a later property out of order.
#[inline]
unsafe fn later_late_key_present(
    obj: *const ObjectHeader,
    keys: *const crate::array::ArrayHeader,
    count: u32,
    pos: u32,
    cap: u32,
) -> bool {
    // The object's own slots after the hole, through the list's storage
    // slots (its attribute words, read once): a word that is not the hole is
    // a present key (a required one always, a late one once written).
    let first = pos + 1;
    if first >= count {
        return false;
    }
    let base = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
    if super::super::key_attrs::keys_plain_slots(keys, count) {
        // No private entry and no own storage slot (the list's cumulative
        // attribute word): position p is slot p, so the test is a plain scan
        // of the slots after the hole; a present slot asks its key's
        // category only then ([`orders_with`]).
        let inline = count.min(cap).max(first);
        return (first..inline)
            .any(|p| *base.add(p as usize) != crate::value::TAG_HOLE && orders_with(keys, pos, p))
            || (inline..count).any(|p| {
                super::super::spill::spill_get_present(obj as usize, p as usize).unwrap_or(0)
                    != crate::value::TAG_HOLE
                    && orders_with(keys, pos, p)
            });
    }
    // A private field has no place in that order either way.
    if super::super::key_attrs::entry_is_private(super::super::key_attrs::keys_entry(keys, pos)) {
        return false;
    }
    let (words, len) = super::super::key_attrs::storage_slot_words(keys);
    // A run of adds asks this at each key, and its later keys are absent: the
    // slot word goes first, a present key's entry and category after it.
    (first..count).any(|p| {
        let slot = if (p as usize) < len {
            super::super::key_attrs::slot_of_word(*words.add(p as usize), p)
        } else {
            p
        };
        let word = if slot < cap {
            *base.add(slot as usize)
        } else {
            super::super::spill::spill_get_present(obj as usize, slot as usize).unwrap_or(0)
        };
        word != crate::value::TAG_HOLE
            && !super::super::key_attrs::entry_is_private(super::super::key_attrs::keys_entry(
                keys, p,
            ))
            && orders_with(keys, pos, p)
    })
}

/// Does the present key at position `later` of `keys` refuse a fill of
/// position `pos` in place: is it of the filled key's OrdinaryOwnPropertyKeys
/// category (a string after a string hole, a symbol after a symbol hole), or
/// is either word of no known category? The plain scan of
/// [`later_late_key_present`] asks it of a written slot only.
#[inline]
unsafe fn orders_with(keys: *const crate::array::ArrayHeader, pos: u32, later: u32) -> bool {
    let (names, named) = super::super::keys_lookup::keys_array_dense_slots(keys);
    let category = |p: u32| {
        if p as usize >= named {
            return KeyCategory::Unknown;
        }
        key_category((*names.add(p as usize)).to_bits())
    };
    let (filled, present) = (category(pos), category(later));
    filled == KeyCategory::Unknown || present == KeyCategory::Unknown || filled == present
}

/// The OrdinaryOwnPropertyKeys category of a layout key word: a string
/// (an atom or a short string) or a symbol (a pointer word: a layout list
/// holds no other pointer). `Unknown` for any other word, which every order
/// test treats as same-category.
#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyCategory {
    String,
    Symbol,
    Unknown,
}

#[inline(always)]
fn key_category(bits: u64) -> KeyCategory {
    if crate::value::is_string_bits(bits) {
        KeyCategory::String
    } else if bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        && bits & crate::value::POINTER_MASK != 0
    {
        KeyCategory::Symbol
    } else {
        KeyCategory::Unknown
    }
}

/// A plain `[[Set]]` of string key `key_bits` (its bytes `bytes`) with
/// `value` on `obj`, which is its own receiver, when the store adds a key to
/// a layout's own terms ([`family_add`]): an optional key whose slot holds
/// the hole (a family's late key, a runtime layout's optional member), or a
/// key a family layout does not name. `false` leaves the store to the
/// caller's ordinary path: not a family object, a present key, a key the
/// overflow holds, a constructor key, and an add that is not plain (a
/// non-extensible object, a prototype chain that may intercept it). That path
/// sees an unwritten late key as absent (`key_view`, `proxy::own_set_descriptor`)
/// and, when it creates the property, comes back through
/// [`family_create`].
///
/// # Safety
/// `obj` is a live object or null; `key_bits` a live string value whose text
/// is `bytes`; the caller holds no other raw heap pointer across the call
/// (the overflow may allocate).
pub(crate) unsafe fn family_store(
    obj: *mut ObjectHeader,
    key_bits: u64,
    bytes: &[u8],
    value: u64,
) -> bool {
    family_store_inner::<false>(obj, key_bits, bytes, value)
}

unsafe fn family_store_inner<const CHAIN_CLEAR: bool>(
    obj: *mut ObjectHeader,
    key_bits: u64,
    bytes: &[u8],
    value: u64,
) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let family = family_desc_of(obj).is_some();
    if !family && !super::super::key_view::object_may_have_holes(obj) {
        return false;
    }
    // A private field's by-name write is the private path's: it fills or
    // overwrites the element, never a property of that spelling.
    if super::super::field_get_set::private_namespace_bytes(bytes) {
        return false;
    }
    FAMILY_DIAG.seen.fetch_add(1, Relaxed);
    if family && family_overwrite(obj, bytes, value) {
        return true;
    }
    let add = match family_add_kind(obj, bytes) {
        // A key outside a layout that is not a family's: the ordinary add.
        Some(FamilyAdd::Other) if !family => return false,
        Some(add) => add,
        None => return false,
    };
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
    let receiver =
        f64::from_bits(crate::value::POINTER_TAG | obj as u64 & crate::value::POINTER_MASK);
    if (*gc)._reserved
        & (crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND)
        != 0
        || (!CHAIN_CLEAR && super::super::shape_store::chain_blocks(receiver, bytes))
    {
        FAMILY_DIAG.declined.fetch_add(1, Relaxed);
        return false;
    }
    family_add(obj, key_bits, add, value);
    true
}

/// The `CreateDataProperty` step of an ordinary `[[Set]]` whose receiver
/// `receiver` does not hold key `key` (a string value): the caller's walk has
/// decided the add (the chain does not intercept it, the receiver is
/// extensible). For a family object, and for a layout's optional key whose
/// slot holds the hole on any object with such a layout, this makes the add
/// ([`family_add`]); `false` otherwise, and the caller defines the property.
///
/// # Safety
/// As [`family_store`].
pub(crate) unsafe fn family_create(receiver: f64, key: f64, value: f64) -> bool {
    let bits = receiver.to_bits();
    let key_value = crate::JSValue::from_bits(key.to_bits());
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG || !key_value.is_any_string()
    {
        return false;
    }
    let obj = (bits & crate::value::POINTER_MASK) as *mut ObjectHeader;
    let family = family_desc_of(obj).is_some();
    if !family && !super::super::key_view::object_may_have_holes(obj) {
        return false;
    }
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some(bytes) = crate::string::js_string_key_bytes(key_value, &mut sso) else {
        return false;
    };
    let add = match family_add_kind(obj, bytes) {
        Some(FamilyAdd::Other) if !family => return false,
        Some(add) => add,
        None => return false,
    };
    family_add(obj, key.to_bits(), add, value.to_bits());
    true
}

/// The position of the key spelled `bytes` in descriptor `d`'s key sequence:
/// one probe of the descriptor's immutable hash index (§3.3), no key-list
/// scan.
#[inline]
pub(super) unsafe fn desc_position_by_bytes(d: &PerryLayoutDesc, bytes: &[u8]) -> Option<u32> {
    if d.index.is_null() || d.keys.is_null() {
        return None;
    }
    desc_position_hashed(
        d,
        bytes,
        super::super::key_bytes_hash(bytes.as_ptr(), bytes.len()),
    )
}

/// [`desc_position_by_bytes`] for `bytes` whose hash is `hash`.
#[inline(always)]
pub(crate) unsafe fn desc_position_hashed(
    d: &PerryLayoutDesc,
    bytes: &[u8],
    hash: u64,
) -> Option<u32> {
    if d.index.is_null() || d.keys.is_null() {
        return None;
    }
    let mask = d.index_mask as u64;
    let mut at = hash & mask;
    for _ in 0..=mask {
        let pos = *d.index.add(at as usize);
        if pos == u32::MAX {
            return None;
        }
        if pos < d.key_count && {
            let atom = (*d.keys.add(pos as usize)).atom;
            (*atom).hash == hash && atom_bytes(atom) == Some(bytes)
        } {
            return Some(pos);
        }
        at = (at + 1) & mask;
    }
    None
}

/// `obj`'s own key spelled `bytes`, answered by its family layout alone
/// when `obj` is a family object with no overflow (every own key is then a
/// layout key, present while its slot holds a value): `Some(Some((pos,
/// slot)))` when the layout names the key at key position `pos` and storage
/// slot `slot` (the slot may hold the hole: the key is absent), `Some(None)`
/// when it names no such key (no own key of that name), `None` when `obj` is
/// not such an object. One probe of the descriptor's immutable hash index:
/// no key-list scan. Allocation-free.
///
/// # Safety
/// `obj` is a live object.
#[inline]
pub(crate) unsafe fn family_own_key(
    obj: *const ObjectHeader,
    bytes: &[u8],
) -> Option<Option<(u32, u32)>> {
    family_own_key_hashed(obj, bytes, None)
}

/// [`family_own_key`] with the key's hash (`key_bytes_hash(bytes)`) when the
/// caller has it already (a fixed key's compile-time hash).
///
/// # Safety
/// As [`family_own_key`]; `hash`, when given, is `bytes`' hash.
#[inline]
pub(crate) unsafe fn family_own_key_hashed(
    obj: *const ObjectHeader,
    bytes: &[u8],
    hash: Option<u64>,
) -> Option<Option<(u32, u32)>> {
    // The header word names a family descriptor through its shape record
    // (static family words and class-evaluation copies alike); most objects
    // are not family objects and answer from the word's tag bits first.
    let word = (*obj).parent_class_id;
    // Only a static family word (the image's family rows) or a class
    // evaluation's copy (a mixed-kind word) can name a descriptor; both tests
    // read the word alone, before any shape record.
    if word & LAYOUT_SHADOW_BIT != 0
        || !(word_in_layout_index(word)
            || super::super::shapes::shape_word_kind(word)
                == super::super::shapes::SHAPE_ID_KIND_MIXED)
    {
        return None;
    }
    // The live receiver carries its own word. Registration established the
    // record's family membership; an evaluation relink copies that fact only
    // after checking the family's keys and slots. Consume that proof with the
    // checked span decoder instead of reclassifying a generic held word.
    let record = super::super::shapes::shape_record_of_receiver(word)?;
    let d = evaluation_layout_desc(record.family_desc_index_plus_one())?;
    desc_own_key(d, bytes, hash)
}

/// [`family_own_key`] for a data read: `Some(Some(slot))` when the layout
/// names `bytes` as a DATA key at storage slot `slot` (the slot may hold the
/// hole: the key is absent), `Some(None)` when it names no such own key,
/// `None` when `obj` is not a family object without overflow or the layout
/// key is an accessor (its caller owns `[[Get]]` then). The same descriptor
/// index probe as [`family_own_key`]; allocation-free.
///
/// # Safety
/// `obj` is a live object.
#[inline]
pub(crate) unsafe fn family_own_data_slot(
    obj: *const ObjectHeader,
    bytes: &[u8],
) -> Option<Option<u32>> {
    let word = (*obj).parent_class_id;
    if word & LAYOUT_SHADOW_BIT != 0
        || !(word_in_layout_index(word)
            || super::super::shapes::shape_word_kind(word)
                == super::super::shapes::SHAPE_ID_KIND_MIXED)
    {
        return None;
    }
    let record = super::super::shapes::shape_record_of_receiver(word)?;
    let d = evaluation_layout_desc(record.family_desc_index_plus_one())?;
    match desc_own_key(d, bytes, None)? {
        None => Some(None),
        Some((pos, slot)) => {
            ((*d.keys.add(pos as usize)).attrs & super::super::key_attrs::ENTRY_ACCESSOR_MASK == 0)
                .then_some(Some(slot))
        }
    }
}

/// The inline slot of `obj`'s own key `bytes`, where an ordinary store of the
/// key overwrites in place: a class family object without an overflow, the
/// key's entry plain writable data, the slot live. `None` for everything
/// else, whose store or read asks the general path. Allocation-free; the slot
/// is the object's only until its next shape change. The object's integrity
/// and descriptor flags are the caller's to ask.
///
/// # Safety
/// `obj` is a live object.
pub(crate) unsafe fn family_overwrite_slot(obj: *const ObjectHeader, bytes: &[u8]) -> Option<u32> {
    let word = (*obj).parent_class_id;
    if word & LAYOUT_SHADOW_BIT != 0
        || !(word_in_layout_index(word)
            || super::super::shapes::shape_word_kind(word)
                == super::super::shapes::SHAPE_ID_KIND_MIXED)
        || super::super::overflow::has_overflow(obj)
    {
        return None;
    }
    let record = super::super::shapes::shape_record_of_receiver(word)?;
    let d = evaluation_layout_desc(record.family_desc_index_plus_one())?;
    let (pos, slot) = desc_own_key(d, bytes, None)??;
    (super::super::key_attrs::entry_is_plain_writable_data((*d.keys.add(pos as usize)).attrs)
        && slot < super::super::object_inline_capacity(obj)
        && slot < super::super::object_live_slot_count(obj))
    .then_some(slot)
}

/// [`family_own_key_hashed`] of an object whose family descriptor the caller
/// already holds (`d`, from its layout word or its shape record).
///
/// # Safety
/// `d` is a registered class family descriptor; `hash`, when given, is
/// `bytes`' hash.
#[inline(always)]
pub(crate) unsafe fn desc_own_key(
    d: &PerryLayoutDesc,
    bytes: &[u8],
    hash: Option<u64>,
) -> Option<Option<(u32, u32)>> {
    if d.index.is_null() || d.keys.is_null() {
        return None;
    }
    let keys = std::slice::from_raw_parts(d.keys, d.key_count as usize);
    // A private element is no own property (the index omits it too). A
    // layout lists each spelling once, so only a match is checked.
    let own = |pos: usize, k: &PerryLayoutKey| {
        (k.attrs & super::super::key_attrs::ENTRY_PRIVATE == 0).then_some((pos as u32, k.slot))
    };
    if let Some(pos) = leading_position(bytes).filter(|&pos| (pos as usize) < keys.len()) {
        let k = &keys[pos as usize];
        if atom_bytes(k.atom) == Some(bytes) {
            return Some(own(pos as usize, k));
        }
    }
    // A short list: its keys' lengths, then their bytes, with no hashing.
    if keys.len() <= SHORT_FAMILY_KEYS {
        for (pos, k) in keys.iter().enumerate() {
            if atom_bytes(k.atom) == Some(bytes) {
                return Some(own(pos, k));
            }
        }
        return Some(None);
    }
    let hash = hash.unwrap_or_else(|| super::super::key_bytes_hash(bytes.as_ptr(), bytes.len()));
    Some(desc_position_hashed(d, bytes, hash).map(|pos| (pos, keys[pos as usize].slot)))
}

/// A family layout with at most this many keys is searched by comparing
/// them, cheaper than hashing the name for the index.
pub(super) const SHORT_FAMILY_KEYS: usize = 8;

/// The key position a family layout over node's EventEmitter gives the
/// emitter's state keys: they lead it, in `EventEmitter.init`'s order
/// (`perry-codegen` `layout_families`, the native parent's init keys). Only
/// a first guess for [`family_own_key`], which compares the key there.
#[inline(always)]
pub(super) fn leading_position(bytes: &[u8]) -> Option<u32> {
    use perry_abi::emitter_init as order;
    let position = match bytes {
        b"_events" => order::EVENTS,
        b"_eventsCount" => order::EVENTS_COUNT,
        b"_maxListeners" => order::MAX_LISTENERS,
        _ => return None,
    };
    Some(position as u32)
}

/// A store of a present key of family object `obj`: a plain writable data
/// entry of its overflow, or (no overflow) a layout key whose entry has no
/// attribute but optional (every family key is, so no store cache serves it,
/// `key_attrs::entry_is_plain_overwrite`) and whose slot holds a value. The
/// store overwrites in place; `false` for anything else.
pub(super) unsafe fn family_overwrite(obj: *mut ObjectHeader, bytes: &[u8], value: u64) -> bool {
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if (*gc)._reserved & crate::gc::OBJ_FLAG_FROZEN != 0 {
        return false;
    }
    let table = super::super::overflow::table(obj);
    if !table.is_null() {
        // The overflow holds every present key (a layout key as a reference
        // to its slot): a live plain data entry is overwritten in place.
        let Some(entry) = super::super::overflow::find_bytes(table, bytes) else {
            return false;
        };
        let attrs =
            super::super::overflow::entry_attrs(table as *const crate::array::ArrayHeader, entry);
        return super::super::key_attrs::entry_is_plain_writable_data(attrs)
            && super::super::overflow::store_index(obj, entry, value);
    }
    // A family layout without an overflow: the descriptor's index names the
    // key's slot.
    if let Some(d) = family_desc_of(obj)
        && d.slot_count <= super::super::object_inline_capacity(obj)
    {
        let Some(pos) = desc_position_by_bytes(d, bytes) else {
            return false;
        };
        let k = &*d.keys.add(pos as usize);
        if k.attrs != LAYOUT_KEY_LATE || family_slot_word(obj, k.slot) == crate::value::TAG_HOLE {
            return false;
        }
        super::super::store_object_field_slot(obj, k.slot as usize, value);
        return true;
    }
    let Some(record) = super::super::shapes::object_shape_record(obj) else {
        return false;
    };
    let keys = record.keys() as usize as *const crate::array::ArrayHeader;
    if keys.is_null() {
        return false;
    }
    let Some(pos) = super::super::keys_find_property_slot_by_bytes(
        record.keys_view(),
        record.logical_key_count(),
        bytes,
    ) else {
        return false;
    };
    if super::super::key_attrs::keys_entry(keys, pos) != super::super::key_attrs::ENTRY_OPTIONAL {
        return false;
    }
    let slot = super::super::key_attrs::key_storage_slot(keys, pos);
    if slot >= super::super::object_inline_capacity(obj)
        || family_slot_word(obj, slot) == crate::value::TAG_HOLE
    {
        return false;
    }
    super::super::store_object_field_slot(obj, slot as usize, value);
    true
}

/// How a store of the key spelled `bytes` adds it to family object `obj`, or
/// `None` when it is not an add this module makes (a present key, a key the
/// overflow holds, a constructor key).
#[derive(Clone, Copy)]
pub(crate) enum FamilyAdd {
    /// A late key at list position `pos`, its slot `slot` holding the hole.
    /// `attrs`: the key's layout byte (`LAYOUT_KEY_LATE` alone for a plain
    /// key). A key a constructor defines with attributes is filled only by
    /// that definition (`define_field::family_define_own`); an add by
    /// `[[Set]]` or CreateDataProperty goes through the overflow with default
    /// attributes, the hole its tombstone.
    Late { pos: u32, slot: u32, attrs: u8 },
    /// A key the layout does not name.
    Other,
}

pub(crate) unsafe fn family_add_kind(obj: *mut ObjectHeader, bytes: &[u8]) -> Option<FamilyAdd> {
    // A family layout without an overflow: the descriptor's index answers.
    if !super::super::overflow::has_overflow(obj)
        && let Some(d) = family_desc_of(obj)
        && d.slot_count <= super::super::object_inline_capacity(obj)
    {
        return match desc_position_by_bytes(d, bytes) {
            Some(pos) => {
                let k = &*d.keys.add(pos as usize);
                (k.attrs & LAYOUT_KEY_LATE != 0
                    && family_slot_word(obj, k.slot) == crate::value::TAG_HOLE)
                    .then_some(FamilyAdd::Late {
                        pos,
                        slot: k.slot,
                        attrs: k.attrs,
                    })
            }
            None => Some(FamilyAdd::Other),
        };
    }
    let record = super::super::shapes::object_shape_record(obj)?;
    let keys = record.keys() as usize as *const crate::array::ArrayHeader;
    let count = record.logical_key_count();
    let position = if keys.is_null() {
        None
    } else {
        super::super::keys_find_property_slot_by_bytes(record.keys_view(), count, bytes)
    };
    let held_by_overflow = || {
        super::super::overflow::has_overflow(obj)
            && super::super::overflow::find_bytes(super::super::overflow::table(obj), bytes)
                .is_some()
    };
    match position {
        Some(pos) => {
            let entry = super::super::key_attrs::keys_entry(keys, pos);
            if entry & super::super::key_attrs::ENTRY_OPTIONAL == 0 {
                return None;
            }
            let slot = super::super::key_attrs::key_storage_slot(keys, pos);
            if family_slot_word(obj, slot) != crate::value::TAG_HOLE || held_by_overflow() {
                return None;
            }
            Some(FamilyAdd::Late {
                pos,
                slot,
                attrs: entry,
            })
        }
        None if held_by_overflow() => None,
        None => Some(FamilyAdd::Other),
    }
}

/// The in-place add of late key `pos` (slot `slot`, holding the hole) of
/// object `obj`, an add the caller has `admitted`. The overflow installed, a
/// later key of the list present (`Err(true)`: the add is out of order) or
/// an object something inherits from (it takes the overflow, whose install
/// sets the shadow bit every inherited-read site tests, step 3) keeps the
/// slot a hole. In order, the key's position is its enumeration order:
/// `value` fills the slot. One rule for [`family_add`] and a definition's
/// fill (`define_field::fill_defined`). `Err` changed nothing.
pub(super) unsafe fn fill_in_order(
    obj: *mut ObjectHeader,
    pos: u32,
    slot: u32,
    admitted: bool,
    value: u64,
) -> Result<(), bool> {
    if super::super::overflow::has_overflow(obj) {
        return Err(false);
    }
    let record = super::super::shapes::object_shape_record(obj).unwrap();
    let keys = record.keys() as usize as *const crate::array::ArrayHeader;
    let out_of_order = fill_out_of_order(
        obj,
        record.enum_facts(),
        keys,
        record.logical_key_count(),
        pos,
        super::super::object_inline_capacity(obj),
    );
    if out_of_order && family_diag_pairs_on() {
        note_out_of_order_pair(obj, pos);
    }
    if out_of_order
        || !admitted
        || slot >= super::super::object_inline_capacity(obj)
        || (super::super::proto_validity::any_prototype_marked()
            && super::super::proto_validity::object_is_marked_prototype(obj as usize))
    {
        return Err(out_of_order);
    }
    super::super::store_object_field_slot(obj, slot as usize, value);
    Ok(())
}

/// Add the key `key_bits` to family object `obj` with `value` (see the
/// section comment): a late key in order fills its slot in place; out of
/// order, an eligible plain fill moves the key last on a sibling shape.
/// The overflow orders other out-of-order fills and holds unmodeled keys.
pub(super) unsafe fn family_add(
    mut obj: *mut ObjectHeader,
    mut key_bits: u64,
    add: FamilyAdd,
    mut value: u64,
) {
    use std::sync::atomic::Ordering::Relaxed;
    let shadowed = super::super::overflow::has_overflow(obj);
    let mut out_of_order = false;
    if let FamilyAdd::Late { pos, slot, attrs } = add {
        // `[[Set]]` and CreateDataProperty add a plain data property: only
        // a plain key's slot takes it in place.
        match fill_in_order(obj, pos, slot, attrs == LAYOUT_KEY_LATE, value) {
            Ok(()) => {
                FAMILY_DIAG.fills.fetch_add(1, Relaxed);
                return;
            }
            Err(later) => out_of_order = later,
        }
        // Out of order: the sibling key list with the key last, every key
        // at its slot (`shapes::fill_last`), when the step admits the object.
        if out_of_order && attrs == LAYOUT_KEY_LATE && !shadowed {
            let scope = crate::gc::RuntimeHandleScope::new();
            let key = scope.root_nanbox_u64(key_bits);
            match super::super::shapes::fill_last(obj, pos, slot, value) {
                Ok(()) => {
                    FAMILY_DIAG.fills.fetch_add(1, Relaxed);
                    return;
                }
                Err((moved, moved_value)) => {
                    obj = moved;
                    value = moved_value;
                    key_bits = key.get_nanbox_u64();
                }
            }
        }
    }
    if family_diag_on() {
        note_install_cause(match add {
            FamilyAdd::Late { .. } if out_of_order => install_cause::LATE_OUT_OF_ORDER,
            FamilyAdd::Late { .. } => install_cause::LATE_PROTO_OR_SPILL,
            FamilyAdd::Other => install_cause::OTHER_KEY,
        });
        if matches!(add, FamilyAdd::Other) {
            note_other_key(obj, key_bits, !shadowed);
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_raw_mut_ptr(obj);
    let val = scope.root_nanbox_u64(value);
    let atom = crate::string::property_atom_from_value(key_bits);
    let atom = scope.root_nanbox_u64(atom);
    if !shadowed {
        FAMILY_DIAG.installs.fetch_add(1, Relaxed);
    }
    let atom_ptr =
        || (atom.get_nanbox_u64() & crate::value::POINTER_MASK) as *const crate::StringHeader;
    match add {
        FamilyAdd::Late { .. } => {
            if out_of_order {
                FAMILY_DIAG.out_of_order.fetch_add(1, Relaxed);
            }
            // The overflow first (its tombstone for this hole), then the
            // dynamic writer appends the key with a reference to its slot.
            owner.with_mut_ptr::<ObjectHeader, _>(|owner_ptr| {
                super::super::overflow::ensure(owner_ptr)
            });
            owner.with_mut_ptr::<ObjectHeader, _>(|owner_ptr| {
                super::super::overflow::store_routed(
                    owner_ptr,
                    atom_ptr(),
                    f64::from_bits(val.get_nanbox_u64()),
                )
            });
        }
        FamilyAdd::Other => {
            FAMILY_DIAG.other.fetch_add(1, Relaxed);
            owner.with_mut_ptr::<ObjectHeader, _>(|owner_ptr| {
                super::super::overflow::store_unfixed_routed(
                    owner_ptr,
                    atom_ptr(),
                    f64::from_bits(val.get_nanbox_u64()),
                )
            });
        }
    }
}

/// [`family_store`] for NaN-boxed operands: `target` is its own receiver and
/// `key` any string value (a heap or a short string).
///
/// # Safety
/// As [`family_store`].
pub(crate) unsafe fn family_store_value(target: f64, key: f64, value: f64) -> bool {
    family_store_value_inner::<false>(target, key, value)
}

/// The chain admits creation at the receiver. Only family admission can
/// decide whether and where the receiver can actually add this key.
pub(crate) unsafe fn family_store_chain_clear(target: f64, key: f64, value: f64) -> bool {
    family_store_value_inner::<true>(target, key, value)
}

unsafe fn family_store_value_inner<const CHAIN_CLEAR: bool>(
    target: f64,
    key: f64,
    value: f64,
) -> bool {
    let bits = target.to_bits();
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG {
        return false;
    }
    let obj = (bits & crate::value::POINTER_MASK) as *mut ObjectHeader;
    if !family_store_admits(obj) {
        return false;
    }
    let key_value = crate::JSValue::from_bits(key.to_bits());
    if !key_value.is_any_string() {
        return false;
    }
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some(bytes) = crate::string::js_string_key_bytes(key_value, &mut sso) else {
        return false;
    };
    // `family_store` reads the text before its first allocation only; a copy
    // keeps the borrow independent of the key string.
    let mut buf = [0u8; 96];
    let owned;
    let bytes: &[u8] = if bytes.len() <= buf.len() {
        buf[..bytes.len()].copy_from_slice(bytes);
        &buf[..bytes.len()]
    } else {
        owned = bytes.to_vec();
        &owned
    };
    family_store_inner::<CHAIN_CLEAR>(obj, key.to_bits(), bytes, value.to_bits())
}

/// `family_desc_of(obj).is_some() || object_may_have_holes(obj)`, answered
/// from ONE read of the receiver's record: the record names its family
/// descriptor and carries the key list summary. Every dynamic-key store asks
/// this first, so the second record read of the two-call form was paid by
/// every ordinary store.
///
/// # Safety
/// `obj` is a live object or null.
#[inline(always)]
pub(in crate::object) unsafe fn family_store_admits(obj: *const ObjectHeader) -> bool {
    if obj.is_null() || !crate::value::addr_class::is_plausible_heap_addr(obj as usize) {
        return false;
    }
    let word = (*obj).parent_class_id;
    if !super::super::shapes::is_layout_word(layout_id_of_word(word)) {
        return false;
    }
    // `obj` is live and carries `word`: the receiver read needs no check.
    let Some(record) = super::super::shapes::shape_record_of_receiver(word) else {
        return false;
    };
    if let Some(index) = record.family_desc_index_plus_one().checked_sub(1)
        && literal_birth::family_at(index).is_some()
    {
        return true;
    }
    super::super::key_view::summary_may_have_holes(record.summary())
        && !super::super::overflow::has_overflow(obj)
}

/// [`family_store`] for a key passed as a string header.
///
/// # Safety
/// As [`family_store`].
pub(crate) unsafe fn family_store_str(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) -> bool {
    if key.is_null()
        || family_desc_of(obj).is_none() && !super::super::key_view::object_may_have_holes(obj)
    {
        return false;
    }
    let key_bits = crate::JSValue::string_ptr(key as *mut _).bits();
    family_store_value(
        f64::from_bits(crate::value::POINTER_TAG | obj as u64 & crate::value::POINTER_MASK),
        f64::from_bits(key_bits),
        value,
    )
}
