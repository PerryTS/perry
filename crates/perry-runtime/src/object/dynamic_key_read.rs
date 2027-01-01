//! Computed string-key reads, `o[k]` with a runtime string `k` (#10753).
//!
//! A static read site holds its key's ATOM and compares the receiver's ShapeId
//! against its cache; a computed read has neither, so the generic path resolves every
//! read by name: validate the key's UTF-8, hash it for the accessor Bloom,
//! classify the receiver, byte-compare the key against the shape's key list —
//! and, for a key the receiver lacks, repeat the whole generic Get on
//! `%Object.prototype%`.
//!
//! [`js_typed_feedback_object_get_field_by_key_f64`] answers from shapes first,
//! in this order, and only then takes the generic by-value entry:
//!
//! 1. **The receiver's shape, by key word.** The receiver's ShapeId (its `+4`
//!    word) names an ordinary record whose leading POSBOUND key positions ARE
//!    its inline slots; a canonical key list holds each key's ATOM, which is the
//!    very value a pooled key literal evaluates to, and a key taken from the
//!    list itself (`Object.keys`, `for…in`) is the list's own word. So the key
//!    is compared as one word per position, the megamorphic read front's
//!    confirm (`ic_miss::read_confirm`) without a site guess. A match is the
//!    property; a mismatch proves nothing (a non-atom string of the same text)
//!    and falls through.
//! 2. **The megamorphic read stub**, on the key's CONTENT bits: the own slots
//!    the generic lane and this entry prime (spill and overflow slots,
//!    non-atom keys), and the confirmed ABSENT verdicts this entry primes
//!    (below).
//! 3. **The receiver's own key list, once.** The same lookup that proves a key
//!    absent finds a present one: its slot is read and filed in the stub, so
//!    the generic Get never repeats the lookup for an own data key.
//!
//! # Absent keys
//!
//! An absent key is answered by the receiver's ShapeId plus
//! `%Object.prototype%`'s, the facts of a depth-1 ABSENT holder entry
//! (`method_site::read_holder`). Before the generic Get, the shapes are asked
//! whether they prove the key absent
//! (`read_holder::dynamic_absent_terminal`, allocation-free); after it, an
//! `undefined` answer files the verdict in the stub under the receiver's
//! token. Everything the verdict needs is a value — the token, the key's
//! content bits and the terminal ShapeId — so nothing is held across the Get,
//! which can collect.
//!
//! Every answer here is GC-free: no allocation, no collection, no user code.

use super::ObjectHeader;
use crate::codegen_abi::LayoutWord;

pub(crate) mod census;

/// Inline slot `slot` of `obj`.
#[inline(always)]
unsafe fn inline_slot(obj: *const ObjectHeader, slot: usize) -> f64 {
    *((obj as *const u8).add(std::mem::size_of::<ObjectHeader>() + slot * 8) as *const f64)
}

/// The key's content bits for the read stub, or `None` when it has none (a
/// heap key past the inline length, or non-ASCII).
///
/// # Safety
/// `key_bits` is a string value.
#[inline(always)]
unsafe fn stub_key_bits(key_bits: u64) -> Option<u64> {
    if crate::value::is_short_string_bits(key_bits) {
        return Some(key_bits);
    }
    super::read_stub::read_stub_key_bits(crate::value::JSValue::from_bits(key_bits).as_string_ptr())
}

/// The shape answer (module docs, 1 and 2), or `None` for the generic Get.
///
/// `obj_box` is the receiver as the program holds it; only a POINTER-tagged
/// value above the handle floor is read, exactly the receivers whose `+4` word
/// the emitted read compares as a ShapeId (rule 3: no other cell kind can hold
/// a ShapeId there).
///
/// # Safety
/// `obj_box` and `key_bits` are live values.
#[inline]
pub(crate) unsafe fn shape_answer(obj_box: u64, key_bits: u64) -> Option<f64> {
    if obj_box >> 48 != 0x7FFD {
        return None;
    }
    let addr = (obj_box & crate::value::POINTER_MASK) as usize;
    if addr < perry_abi::RECEIVER_HANDLE_FLOOR {
        return None;
    }
    if !crate::value::is_string_bits(key_bits) {
        return None;
    }
    let obj = addr as *const ObjectHeader;
    if let Some(value) = positional_slot_answer(obj, key_bits) {
        return Some(value);
    }
    let content = stub_key_bits(key_bits)?;
    super::read_stub::read_stub_lookup_or_absent(obj, content)
}

/// The existing plain positional-shape proof, shared with saturated holder
/// sites. This reads the shape itself; it consults no read stub or site memo.
///
/// # Safety
/// `obj` is a live POINTER-tagged receiver above the handle floor. Its +4
/// word is a ShapeId only for an ordinary object; all other cells miss the
/// positional-shape directory. `key_bits` is a string value.
#[inline]
pub(crate) unsafe fn positional_slot_answer(
    obj: *const ObjectHeader,
    key_bits: u64,
) -> Option<f64> {
    let shape_id = (*obj).shape_word();
    if let Some((keys, bound)) = super::shapes::plain_positional_key_words(
        super::shapes::ordinary_dir_addr(),
        LayoutWord(shape_id),
    ) {
        if bound >= super::KEYS_INDEX_THRESHOLD as usize {
            return wide_positional_slot_answer(obj, key_bits);
        }
        // A record of no keys may have no keys array to take words of.
        if bound == 0 {
            return None;
        }
        let words = keys.words();
        for i in 0..bound {
            if *words.add(i) == key_bits {
                return Some(inline_slot(obj, i));
            }
        }
    }
    None
}

