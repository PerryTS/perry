//! The head of an Array that a growing append replaced, back into the property
//! the program read the Array from.
//!
//! The append leaves a forwarding stub at the old head, and every read through
//! the stub reaches the Array; the store only spares the later reads that
//! step. It is therefore no `[[Set]]` of the program: nothing here runs program
//! code or throws, a property that by now holds anything else keeps it, and a
//! holder that is no ordinary object keeps the stub.

use super::field_get_set::{private_field_of, private_namespace_bytes};
use super::ObjectHeader;
use crate::value::{JSValue, POINTER_MASK};

/// The object `holder` names: a live ordinary cell, else `None` (a primitive,
/// a Proxy, a function, an Array, a class object).
fn ordinary_holder(holder: f64) -> Option<*mut ObjectHeader> {
    let bits = holder.to_bits();
    let header = crate::value::addr_class::pointer_value_header(bits)?;
    let object = (bits & POINTER_MASK) as *mut ObjectHeader;
    let ordinary = crate::gc_type_is_object!(header.obj_type)
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        && !super::class_registry::is_class_object_ptr(object.cast());
    ordinary.then_some(object)
}

/// The value of `holder`'s own data property (or private field) named by the
/// string `key`; `undefined` for everything a `[[Get]]` would have to look for
/// elsewhere or ask program code for.
#[unsafe(no_mangle)]
pub extern "C" fn js_own_data_or_undefined(holder: f64, key: f64) -> f64 {
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let key = JSValue::from_bits(key.to_bits());
    let Some(object) = ordinary_holder(holder).filter(|_| key.is_string()) else {
        return undefined;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    if let Some(field) = private_field_of(&scope, holder, key.as_string_ptr()) {
        return field.get().unwrap_or(undefined);
    }
    unsafe { super::own_data_field_by_name(object, key.as_string_ptr()) }
        .map_or(undefined, |value| f64::from_bits(value.bits()))
}

/// Does the property value `held` name the Array whose head is now `head`,
/// through a stub?
fn forwards_to(held: f64, head: f64) -> bool {
    let (held, head) = (held.to_bits(), head.to_bits());
    let Some(header) = crate::value::addr_class::pointer_value_header(held) else {
        return false;
    };
    if held == head || header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0 {
        return false;
    }
    let head = (head & POINTER_MASK) as usize;
    // One growth leaves one edge; several leave a chain.
    let next = unsafe { crate::gc::forwarding_address(header) } as usize;
    next == head || crate::value::resolve_forwarding(next) == head
}

/// Store `head`, the Array head an append returned, into `holder`'s own data
/// property (or private field) named by the interned string `key`, if that
/// still holds a head of the same Array.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_field_head_store(holder: f64, key: f64, head: f64) {
    let name = JSValue::from_bits(key.to_bits());
    let Some(object) = ordinary_holder(holder).filter(|_| name.is_string()) else {
        return;
    };
    let name = name.as_string_ptr();
    unsafe {
        let bytes =
            std::slice::from_raw_parts(crate::string::string_data(name), (*name).byte_len as usize);
        if private_namespace_bytes(bytes) {
            store_private(holder, name, head);
            return;
        }
        // A property the program may not assign keeps the stub.
        let flags = (*(object as *const u8)
            .sub(crate::gc::GC_HEADER_SIZE)
            .cast::<crate::gc::GcHeader>())
        ._reserved;
        if flags & crate::gc::OBJ_FLAG_FROZEN != 0 {
            return;
        }
        let described = flags & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS != 0;
        // A class instance's declared field: its layout names the slot, read
        // and stored with nothing between that could change either.
        if !described {
            if let Some(slot) = super::layout_desc::family_overwrite_slot(object, bytes) {
                let held = super::js_object_get_field(object, slot);
                if forwards_to(f64::from_bits(held.bits()), head) {
                    super::store_object_field_slot(object, slot as usize, head.to_bits());
                }
                return;
            }
        }
        let held = super::own_data_field_by_name(object, name);
        if held.is_some_and(|held| forwards_to(f64::from_bits(held.bits()), head))
            && (!described || super::own_descriptors_skip_key(object as usize, key))
        {
            super::js_object_set_field_by_name(object, name, head);
        }
    }
}

/// [`js_array_field_head_store`] of a private field.
#[inline(never)]
fn store_private(holder: f64, name: *const crate::StringHeader, head: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let head = scope.root_nanbox_f64(head);
    let Some(field) = private_field_of(&scope, holder, name) else {
        return;
    };
    // Locating the field may have collected. From here to the store
    // nothing does: `held` is compared as it was read.
    if field
        .get()
        .is_some_and(|held| forwards_to(held, head.get_nanbox_f64()))
    {
        field.set(head.get_nanbox_f64());
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_OWN_DATA: extern "C" fn(f64, f64) -> f64 = js_own_data_or_undefined;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_HEAD_STORE: extern "C" fn(f64, f64, f64) = js_array_field_head_store;
