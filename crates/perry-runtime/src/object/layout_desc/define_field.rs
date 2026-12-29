//! A definition that fills a family-born instance's layout slot: DefineField
//! of a class field (`js_class_field_add`), and a constructor's
//! `Object.defineProperty(this, k, {...})` of a key the layout carries with
//! the definition's attributes.

use super::store::{FamilyAdd, family_add_kind, fill_in_order};
use super::{LAYOUT_KEY_LATE, family_desc_of};
use crate::object::ObjectHeader;

/// Only the out-of-order case can allocate. Its caller holds the operands
/// it needs after the sibling step in GC handles.
pub(crate) enum DefinedFill {
    Filled,
    MoveLast { pos: u32, slot: u32 },
    Declined,
}

/// DefineField (`js_class_field_add`) of string key `key` on family object
/// `receiver` whose layout names the key and whose slot for it holds the
/// hole: the field's definition fills the slot in place, like the store
/// probe's hole fill (`layout_probe::hole_fill_admitted`) but without its
/// chain test, since DefineField defines an own property and never consults
/// the prototype chain. The receiver alone decides ([`fill_defined`]); a
/// class field is a plain data property, so only a key whose layout byte is
/// plain (`LAYOUT_KEY_LATE`) is filled.
///
/// # Safety
/// As [`super::family_store`].
pub(crate) unsafe fn family_define_field(receiver: f64, key: f64, value: f64) -> DefinedFill {
    let Some(obj) = layout_receiver(receiver, key) else {
        return if define_symbol_field(receiver, key, value) {
            DefinedFill::Filled
        } else {
            DefinedFill::Declined
        };
    };
    if family_desc_of(obj).is_none() {
        return DefinedFill::Declined;
    }
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if (*gc)._reserved & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS != 0 {
        return DefinedFill::Declined;
    }
    fill_defined(obj, key, LAYOUT_KEY_LATE, value)
}

/// [`family_define_field`] of a symbol key.
///
/// # Safety
/// As [`super::family_store`].
unsafe fn define_symbol_field(receiver: f64, key: f64, value: f64) -> bool {
    let bits = receiver.to_bits();
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG
        || crate::symbol::js_is_symbol(key) == 0
    {
        return false;
    }
    let obj = (bits & crate::value::POINTER_MASK) as *mut ObjectHeader;
    if family_desc_of(obj).is_none() {
        return false;
    }
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if (*gc)._reserved
        & (crate::gc::OBJ_FLAG_HAS_DESCRIPTORS
            | crate::gc::OBJ_FLAG_FROZEN
            | crate::gc::OBJ_FLAG_SEALED
            | crate::gc::OBJ_FLAG_NO_EXTEND
            | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES)
        != 0
        || (crate::object::proto_validity::any_prototype_marked()
            && crate::object::proto_validity::object_is_marked_prototype(obj as usize))
    {
        return false;
    }
    let symbol = (key.to_bits() & crate::value::POINTER_MASK) as usize;
    crate::object::shaped_symbols::fill_listed_hole(obj, symbol, value.to_bits(), 0)
}

/// A new data descriptor fills an optional slot when its writable,
/// enumerable and configurable flags match the layout entry. With a later
/// key present, the sibling lists the filled key last. In both orders the
/// shape carries the attributes, and the field guard bit stays clear.
/// Accessors and mismatched entries take the ordinary definition path.
///
///
/// # Safety
/// As [`super::family_store`].
/// `obj`'s key `key` is a hole (`key_view::own_key_is_hole`).
#[inline(never)]
pub(super) unsafe fn family_define_own(
    obj: *mut ObjectHeader,
    key: f64,
    descriptor: &crate::object::object_ops::DescView<'_>,
) -> bool {
    use crate::object::key_attrs::{
        ENTRY_NON_CONFIGURABLE, ENTRY_NON_ENUMERABLE, ENTRY_NON_WRITABLE,
    };
    use crate::object::object_ops::{
        DESC_CONFIGURABLE, DESC_ENUMERABLE, DESC_GET, DESC_SET, DESC_VALUE, DESC_WRITABLE,
    };
    if descriptor.has(DESC_GET) || descriptor.has(DESC_SET) {
        return false;
    }
    // A decoded true clears its bit. An omitted flag defaults to false for
    // a new key.
    let mut entry = 0u8;
    for (field, bit) in [
        (DESC_WRITABLE, ENTRY_NON_WRITABLE),
        (DESC_ENUMERABLE, ENTRY_NON_ENUMERABLE),
        (DESC_CONFIGURABLE, ENTRY_NON_CONFIGURABLE),
    ] {
        let bits = if descriptor.has(field) {
            descriptor.read(field).bits()
        } else {
            crate::value::TAG_FALSE
        };
        if bits == crate::value::TAG_FALSE {
            entry |= bit;
        } else if bits != crate::value::TAG_TRUE {
            return false;
        }
    }
    let value = if descriptor.has(DESC_VALUE) {
        descriptor.read(DESC_VALUE).bits()
    } else {
        crate::value::TAG_UNDEFINED
    };
    if crate::symbol::js_is_symbol(key) != 0 {
        let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
        let symbol = (key.to_bits() & crate::value::POINTER_MASK) as usize;
        return (*gc)._reserved & crate::gc::OBJ_FLAG_NO_EXTEND == 0
            && super::super::shaped_symbols::fill_listed_hole(obj, symbol, value, entry);
    }
    match fill_defined(obj, key, LAYOUT_KEY_LATE | entry, f64::from_bits(value)) {
        DefinedFill::Filled => true,
        DefinedFill::MoveLast { pos, slot } => {
            super::super::shapes::fill_last(obj, pos, slot, value).is_ok()
        }
        DefinedFill::Declined => false,
    }
}

/// The object a NaN-boxed `receiver` points at, when `key` is a string.
/// [`family_add_kind`] decides whether its layout names the key.
#[inline(always)]
unsafe fn layout_receiver(receiver: f64, key: f64) -> Option<*mut ObjectHeader> {
    let bits = receiver.to_bits();
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG
        || !crate::JSValue::from_bits(key.to_bits()).is_any_string()
    {
        return None;
    }
    Some((bits & crate::value::POINTER_MASK) as *mut ObjectHeader)
}

/// Fill the hole of object `obj`'s key `key` (a string) with `value` when
/// its layout names the key with attribute byte `attrs` ([`family_add_kind`]:
/// a family layout or a layout with optional keys, the slot the hole) and
/// the receiver is extensible. A later present key requires a sibling
/// step before the slot can be filled.
unsafe fn fill_defined(obj: *mut ObjectHeader, key: f64, attrs: u8, value: f64) -> DefinedFill {
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some(bytes) =
        crate::string::js_string_key_bytes(crate::JSValue::from_bits(key.to_bits()), &mut sso)
    else {
        return DefinedFill::Declined;
    };
    let Some(FamilyAdd::Late {
        pos,
        slot,
        attrs: a,
    }) = family_add_kind(obj, bytes)
    else {
        return DefinedFill::Declined;
    };
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if a != attrs
        || (*gc)._reserved
            & (crate::gc::OBJ_FLAG_FROZEN
                | crate::gc::OBJ_FLAG_SEALED
                | crate::gc::OBJ_FLAG_NO_EXTEND
                | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES)
            != 0
    {
        return DefinedFill::Declined;
    }
    match fill_in_order(obj, pos, slot, true, value.to_bits()) {
        Ok(()) => DefinedFill::Filled,
        Err(true) => DefinedFill::MoveLast { pos, slot },
        Err(false) => DefinedFill::Declined,
    }
}
