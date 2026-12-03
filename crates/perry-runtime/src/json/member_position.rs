//! Where a member of a JSON walk lives after user code ran.
//!
//! SerializeJSONObject takes the keys `K` once, then does `Get(value, P)` for
//! each `P` in `K`. The object walks keep `K` as the keys list they started
//! from (the snapshot) and read each member at its key's position. That
//! holds while the object still carries that list. User code the walk runs
//! (a member's `toJSON`, a replacer, a nested getter) can delete a sibling:
//! a dictionary delete leaves a hole and keeps every other position, but a
//! named delete is a shape step that moves the later slots down. So once the
//! object's keys list is not the snapshot's, each snapshot key is found again
//! on the current list, at its old position first.

use crate::object::KeySlots;

/// The object's current keys (`slots`, `count`), or `None` while they are
/// still the snapshot (`snapshot` is the snapshot's slots): positions hold.
///
/// # Safety
/// `obj` is a live object whose walk took `snapshot` from its keys.
#[inline]
pub(crate) unsafe fn keys_if_moved(
    obj: *const crate::ObjectHeader,
    snapshot: KeySlots,
) -> Option<(KeySlots, usize)> {
    let view = crate::object::object_keys(obj);
    let (slots, _) = crate::object::keys_array_dense_slots(view.arr());
    (slots.add(0) != snapshot.add(0)).then_some((slots, view.count() as usize))
}

/// The position snapshot key `key_bits` (at snapshot position `f`) has in the
/// current keys `now`, or `None` when the object no longer has it.
///
/// # Safety
/// `now` are the live slots and count from [`keys_if_moved`], read after the
/// last call that could run user code or collect.
pub(crate) unsafe fn member_position_now(
    now: (KeySlots, usize),
    key_bits: u64,
    f: u32,
) -> Option<u32> {
    let (slots, count) = now;
    if slots.is_null() {
        return None;
    }
    let at = |i: usize| (*slots.add(i)).to_bits();
    if (f as usize) < count && at(f as usize) == key_bits {
        return Some(f);
    }
    if let Some(i) = (0..count).find(|&i| at(i) == key_bits) {
        return Some(i as u32);
    }
    // The same name in another representation (a heap key against its SSO
    // form): compare the bytes.
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let want =
        crate::string::js_string_key_bytes(crate::JSValue::from_bits(key_bits), &mut scratch)?
            .to_vec();
    let mut have = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    (0..count)
        .find(|&i| {
            let bits = at(i);
            bits != crate::value::TAG_HOLE
                && crate::string::js_string_key_bytes(crate::JSValue::from_bits(bits), &mut have)
                    == Some(want.as_slice())
        })
        .map(|i| i as u32)
}
