//! The runtime-layout lineage of a shape (object model, layout lineage).
//!
//! A runtime instance layout with fixed slots that native code reads
//! (`INCOMING_MESSAGE`, `SERVER_RESPONSE`: the payload cell, the request's
//! header view) stays the authority for those slots when the program adds
//! keys to its object (`req[sym] = meta`, `res.write = ...`). Such an add
//! moves the object to a dynamic shape whose key list holds the layout's
//! keys, each at the same slot: the add appends, it never moves a key; an
//! out-of-order fill of an optional key (`shapes_fill_last`) moves that key
//! last in the list, still at its slot. The shape's record names that layout
//! as its *runtime base*, so a native reader answers from the fixed slot
//! instead of a key lookup. Native readers address slots, never positions.
//!
//! The base is a function of the two records' immutable facts: the key list
//! entries (key, entry byte, storage slot), the slots' field lanes, the
//! inline width, the kind and no integrity level. Every record states it
//! from the moment it is published (a two-bit field of its key-prefix facts
//! byte, `ShapeRecord::runtime_base_code`, derived beside the record's other
//! key-prefix facts), so a reader loads one field: no search, no recheck. It
//! is never identity and no table holds it. A deleted base key leaves a hole
//! in its slot, which every reader still treats as absence.
//!
//! The third lineage is the native payload birth (`native_payload::
//! alloc_with_cell`): every instance of a native payload family (a net
//! socket, a server, a hash) is born with `[[NativePayload]]` as its first
//! key, in inline slot 0. A record whose immutable key prefix starts so
//! states code 3, and the payload reader loads slot 0 instead of a key
//! lookup. The key is private and runtime-only: no program write, delete or
//! reflection reaches it. An optional fill moves only the filled key,
//! so the initialized payload stays first on the sibling too.

use super::*;

use crate::codegen_abi::LayoutWord;

/// The runtime instance layouts whose fixed slots native readers use, in
/// code order (code = index + 1).
#[inline(always)]
fn bases() -> [u32; 2] {
    use crate::object::runtime_layouts as rl;
    [rl::INCOMING_MESSAGE::WORD, rl::SERVER_RESPONSE::WORD]
}

/// The runtime instance layout (its word) whose fixed slots an object on
/// the unshadowed layout word `word` keeps: `word` itself when it is one,
/// the base its record states, or 0.
#[inline]
pub(crate) fn runtime_base_of_word(word: u32) -> u32 {
    let [incoming, response] = bases();
    if word == incoming || word == response {
        return word;
    }
    // Shadowed words are the caller's to strip.
    if word & crate::object::layout_desc::LAYOUT_SHADOW_BIT != 0 {
        return 0;
    }
    let Some(record) = ShapeSlab::agent_record_for_word_present(LayoutWord(word)) else {
        return 0;
    };
    // SAFETY: a present slab record of this agent.
    match unsafe { (*record).runtime_base_code() } {
        1 => incoming,
        2 => response,
        _ => 0,
    }
}

/// Whether an object on `word` has the keys and the prototype of the runtime
/// layout `base` and nothing else: optional keys may be filled in any order.
pub(crate) fn adds_nothing_to_runtime_base(word: u32, base: u32) -> bool {
    if word == base {
        return true;
    }
    let record = |word| ShapeSlab::agent_record_for_word_present(LayoutWord(word));
    runtime_base_of_word(word) == base
        && record(word).zip(record(base)).is_some_and(|(own, layout)| {
            // SAFETY: present slab records of this agent.
            let (own, layout) = unsafe { (&*own, &*layout) };
            own.logical_key_count == layout.logical_key_count && own.proto_id == layout.proto_id
        })
}

/// The inline slot of `[[NativePayload]]` on an object whose unshadowed
/// layout word is `word`: the payload slot of the runtime layout it is on or
/// descends from (`INCOMING_MESSAGE`, `SERVER_RESPONSE`), slot 0 for a
/// native payload birth ([`PAYLOAD_BIRTH_CODE`]), else `None` (the caller
/// looks the key up in the key list). The shape is the authority: one
/// compare per layout word, else one load of the record's base field.
#[inline]
pub(crate) fn payload_slot_of_word(word: u32) -> Option<u32> {
    use crate::object::runtime_layouts as rl;
    let [incoming, response] = bases();
    let code = if word == incoming {
        1
    } else if word == response {
        2
    } else {
        if word & crate::object::layout_desc::LAYOUT_SHADOW_BIT != 0 {
            return None;
        }
        let record = ShapeSlab::agent_record_for_word_present(LayoutWord(word))?;
        // SAFETY: a present slab record of this agent.
        unsafe { (*record).runtime_base_code() }
    };
    match code {
        1 => Some(rl::incoming_slot::PAYLOAD),
        2 => Some(rl::response_slot::PAYLOAD),
        PAYLOAD_BIRTH_CODE => Some(0),
        _ => None,
    }
}