/// [`positional_slot_answer`] for a receiver of many keys: its key list's own
/// index finds the name by its text, so the answer costs the same at every
/// width and does not need the key to be the very string the list holds.
///
/// # Safety
/// As [`positional_slot_answer`].
#[inline(never)]
unsafe fn wide_positional_slot_answer(obj: *const ObjectHeader, key_bits: u64) -> Option<f64> {
    let (keys, bound) = super::shapes::plain_positional_keys(
        super::shapes::ordinary_dir_addr(),
        LayoutWord((*obj).shape_word()),
    )?;
    let key = crate::JSValue::from_bits(key_bits);
    let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let bytes = crate::string::js_string_key_bytes(key, &mut buf)?;
    let hash = if key.is_string() && crate::string::is_property_atom(key.as_string_ptr()) {
        crate::string::property_atom_hash(key.as_string_ptr())
    } else {
        super::key_bytes_hash(bytes.as_ptr(), bytes.len())
    };
    let position = super::keys_lookup::key_list_position(keys, keys.count(), key_bits, bytes, hash)
        .filter(|&position| position < bound)?;
    let value = inline_slot(obj, position as usize);
    // The generic read resolves what an `undefined` slot may stand for.
    let bits = value.to_bits();
    (bits != crate::value::TAG_UNDEFINED && bits != crate::value::TAG_HOLE).then_some(value)
}

/// What the receiver's shapes answered before the generic Get.
enum Prepass {
    /// The receiver's own data slot held the property: the read's value.
    Value(f64),
    /// What a confirmed `undefined` may file: `(receiver token, key content
    /// bits, terminal ShapeId)`, all values, computed before the Get.
    Absent(u64, u64, u32),
    /// Nothing proved; the generic Get answers alone.
    Unknown,
}

/// The receiver's own-key verdict for `key_bits`, from one lookup of its
/// shape's key list (`read_holder::dynamic_own_or_absent`).
///
/// An own DATA hit is read straight from its slot and filed in the read stub
/// under the receiver's token, as the generic by-name lane files the own
/// slots it resolves (`get_field_by_name::prime_read_stub`): the next read of
/// the key on a receiver with this shape is answered by the stub, and the
/// lookup is not repeated by the generic Get. An absent verdict is returned
/// for the caller to file once the Get confirms it.
///
/// Only receivers the stub may answer for are asked ([`read_stub_token`]:
/// an object with a real class id, no descriptors, a live shape), and the
/// `process.env` object, whose reads have their own semantics, is refused.
///
/// # Safety
/// As [`shape_answer`].
///
/// [`read_stub_token`]: super::read_stub::read_stub_token
unsafe fn own_or_absent(obj_box: u64, key_bits: u64) -> Prepass {
    use super::method_site::read_holder::{DynamicKeyVerdict, dynamic_own_or_absent};
    if obj_box >> 48 != 0x7FFD || !crate::value::is_string_bits(key_bits) {
        return Prepass::Unknown;
    }
    let Some(content) = stub_key_bits(key_bits) else {
        return Prepass::Unknown;
    };
    let addr = (obj_box & crate::value::POINTER_MASK) as usize;
    let obj = addr as *const ObjectHeader;
    let Some(token) = super::read_stub::read_stub_token(obj) else {
        return Prepass::Unknown;
    };
    if crate::process::is_process_env_ptr(addr) {
        return Prepass::Unknown;
    }
    let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some(name) =
        crate::string::js_string_key_bytes(crate::JSValue::from_bits(content), &mut buf)
    else {
        return Prepass::Unknown;
    };
    match dynamic_own_or_absent(obj, name) {
        Some(DynamicKeyVerdict::Own { slot, live }) => {
            let value = super::field_get_set::object_field_at_with_live(obj, slot, live);
            // A tombstoned slot (#9064) continues the lookup past the
            // receiver, and an `undefined` read under a native-handle alias
            // is the generic entry's to resolve.
            if value.bits() == crate::value::TAG_HOLE
                || (value.is_undefined() && super::native_this_alias::object_alias(obj).is_some())
            {
                return Prepass::Unknown;
            }
            let slot_word = if slot < live {
                slot
            } else {
                slot | crate::proxy::IC_SLOT_OVERFLOW_BIT
            };
            super::read_stub::read_stub_prime(obj, content, slot_word);
            Prepass::Value(f64::from_bits(value.bits()))
        }
        Some(DynamicKeyVerdict::Absent(terminal)) => Prepass::Absent(token, content, terminal),
        None => Prepass::Unknown,
    }
}

/// `o[k]` for a string `k` (the computed-read lowering's string arm): the
/// shape answer, else the generic by-value read
/// (`typed_feedback::js_typed_feedback_object_get_field_by_value_f64`, which
/// this takes the same `site_id`, `obj` and `key` for).
///
/// `obj_box` is the receiver's NaN-boxed value, which the shape answer reads;
/// `obj` is the handle the generic entry takes.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_feedback_object_get_field_by_key_f64(
    site_id: u64,
    obj: *const ObjectHeader,
    key: f64,
    obj_box: f64,
) -> f64 {
    let (obj_bits, key_bits) = (obj_box.to_bits(), key.to_bits());
    census::record(site_id, key_bits);
    unsafe {
        if let Some(v) = shape_answer(obj_bits, key_bits) {
            return v;
        }
    }
    let prepass = unsafe { own_or_absent(obj_bits, key_bits) };
    if let Prepass::Value(v) = prepass {
        return v;
    }
    let value =
        crate::typed_feedback::js_typed_feedback_object_get_field_by_value_f64(site_id, obj, key);
    if let Prepass::Absent(token, content, terminal) = prepass
        && value.to_bits() == crate::value::TAG_UNDEFINED
    {
        super::read_stub::read_stub_prime_absent(token, content, terminal);
    }
    value
}

#[cfg(test)]
#[path = "dynamic_key_read_tests.rs"]
mod tests;
