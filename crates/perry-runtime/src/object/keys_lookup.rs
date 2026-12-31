//! Key views over a dense key list: an ordinary keys array's elements, or
//! the ordered table's keys column (both one `u64` key per position).
#[derive(Clone, Copy)]
#[repr(transparent)]
pub(crate) struct KeySlots(*const f64);
impl KeySlots {
    #[inline(always)]
    pub(crate) fn dense(base: *const f64) -> Self {
        Self(base)
    }
    #[inline(always)]
    pub(crate) fn null() -> Self {
        Self(std::ptr::null())
    }
    #[inline(always)]
    pub(crate) fn is_null(self) -> bool {
        self.0.is_null()
    }
    #[inline(always)]
    pub(crate) unsafe fn add(self, i: usize) -> *const f64 {
        self.0.add(i)
    }
}

// Keys-array slot lookup helpers, in a sibling file.
//
// Extracted from `object/mod.rs` to keep it under the repo's 2000-line cap.
// A child module, so these still reach the parent's private items through
// `use super::*`. Moved verbatim apart from sharing one payload-offset helper.

use super::*;

/// The payload bytes of a `StringHeader`, in one place, so the key helpers
/// here do not each add a site to the payload-access ratchet.
#[inline(always)]
pub(crate) unsafe fn string_header_payload(key: *const crate::StringHeader) -> *const u8 {
    (key as *const u8).add(std::mem::size_of::<crate::StringHeader>())
}

/// Raw dense-slot view of a (validated) keys array: resolve a grow-forward
/// pointer ONCE, then hand back the backing slots for direct indexing. The
/// generic `js_array_get` element getter re-runs the whole per-element
/// gauntlet — forward-resolution, lazy/Map/Set receiver probes (each a TLS +
/// registry HashMap hit), descriptor gates — on EVERY slot, which made the
/// keys_array scan loops (`own_key_present`, the sidecar/wide-index builds)
/// pay ~µs per element. Callers have already validated `keys` is a
/// `GC_TYPE_ARRAY`; keys arrays are dense (no holes), and a slot that is not
/// a string simply fails the key match. (#6748 grind)
#[inline]
pub(crate) unsafe fn keys_array_dense_slots(
    keys: *const crate::array::ArrayHeader,
) -> (KeySlots, usize) {
    if super::overflow::is_table(keys) {
        let t = keys as *const super::overflow::Table;
        return (
            KeySlots::dense(super::overflow::keys_ptr(t).cast()),
            (*t).length as usize,
        );
    }

    // A shape's keys array is a dense GC array by construction: its header
    // needs no address admission, and only a forwarded (or forged-length)
    // one takes the owned-array resolver, which follows forwarding and
    // nothing else (#12743).
    let arr = if keys.is_null() || (keys as u64) >> 48 != 0 {
        crate::array::clean_owned_arr_ptr(keys)
    } else {
        let header = crate::value::addr_class::honest_header(keys as usize);
        if crate::gc_type_is_array!(header.obj_type)
            && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
            && (*keys).length <= (*keys).capacity
        {
            keys
        } else {
            crate::array::clean_owned_arr_ptr(keys)
        }
    };
    if arr.is_null() {
        return (KeySlots::null(), 0);
    }
    let len = (*arr).length.min((*arr).capacity) as usize;
    (
        KeySlots::dense(crate::array::array_elements_ptr(arr) as *const f64),
        len,
    )
}

