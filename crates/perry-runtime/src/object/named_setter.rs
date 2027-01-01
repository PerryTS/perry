//! Objects whose string-keyed stores run a host setter: `process.env` and the
//! two `Storage` areas.
//!
//! Their own data properties only mirror the host's record. A store that
//! writes the mirror slot leaves the host with the old value, so every direct
//! store path asks here first and leaves such a receiver to the by-name
//! `[[Set]]` (`js_object_set_field_by_name`), which calls the host.
//!
//! All of them carry `OBJECT_META_FLAG_EXOTIC_READ_RECEIVER`. The other
//! objects with that flag (String wrappers, native payload instances, deferred
//! namespaces) are exotic for reads only: their named own properties are
//! ordinary data.

use super::{OBJECT_META_FLAG_EXOTIC_READ_RECEIVER, ObjectHeader, ObjectMeta};
use crate::object::object_ops::{
    DESC_CONFIGURABLE, DESC_ENUMERABLE, DESC_GET, DESC_SET, DESC_VALUE, DESC_WRITABLE, DescView,
};

/// Does a store on `obj` run a host setter? `meta` is its metadata record.
/// `false` while the host itself writes the mirror. GC leaf.
///
/// # Safety
/// `obj` is a live object and `meta` its record, or null.
#[inline(always)]
pub(crate) unsafe fn takes_store(obj: *const ObjectHeader, meta: *const ObjectMeta) -> bool {
    !meta.is_null()
        && (*meta).flags & OBJECT_META_FLAG_EXOTIC_READ_RECEIVER != 0
        && flagged_takes_store(obj as usize)
}

/// [`takes_store`] for a live ordinary object whose record is not at hand.
///
/// # Safety
/// `obj` is a live object with a metadata word.
#[inline(always)]
pub(crate) unsafe fn object_takes_store(obj: *const ObjectHeader) -> bool {
    // A1_UNPROVEN: object parameter, as in the store helpers that ask.
    takes_store(
        obj,
        crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut ObjectHeader)),
    )
}

#[cold]
#[inline(never)]
fn flagged_takes_store(addr: usize) -> bool {
    crate::process::process_env_takes_store(addr) || crate::web_storage::storage_takes_store(addr)
}

/// `[[Set]]` of string key `key` on `target` when it runs a host setter.
/// `false`, having changed nothing, for every other target. The setter
/// converts `value`, which can run program code and collect.
///
/// # Safety
/// `target` is any value; `key` a heap string.
pub(crate) unsafe fn try_set(target: f64, key: f64, value: f64) -> bool {
    let bits = target.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return false;
    }
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::object::proto_validity::object_is_exotic_read_receiver(addr)
        || !flagged_takes_store(addr)
    {
        return false;
    }
    super::js_object_set_field_by_name(
        addr as *mut ObjectHeader,
        crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader,
        value,
    );
    true
}

/// `[[DefineOwnProperty]]` of a string key on a receiver with a host setter:
/// the host keeps a value and no attributes. `None` for every other receiver
/// or key.
///
/// `process.env` accepts a complete default data definition only, and throws
/// for any other. A `Storage` area stores the value that the definition has
/// and ignores the rest, as Node does.
///
/// # Safety
/// The handles hold live values; `key` a property key.
pub(crate) unsafe fn try_define(
    receiver: &crate::gc::RuntimeHandle<'_>,
    key: &crate::gc::RuntimeHandle<'_>,
    descriptor: &DescView<'_>,
) -> Option<bool> {
    let target = receiver.get_nanbox_f64();
    if target.to_bits() & crate::value::TAG_MASK != crate::value::POINTER_TAG
        || !crate::object::proto_validity::object_is_exotic_read_receiver(
            (target.to_bits() & crate::value::POINTER_MASK) as usize,
        )
        || !flagged_takes_store((target.to_bits() & crate::value::POINTER_MASK) as usize)
    {
        return None;
    }
    let is_env = crate::process::is_process_env_object(target);
    let is_symbol = crate::symbol::js_is_symbol(key.get_nanbox_f64()) != 0;
    if is_symbol && !is_env {
        return None;
    }
    if is_env {
        if descriptor.has(DESC_GET) || descriptor.has(DESC_SET) {
            refuse_env_definition(
                "'process.env' does not accept an accessor(getter/setter) descriptor",
            );
        }
        let yes = |field: usize| {
            descriptor.has(field)
                && crate::value::js_is_truthy(f64::from_bits(descriptor.read(field).bits())) != 0
        };
        if !(descriptor.has(DESC_VALUE)
            && yes(DESC_WRITABLE)
            && yes(DESC_ENUMERABLE)
            && yes(DESC_CONFIGURABLE))
        {
            refuse_env_definition(
                "'process.env' only accepts a configurable, writable, and enumerable data descriptor",
            );
        }
    } else if !descriptor.has(DESC_VALUE) {
        return Some(true);
    }
    if is_symbol {
        crate::process::refuse_env_symbol();
    }
    // The header is read after the key's own conversion, which can collect.
    let name = crate::builtins::js_string_coerce(key.get_nanbox_f64());
    let object = (receiver.get_nanbox_u64() & crate::value::POINTER_MASK) as *mut ObjectHeader;
    super::js_object_set_field_by_name(
        object,
        name,
        f64::from_bits(descriptor.read(DESC_VALUE).bits()),
    );
    Some(true)
}

#[cold]
fn refuse_env_definition(message: &str) -> ! {
    crate::validators::received::throw_type_error_with_code(
        message,
        "ERR_INVALID_OBJECT_DEFINE_PROPERTY",
    )
}

#[cfg(test)]
#[path = "named_setter_tests.rs"]
mod tests;
