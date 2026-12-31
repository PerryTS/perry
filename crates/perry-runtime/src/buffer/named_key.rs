//! `buf[name]` on a Node `Buffer`, read and written by a run-time string key.
//!
//! Own properties of a Buffer live in its bag, a null-prototype object that
//! the first of them attaches; a method is a slot of `Buffer.prototype`. Both
//! halves answer from those layouts alone, without running program code, and
//! decline whatever the layouts do not prove: the complete `[[Get]]` and
//! `[[Set]]` own integer-indexed keys, accessors, attributed keys and a
//! prototype of the Buffer's own.

use super::store;
use crate::object::ObjectHeader;
use crate::object::layout_probe::lookup::{self, Key, Own};

/// The key names no element: element keys never reach own properties or the
/// prototype chain (`CanonicalNumericIndexString`, 7.1.21).
fn is_plain_name(bytes: &[u8]) -> bool {
    match bytes.first() {
        Some(b) => {
            !b.is_ascii_digit()
                && !matches!(b, b'-' | b'#')
                && !matches!(bytes, b"NaN" | b"Infinity" | b"__proto__")
        }
        None => false,
    }
}

/// The Node `Buffer` that `target` is, and its bag (null when it has no own
/// property). `None` for every other value, for a name that needs the complete
/// path, and for a Buffer whose `[[Prototype]]` was set.
unsafe fn default_buffer(target: f64, key: f64) -> Option<(usize, *mut ObjectHeader)> {
    let target = crate::JSValue::from_bits(target.to_bits());
    if !target.is_pointer() {
        return None;
    }
    let addr = target.as_pointer::<u8>() as usize;
    let brand = super::header::byte_cell_type(addr)? & !crate::codegen_abi::BYTES_TYPE_VIEW;
    if brand != crate::gc::GC_TYPE_BUFFER
        || crate::string::with_string_bytes(key, is_plain_name) != Some(true)
    {
        return None;
    }
    let bag = store::bag(addr);
    if !bag.is_null() && store::bag_holds(bag, store::PROTOTYPE_KEY) {
        return None;
    }
    Some((addr, bag))
}

/// `Buffer.prototype`, once it is built.
fn buffer_prototype() -> Option<crate::JSValue> {
    let value = crate::object::native_module::cached_buffer_intrinsic_prototype_value()?;
    let value = crate::JSValue::from_bits(value.to_bits());
    value.is_pointer().then_some(value)
}

/// `target[key]` for the string `key`. `None` means the complete `[[Get]]`,
/// never "absent".
///
/// # Safety
/// `target` and `key` are live values.
pub(crate) unsafe fn try_get(target: f64, key: f64) -> Option<f64> {
    let (_, bag) = default_buffer(target, key)?;
    if !bag.is_null() {
        // A getter must take the Buffer as `this`, not its bag.
        if let Some(value) = crate::object::overflow::own_data_value(bag, key.to_bits()) {
            return Some(f64::from_bits(value));
        }
        if crate::object::overflow::own_has_key(bag, key.to_bits()) != Some(false) {
            return None;
        }
    }
    match lookup::find(
        buffer_prototype()?.as_pointer(),
        Key::of_value(key.to_bits())?,
    ) {
        Own::Value(value) => Some(f64::from_bits(value)),
        _ => None,
    }
}

/// `target[key] = value` for the string `key`: an own plain value is
/// overwritten, and a name that the Buffer lacks and nothing on its prototype
/// chain intercepts is added, and `Ok` is the value. `Err`, with nothing
/// observable changed, means the complete `[[Set]]` of the operands it holds.
/// The key's atom may be minted here, so the caller's own copies of the
/// operands are stale in either case.
///
/// # Safety
/// `target`, `key` and `value` are live values.
pub(crate) unsafe fn try_put(target: f64, key: f64, value: f64) -> Result<f64, (f64, f64, f64)> {
    use crate::gc::{OBJ_FLAG_FROZEN, OBJ_FLAG_NO_EXTEND, OBJ_FLAG_SEALED};
    let Some((addr, bag)) = default_buffer(target, key) else {
        return Err((target, key, value));
    };
    if (*store::header(addr))._reserved & (OBJ_FLAG_FROZEN | OBJ_FLAG_NO_EXTEND | OBJ_FLAG_SEALED)
        != 0
        // The bag of a view names its owner, and that key keeps it a layout.
        || store::is_view(addr)
    {
        return Err((target, key, value));
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let value = scope.root_nanbox_f64(value);
    let operands = || {
        (
            target.get_nanbox_f64(),
            key.get_nanbox_f64(),
            value.get_nanbox_f64(),
        )
    };
    let atom = scope.root_nanbox_u64(crate::string::property_atom_from_value(
        key.get_nanbox_u64(),
    ));
    #[cfg(test)]
    tests::after_the_mint();
    let name = crate::value::js_get_string_pointer_unified(atom.get_nanbox_f64())
        as *const crate::StringHeader;
    if !bag.is_null() {
        // A byte cell does not move, but the mint above may have collected.
        let bag = store::bag(addr);
        if let Some(entry) = crate::object::overflow::own_plain_value_entry(bag, name) {
            crate::object::overflow::store_own_value_entry(bag, entry, value.get_nanbox_f64());
            return Ok(value.get_nanbox_f64());
        }
        if crate::object::overflow::own_has_key(bag, atom.get_nanbox_u64()) != Some(false) {
            return Err(operands());
        }
    }
    let Some(proto) = buffer_prototype() else {
        return Err(operands());
    };
    if !crate::object::layout_probe::function_link_admits_add(proto.bits(), name) {
        return Err(operands());
    }
    let bag = store::bag_ensure((target.get_nanbox_u64() & crate::value::POINTER_MASK) as usize);
    if crate::object::shape_store::append_absent_key(
        bag,
        atom.get_nanbox_f64(),
        value.get_nanbox_f64(),
    ) {
        Ok(value.get_nanbox_f64())
    } else {
        Err(operands())
    }
}

#[cfg(test)]
#[path = "named_key_tests.rs"]
mod tests;