/// The runtime base code of a native payload birth's lineage.
pub(in crate::object) const PAYLOAD_BIRTH_CODE: u32 = 3;

/// The runtime base code of `record`, published (or republished) under
/// `word`: 0 none, else the index + 1 of the base layout it descends from.
/// Kind, key count and inline width exclude incompatible records before
/// comparing any key.
pub(in crate::object) fn runtime_base_code_of(record: &ShapeRecord, word: u32) -> u32 {
    let mut code = 0;
    for base in bases() {
        code += 1;
        if word == base {
            return code;
        }
        let Some(base_record) = ShapeSlab::agent_record_for_word_present(LayoutWord(base)) else {
            continue;
        };
        // SAFETY: a present slab record of this agent; `record` is the
        // caller's copy (never the slab row being written), and both key
        // lists are live while nothing allocates here.
        if unsafe { descends_from(record, &*base_record) } {
            return code;
        }
    }
    // SAFETY: `record` is the caller's copy; its key list is live while
    // nothing allocates here.
    if unsafe { payload_birth_prefix(record) } {
        return PAYLOAD_BIRTH_CODE;
    }
    0
}

/// Does `record`'s immutable key prefix start with `[[NativePayload]]`, a
/// private entry stored in inline slot 0 as a boxed value, on an ordinary
/// object? That is the key list `native_payload::alloc_with_cell` gives
/// every native payload birth, and every add after it keeps.
///
/// # Safety
/// `record`'s key list is live; nothing allocates while it is read.
unsafe fn payload_birth_prefix(record: &ShapeRecord) -> bool {
    if record.logical_key_count == 0
        || record.keys == 0
        || record.live_inline_slot_count == 0
        || !(record.kind_is(ShapeObjectKind::Ordinary)
            || record.kind_is(ShapeObjectKind::OrdinaryUnmarked))
    {
        return false;
    }
    // No object lists the key before its symbol is bound.
    let Some(symbol) = crate::object::runtime_layouts::bound_runtime_symbol(
        &crate::object::runtime_layouts::NP_SYMBOL_NATIVE_PAYLOAD,
    ) else {
        return false;
    };
    let keys = crate::object::ObjectKeys::new(
        record.keys as usize as *mut crate::ArrayHeader,
        record.logical_key_count,
    );
    keys.get(0).bits() == crate::value::POINTER_TAG | symbol as u64
        && keys_prefix_is_immutable(keys.arr())
        && keys.storage_slot(0) == 0
        && crate::object::key_attrs::keys_entry(keys.arr(), 0)
            & crate::object::key_attrs::ENTRY_PRIVATE
            != 0
        && record.lane(0) == crate::object::field_rep::REP_ANY
}

/// Does `own` keep every key of `layout` at its slot with its entry and
/// lane, inline, with the same kind, both on immutable key prefixes and with
/// no integrity level? A key's position is free (a fill-last step moved an
/// optional key later): a layout key is checked at its own position first,
/// else found in `own`'s list by its key word.
///
/// # Safety
/// Both records' key lists are live; nothing allocates while they are read.
unsafe fn descends_from(own: &ShapeRecord, layout: &ShapeRecord) -> bool {
    let count = layout.logical_key_count;
    if count == 0
        || own.logical_key_count < count
        || own.keys == 0
        || layout.keys == 0
        || own.live_inline_slot_count < layout.live_inline_slot_count
        || !own.same_kind_as(layout)
    {
        return false;
    }
    let keys = crate::object::ObjectKeys::new(
        own.keys as usize as *mut crate::ArrayHeader,
        own.logical_key_count,
    );
    let layout_keys =
        crate::object::ObjectKeys::new(layout.keys as usize as *mut crate::ArrayHeader, count);
    if own.integrity_flags() != 0
        || layout.integrity_flags() != 0
        || !keys_prefix_is_immutable(keys.arr())
        || !keys_prefix_is_immutable(layout_keys.arr())
    {
        return false;
    }
    (0..count).all(|i| {
        let slot = layout_keys.storage_slot(i);
        let key = layout_keys.get(i).bits();
        let at = if keys.get(i).bits() == key {
            Some(i)
        } else {
            (0..own.logical_key_count).find(|&j| keys.get(j).bits() == key)
        };
        at.is_some_and(|j| {
            keys.storage_slot(j) == slot
                && crate::object::key_attrs::keys_entry(keys.arr(), j)
                    == crate::object::key_attrs::keys_entry(layout_keys.arr(), i)
        }) && slot < layout.live_inline_slot_count
            && own.lane(slot) == layout.lane(slot)
    })
}