/// FNV-1a hash of the bytes behind a string header. Same hash function
/// as `key_content_hash_impl` so callers can mix paths.
#[inline(always)]
pub(crate) fn key_bytes_hash(name_ptr: *const u8, name_len: usize) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    unsafe {
        for i in 0..name_len {
            h ^= *name_ptr.add(i) as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// Find `key_bytes` among the first `key_count` keys of `keys`.
///
/// The [[Set]]/[[Get]] fallback walks must not compare through the JS-facing array accessor
/// (`js_array_get` + `js_string_key_matches`: pointer cleaning, typed-array and buffer
/// registry probes, descriptor gates) per element. A computed-key site allocates a fresh
/// key string every evaluation, so the pointer-keyed read plan in front of those walks never
/// hits and every access pays the scan (~60 element reads per access).
///
/// Strategy: from `KEYS_INDEX_THRESHOLD` keys on, [`key_list_position`]
/// answers from the list's own index; below it a linear scan over the DENSE
/// raw slots (`keys_array_dense_slots`, no per-element accessor) does the
/// compare.
pub(crate) unsafe fn keys_find_slot_by_bytes(
    view: super::ObjectKeys,
    key_count: u32,
    key_bytes: &[u8],
) -> Option<u32> {
    let list: super::shapes::ShapeKeys = view.into();
    let keys = list.arr();
    if super::overflow::is_table(keys) {
        return super::overflow::find_bytes(keys.cast(), key_bytes);
    }

    if key_count >= KEYS_INDEX_THRESHOLD {
        let h = key_bytes_hash(key_bytes.as_ptr(), key_bytes.len());
        return key_list_position(view, key_count, 0, key_bytes, h);
    }
    #[cfg(test)]
    note_list_walk(key_count);
    let (slots, slot_len) = keys_array_dense_slots(keys);
    if slots.is_null() {
        return None;
    }
    let n = (key_count as usize).min(slot_len);
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    // #10595: scan back-to-front. A subclass field that re-declares an
    // ancestor's field name (`class Sub extends Base { tag = ... }` where
    // `Base` also declares `tag`) is NOT deduplicated in the packed keys —
    // `codegen/mod.rs` lists ancestor fields first, then the class's own, so
    // the array holds one entry per DECLARATION, oldest ancestor first, most
    // derived last. `class_field_global_index` (the compile-time-typed read's
    // index resolver) already picks the most-derived declaration ("TS
    // shadowing"); this dynamic by-name lookup must agree, or a receiver
    // whose static type is unknown (an inherited accessor's `this.field`, a
    // computed `obj[key]`) sees the ancestor's stale slot instead of the
    // override. Scanning in reverse finds that same most-derived match first,
    // with no change to storage layout and no cost in the (common, no
    // shadowing) case where a name occurs once.
    for i in (0..n).rev() {
        let v = crate::JSValue::from_bits((*slots.add(i)).to_bits());
        if let Some(stored) = crate::string::js_string_key_bytes(v, &mut sso)
            && crate::string::key_bytes_equal(stored, key_bytes)
        {
            return Some(i as u32);
        }
    }
    None
}

/// The position of `name` among the first `count` keys of a record of the
/// runtime or of a binding, whose names are all different. The runtime asks
/// such records for the same few names again and again, so the position it
/// found last is tried first. It only counts when the key there is `name`
/// and no private field: a position from another record, or a race with
/// another thread, costs a search and never gives a wrong answer.
///
/// # Safety
/// As [`keys_find_slot_by_bytes`].
#[inline]
pub(crate) unsafe fn record_key_position(
    keys: super::ObjectKeys,
    count: u32,
    name: &[u8],
    search: impl FnOnce() -> Option<u32>,
) -> Option<u32> {
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    static LAST_POSITION: [AtomicU8; 64] = [const { AtomicU8::new(0) }; 64];
    let at = name.as_ptr() as usize;
    let last = &LAST_POSITION[(at ^ (at >> 6)) % LAST_POSITION.len()];
    let i = last.load(Relaxed);
    let (slots, len) = keys.dense_slots();
    if (i as usize) < (count as usize).min(len) {
        let key = crate::JSValue::from_bits((*slots.add(i as usize)).to_bits());
        if crate::string::js_string_key_matches_bytes(key, name)
            && !super::key_attrs::entry_is_private(super::key_attrs::keys_entry(
                keys.arr(),
                i as u32,
            ))
        {
            return Some(i as u32);
        }
    }
    let found = search();
    if let Some(Ok(i)) = found.map(u8::try_from) {
        last.store(i, Relaxed);
    }
    found
}

/// [`keys_array_dense_slots`] for a keys array the caller read out of a LIVE
/// `ShapeDescriptor`.
///
/// `descriptor.keys` is maintained by the COLLECTOR. When the keys array
/// moves, `shapes::scan_shape_table_rekey_mut` writes the forwarded address
/// back into every descriptor record in that family —
/// `unsafe { (*record).keys = addr as u64 }` — and a descriptor whose keys
/// array died is pruned in the same pass (`shape_keys_address_is_recycled`).
/// So the pointer read out of a live descriptor already IS the resolved live
/// head, and `clean_arr_ptr` on it re-derives a guarantee the collector has
/// already made.
///
/// Measured: `keys_array_dense_slots` was 16.2% of an `o[k]` read loop, and
/// `clean_arr_ptr` is what it spends that on.
///
/// # Safety
///
/// `keys` must be `ShapeDescriptor::keys` from a descriptor read on this same
/// straight-line path, with no allocation or safepoint since that read.
#[inline]
pub(crate) unsafe fn keys_array_dense_slots_resolved(
    keys: *const crate::array::ArrayHeader,
) -> (KeySlots, usize) {
    if super::overflow::is_table(keys) {
        let t = keys as *const super::overflow::Table;
        return (
            KeySlots::dense(super::overflow::keys_ptr(t).cast()),
            (*t).length as usize,
        );
    }

    if keys.is_null() {
        return (KeySlots::null(), 0);
    }
    let len = (*keys).length.min((*keys).capacity) as usize;
    (
        KeySlots::dense(crate::array::array_elements_ptr(keys) as *const f64),
        len,
    )
}

/// [`keys_find_slot_by_bytes`] for a keys array obtained from a live
/// descriptor — see [`keys_array_dense_slots_resolved`] for why the receiver
/// needs no second resolution.
///
/// # Safety
///
/// As [`keys_array_dense_slots_resolved`].
pub(crate) unsafe fn keys_find_slot_by_bytes_resolved(
    view: super::ObjectKeys,
    key_count: u32,
    key_bytes: &[u8],
) -> Option<u32> {
    let list: super::shapes::ShapeKeys = view.into();
    let keys = list.arr();
    if super::overflow::is_table(keys) {
        return super::overflow::find_bytes(keys.cast(), key_bytes);
    }

    if key_count >= KEYS_INDEX_THRESHOLD {
        // The indexed path owns its own receiver handling; hand it the
        // unresolved entry so its behaviour is bit-for-bit what it was.
        return keys_find_slot_by_bytes(view, key_count, key_bytes);
    }
    keys_find_slot_by_bytes_dense_resolved(keys, key_count, 0, key_bytes)
}

/// [`keys_find_slot_by_bytes_resolved`] for several keys at once: one walk of
/// the dense key list answers every probe, each with its most-derived slot
/// (back to front, as the one-key scan). An overflow table or an indexed list
/// answers each probe through the one-key lookup.
///
/// # Safety
/// As [`keys_find_slot_by_bytes_resolved`].
pub(crate) unsafe fn keys_find_slots_by_bytes_resolved<const N: usize>(
    view: super::ObjectKeys,
    key_count: u32,
    probes: [&[u8]; N],
) -> [Option<u32>; N] {
    let mut found = [None; N];
    let list: super::shapes::ShapeKeys = view.into();
    let keys = list.arr();
    if super::overflow::is_table(keys) || key_count >= KEYS_INDEX_THRESHOLD {
        for (slot, probe) in found.iter_mut().zip(probes) {
            *slot = keys_find_slot_by_bytes_resolved(view, key_count, probe);
        }
        return found;
    }
    let (slots, slot_len) = keys_array_dense_slots_resolved(keys);
    if slots.is_null() {
        return found;
    }
    let mut open = N;
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    for i in (0..(key_count as usize).min(slot_len)).rev() {
        let v = crate::JSValue::from_bits((*slots.add(i)).to_bits());
        let Some(stored) = crate::string::js_string_key_bytes(v, &mut sso) else {
            continue;
        };
        for (slot, probe) in found.iter_mut().zip(probes) {
            if slot.is_none() && crate::string::key_bytes_equal(stored, probe) {
                *slot = Some(i as u32);
                open -= 1;
            }
        }
        if open == 0 {
            break;
        }
    }
    found
}

/// THE lookup of a name in a key list: the position of the text `key_bytes`,
/// whose `key_bytes_hash` is `hash`, among the first `key_count` keys of
/// `view`. `None` is definite: the list does not hold the name.
///
/// From `KEYS_INDEX_THRESHOLD` keys on the list's own hash index answers. A
/// canonical list's index lives on its trie node, which the view carries; it
/// is built on the first lookup and freed with the list, and because a shared
/// prefix never changes it stays complete. An owned list (no node) is only
/// asked for the index it already has: a delete drops it, and rebuilding it
/// for one access doubled delete-heavy time (1570 -> 3064 ms measured), so it
/// is built only from `KEYS_INDEX_BUILD_THRESHOLD` keys on. The walk answers
/// for that list, and for every list below the threshold.
///
/// A name declared twice answers its highest position, the most-derived
/// declaration (#10595), by either way.
///
/// # Safety
/// As keys_array_dense_slots_resolved; hash is key_bytes_hash(key_bytes).
///
/// `key_word` is the probe key's own value word (0 when only its text is at
/// hand). A list word identical to it is the key, without reading bytes: the
/// same string is the same text. Any other word is still compared by bytes,
/// because a list may hold a string of the key's text that is not the probe's
/// word: a list written before its text's atom existed, a later noncanonical
/// declaration (the most-derived spelling wins, #10595), an inline short
/// string, or a compiled image atom whose registration met a live data atom
/// of the same text (two strings flagged as atoms, one text). So identity is
/// tried word by word inside the one back-to-front scan, never as a pass ahead
/// of it.
pub(crate) unsafe fn key_list_position(
    view: super::ObjectKeys,
    key_count: u32,
    key_word: u64,
    key_bytes: &[u8],
    hash: u64,
) -> Option<u32> {
    let keys = view.arr();
    if key_count >= KEYS_INDEX_THRESHOLD {
        if super::overflow::is_table(keys) {
            return super::overflow::find_bytes(keys.cast(), key_bytes);
        }
        match shapes::shape_slot_lookup_verdict(
            view,
            key_bytes,
            hash,
            key_count,
            key_count >= KEYS_INDEX_BUILD_THRESHOLD,
        ) {
            shapes::KeysIndexVerdict::Found(slot) => return Some(slot),
            shapes::KeysIndexVerdict::Absent => return None,
            shapes::KeysIndexVerdict::Unindexed => {}
        }
    }
    keys_find_slot_by_bytes_dense_resolved(keys, key_count, key_word, key_bytes)
}

#[inline]
unsafe fn keys_find_slot_by_bytes_dense_resolved(
    keys: *const crate::array::ArrayHeader,
    key_count: u32,
    key_word: u64,
    key_bytes: &[u8],
) -> Option<u32> {
    #[cfg(test)]
    note_list_walk(key_count);
    let (slots, slot_len) = if key_count >= KEYS_INDEX_THRESHOLD {
        // An owned wide list may have been reallocated: follow it.
        keys_array_dense_slots(keys)
    } else {
        keys_array_dense_slots_resolved(keys)
    };
    if slots.is_null() {
        return None;
    }
    let n = (key_count as usize).min(slot_len);
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    // #10595: back-to-front, like [`keys_find_slot_by_bytes`] above — a
    // subclass field that re-declares an ancestor's name holds two entries
    // in the packed keys array and only the LAST (most-derived) slot is ever
    // written. This resolved twin scanned FORWARD, so the one caller that
    // reaches it (`native_get::try_data_get_bytes`, the inherited/prototype
    // read) returned the never-initialised ancestor slot for exactly the
    // receiver #10595 fixed everywhere else.
    for i in (0..n).rev() {
        let bits = (*slots.add(i)).to_bits();
        if key_word != 0 && bits == key_word {
            return Some(i as u32);
        }
        // Names of one family differ in their length or at their end: most
        // are told apart here, without a comparison of their text.
        if crate::value::is_heap_string_bits(bits) && bits & crate::value::POINTER_MASK != 0 {
            let stored = (bits & crate::value::POINTER_MASK) as *const crate::StringHeader;
            let len = (*stored).byte_len as usize;
            if len != key_bytes.len()
                || (len != 0
                    && *crate::string::string_data(stored).add(len - 1) != key_bytes[len - 1])
            {
                continue;
            }
        }
        let v = crate::JSValue::from_bits(bits);
        if let Some(stored) = crate::string::js_string_key_bytes(v, &mut sso)
            && crate::string::key_bytes_equal(stored, key_bytes)
        {
            return Some(i as u32);
        }
    }
    None
}

#[cfg(test)]
thread_local! {
    static WIDE_LIST_WALKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A name lookup is about to compare a list's keys one by one.
#[cfg(test)]
fn note_list_walk(key_count: u32) {
    if key_count >= KEYS_INDEX_THRESHOLD {
        WIDE_LIST_WALKS.with(|n| n.set(n.get() + 1));
    }
}

/// How often this thread walked a list of `KEYS_INDEX_THRESHOLD` keys or more
/// for a name, since the last call.
#[cfg(test)]
pub(crate) fn take_wide_list_walks() -> u32 {
    WIDE_LIST_WALKS.with(|n| n.replace(0))
}

/// [`keys_find_slot_by_bytes`] for a key held as a `StringHeader`.
pub(crate) unsafe fn keys_find_slot_by_key_ptr(
    view: super::ObjectKeys,
    key_count: u32,
    key: *const crate::StringHeader,
) -> Option<u32> {
    let list: super::shapes::ShapeKeys = view.into();
    let keys = list.arr();
    // Magnitude only, deliberately: the original `< 0x10000` rejected the
    // handle band and nothing else, and this helper's callers tolerate a
    // `key` that is not a valid header (the length guard below catches it).
    if key.is_null() || !crate::value::addr_class::is_above_handle_band(key as usize) {
        return None;
    }
    // The callers this replaced tolerated a `key` that is not actually a
    // valid string header: `js_string_key_matches` compares LENGTHS first, so
    // a garbage `byte_len` was just a harmless mismatch. Building a slice from
    // that length instead reads it — the first version of this helper panicked
    // in an unrelated stream test with `range start index 2613749136200`.
    // Keep the old tolerance: a length that cannot be a real key falls back to
    // the length-guarded per-candidate compare below.
    let len = (*key).byte_len as usize;
    if len <= (*key).capacity as usize && len < (1 << 28) {
        let data = string_header_payload(key);
        return keys_find_slot_by_bytes(view, key_count, std::slice::from_raw_parts(data, len));
    }
    let (slots, slot_len) = keys_array_dense_slots(keys);
    if slots.is_null() {
        return None;
    }
    let n = (key_count as usize).min(slot_len);
    // #10595: same most-derived-wins scan direction as the fast path above.
    for i in (0..n).rev() {
        let v = crate::JSValue::from_bits((*slots.add(i)).to_bits());
        if crate::string::js_string_key_matches(v, key) {
            return Some(i as u32);
        }
    }
    None
}

/// Locate `key` in `obj`'s keys array via the shape record (#6759 C1:
/// keyed on keys_array identity — shared across same-shape objects —
/// replacing the per-object sidecar). Returns `Some(slot)` on a
/// content-validated hit, `None` on miss (caller falls through to
/// append/grow or the linear scan).
#[inline]
pub(crate) unsafe fn keys_index_lookup(
    _obj: *const ObjectHeader,
    keys: ObjectKeys,
    key_bytes: &[u8],
    key_hash: u64,
) -> Option<u32> {
    if super::overflow::is_table(keys.arr()) {
        return super::overflow::find_bytes(keys.arr().cast(), key_bytes);
    }

    let key_count = keys.count();
    if key_count < KEYS_INDEX_THRESHOLD {
        return None;
    }
    shapes::shape_slot_lookup(keys, key_bytes, key_hash, key_count, true)
}

#[inline]
pub(crate) unsafe fn keys_index_lookup_property(
    obj: *const ObjectHeader,
    keys: ObjectKeys,
    bytes: &[u8],
    hash: u64,
) -> Option<u32> {
    let slot = keys_index_lookup(obj, keys, bytes, hash)?;
    if !super::key_attrs::entry_is_private(super::key_attrs::keys_entry(keys.arr(), slot)) {
        return Some(slot);
    }
    keys_find_slot_in_namespace(keys.arr(), keys.count(), bytes, false)
}

/// Record a new (key_hash → slot) entry on the POST-append keys array's
/// shape after a key was appended. Caller passes `crate::object::object_keys_array(obj)`
/// (the definitive post-append array — a clone or grow-realloc lands
/// under its new identity, or nowhere if no shape entry exists yet) and
/// ensures `new_count` equals the new keys_array length.
#[inline]
pub(crate) fn keys_index_insert(
    keys: *const crate::array::ArrayHeader,
    new_count: u32,
    key_hash: u64,
    slot: u32,
) {
    if new_count < KEYS_INDEX_THRESHOLD {
        return;
    }
    shapes::shape_note_append(keys, new_count, key_hash, slot);
}

// Property strings and private names occupy separate namespaces even when
// their diagnostic spellings are equal. These variants are for property
// operations; the unfiltered lookup remains for layout and private storage.
#[inline]
pub(crate) unsafe fn keys_find_property_slot_by_bytes(
    view: super::ObjectKeys,
    count: u32,
    bytes: &[u8],
) -> Option<u32> {
    let list: super::shapes::ShapeKeys = view.into();
    let keys = list.arr();
    let slot = keys_find_slot_by_bytes(view, count, bytes)?;
    if !super::key_attrs::entry_is_private(super::key_attrs::keys_entry(keys, slot)) {
        return Some(slot);
    }
    keys_find_slot_in_namespace(keys, count, bytes, false)
}

#[inline]
pub(crate) unsafe fn keys_find_private_slot_by_bytes(
    view: super::ObjectKeys,
    count: u32,
    bytes: &[u8],
) -> Option<u32> {
    let keys = view.arr();
    // The overflow's hash index holds the property namespace only.
    if super::overflow::is_table(keys) {
        return keys_find_slot_in_namespace(keys, count, bytes, true);
    }
    let slot = keys_find_slot_by_bytes(view, count, bytes)?;
    if super::key_attrs::entry_is_private(super::key_attrs::keys_entry(keys, slot)) {
        return Some(slot);
    }
    keys_find_slot_in_namespace(keys, count, bytes, true)
}

unsafe fn keys_find_slot_in_namespace(
    keys: *const crate::array::ArrayHeader,
    count: u32,
    bytes: &[u8],
    private: bool,
) -> Option<u32> {
    #[cfg(test)]
    note_list_walk(count);
    let (slots, len) = keys_array_dense_slots(keys);
    if slots.is_null() {
        return None;
    }
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    for i in (0..(count as usize).min(len)).rev() {
        if super::key_attrs::entry_is_private(super::key_attrs::keys_entry(keys, i as u32))
            != private
        {
            continue;
        }
        let value = crate::JSValue::from_bits((*slots.add(i)).to_bits());
        if crate::string::js_string_key_bytes(value, &mut sso)
            .is_some_and(|key| crate::string::key_bytes_equal(key, bytes))
        {
            return Some(i as u32);
        }
    }
    None
}

#[inline]
pub(crate) unsafe fn keys_find_property_slot_by_key_ptr(
    view: super::ObjectKeys,
    count: u32,
    key: *const crate::StringHeader,
) -> Option<u32> {
    let list: super::shapes::ShapeKeys = view.into();
    let keys = list.arr();
    let slot = keys_find_slot_by_key_ptr(view, count, key)?;
    if !super::key_attrs::entry_is_private(super::key_attrs::keys_entry(keys, slot)) {
        return Some(slot);
    }
    keys_find_property_slot_by_bytes(
        view,
        count,
        std::slice::from_raw_parts(string_header_payload(key), (*key).byte_len as usize),
    )
}

// A caller already hashing for an accessor Bloom check need not hash again
// for the same shape's wide key index. Namespace filtering still inspects
// the selected live key entry, including same-spelling private/public keys.
/// # Safety
/// As keys_array_dense_slots_resolved; hash is key_bytes_hash(bytes).
pub(crate) unsafe fn keys_find_property_slot_by_bytes_resolved_hashed(
    view: super::ObjectKeys,
    count: u32,
    key_word: u64,
    bytes: &[u8],
    hash: u64,
) -> Option<u32> {
    let list: super::shapes::ShapeKeys = view.into();
    let keys = list.arr();
    let slot = key_list_position(view, count, key_word, bytes, hash)?;
    if !super::key_attrs::entry_is_private(super::key_attrs::keys_entry(keys, slot)) {
        return Some(slot);
    }
    keys_find_slot_in_namespace(keys, count, bytes, false)
}

#[cfg(test)]
mod tests_10595 {
    use super::*;

    /// #10595: a subclass field that re-declares an ancestor's field name is
    /// not deduplicated in the packed keys array built by
    /// `crates/perry-codegen/src/codegen/mod.rs` (ancestor fields first,
    /// then the class's own) — the array genuinely holds two entries for
    /// one logical property, oldest declaration first. Only the LAST
    /// (most-derived) slot is ever written, matching
    /// `class_field_global_index`'s "TS shadowing" resolution for the
    /// compile-time-typed path. A dynamic by-name lookup that returned the
    /// first match instead found the never-initialized ancestor slot.
    #[test]
    fn duplicate_key_name_resolves_to_the_last_occurrence() {
        let ancestor_key = crate::string::js_string_from_bytes(b"tag".as_ptr(), 3);
        let override_key = crate::string::js_string_from_bytes(b"tag".as_ptr(), 3);
        let keys = crate::array::js_array_alloc(4);
        let keys = crate::array::js_array_push(keys, JSValue::string_ptr(ancestor_key));
        let keys = crate::array::js_array_push(keys, JSValue::string_ptr(override_key));

        let lookup_key = crate::string::js_string_from_bytes(b"tag".as_ptr(), 3);
        unsafe {
            assert_eq!(
                keys_find_slot_by_key_ptr(crate::object::ObjectKeys::new(keys, 2), 2, lookup_key),
                Some(1),
                "must resolve to the most-derived slot (index 1), not the ancestor's (index 0)"
            );
            // `keys_find_slot_by_bytes` is the byte-slice twin the pointer
            // form delegates to for a valid header; pin it directly too.
            assert_eq!(
                keys_find_slot_by_bytes(crate::object::ObjectKeys::new(keys, 2), 2, b"tag"),
                Some(1),
                "byte-slice lookup must agree with the pointer-key lookup"
            );
            // The RESOLVED twin — the one `native_get::try_data_get_bytes`
            // reaches for an inherited read — scanned forward until it was
            // brought in line with the other two. Pinned separately because
            // its fast arm is a separate loop, not a delegation.
            assert_eq!(
                keys_find_slot_by_bytes_resolved(
                    crate::object::ObjectKeys::new(keys, 2),
                    2,
                    b"tag"
                ),
                Some(1),
                "the resolved lookup must agree: most-derived slot (index 1), \
                 not the ancestor's (index 0)"
            );
        }
    }

    /// The common (non-shadowing) case — a name that occurs exactly once —
    /// must be completely unaffected by scanning in reverse.
    #[test]
    fn single_occurrence_key_is_unaffected_by_scan_direction() {
        let a = crate::string::js_string_from_bytes(b"x".as_ptr(), 1);
        let b = crate::string::js_string_from_bytes(b"y".as_ptr(), 1);
        let keys = crate::array::js_array_alloc(4);
        let keys = crate::array::js_array_push(keys, JSValue::string_ptr(a));
        let keys = crate::array::js_array_push(keys, JSValue::string_ptr(b));

        let lookup_x = crate::string::js_string_from_bytes(b"x".as_ptr(), 1);
        let lookup_y = crate::string::js_string_from_bytes(b"y".as_ptr(), 1);
        unsafe {
            assert_eq!(
                keys_find_slot_by_key_ptr(crate::object::ObjectKeys::new(keys, 2), 2, lookup_x),
                Some(0)
            );
            assert_eq!(
                keys_find_slot_by_key_ptr(crate::object::ObjectKeys::new(keys, 2), 2, lookup_y),
                Some(1)
            );
        }
    }

    /// A key that is genuinely absent must still miss, in both scan
    /// directions.
    #[test]
    fn absent_key_is_not_found() {
        let a = crate::string::js_string_from_bytes(b"tag".as_ptr(), 3);
        let keys = crate::array::js_array_alloc(4);
        let keys = crate::array::js_array_push(keys, JSValue::string_ptr(a));

        let lookup = crate::string::js_string_from_bytes(b"tagViaGetter".as_ptr(), 12);
        unsafe {
            assert_eq!(
                keys_find_slot_by_key_ptr(crate::object::ObjectKeys::new(keys, 1), 1, lookup),
                None
            );
        }
    }
}

#[cfg(test)]
mod record_position_tests {
    use super::*;

    unsafe fn record(names: &[&[u8]]) -> *mut ObjectHeader {
        let obj = crate::object::js_object_alloc(0, 4);
        for (i, name) in names.iter().enumerate() {
            let key = crate::string::intern_ascii_literal(name);
            crate::object::js_object_set_field_by_name(obj, key, i as f64);
        }
        obj
    }

    unsafe fn read(obj: *mut ObjectHeader, name: &[u8]) -> Option<f64> {
        let value = crate::object::field_get_set::js_object_record_get_by_bytes(
            obj,
            name.as_ptr(),
            name.len(),
        );
        (!value.is_undefined()).then(|| value.to_number())
    }

    /// The same name at another position, at none, and past what the table
    /// remembers: the answer is the one a search gives.
    #[test]
    fn a_remembered_position_never_answers_for_another_record() {
        crate::gc::initialize_runtime_fixture();
        let _no_move = crate::gc::GcSuppressScope::new();
        let name: &'static [u8] = b"wanted";
        unsafe {
            let first = record(&[b"wanted", b"a", b"b"]);
            let last = record(&[b"a", b"b", b"wanted"]);
            let without = record(&[b"a", b"b", b"c"]);
            let empty = record(&[]);
            for _ in 0..3 {
                assert_eq!(read(first, name), Some(0.0));
                assert_eq!(read(last, name), Some(2.0));
                assert_eq!(read(last, name), Some(2.0));
                assert_eq!(read(without, name), None);
                assert_eq!(read(empty, name), None);
            }
            let names: Vec<String> = (0..300).map(|i| format!("key{i}")).collect();
            let mut keys: Vec<&[u8]> = names.iter().map(|n| n.as_bytes()).collect();
            keys.push(name);
            let wide = record(&keys);
            for _ in 0..2 {
                assert_eq!(read(wide, name), Some(300.0));
                assert_eq!(read(first, name), Some(0.0));
            }
        }
    }

    /// A name asked for again is found where it was, without a search.
    #[test]
    fn a_name_asked_for_again_needs_no_search() {
        crate::gc::initialize_runtime_fixture();
        let _no_move = crate::gc::GcSuppressScope::new();
        unsafe {
            let obj = record(&[b"x", b"y", b"z"]);
            let keys = crate::object::object_keys(obj);
            let mut searches = 0;
            // Another test may use the same entry in between: ask a few times.
            for _ in 0..10 {
                let found = record_key_position(keys, 3, b"y", || {
                    searches += 1;
                    Some(1)
                });
                assert_eq!(found, Some(1));
            }
            assert!(searches < 10);
        }
    }
}
