//! VFRECV1: the witness of a proven direct method call.
//!
//! The whole-program facts prove a named method call `o.k(args)` runs one
//! class method body (`ElisionFacts::method_calls`, wpfacts
//! `MethodCallCertificate`): every receiver is an object whose [[Get]] of
//! `k` is the holder's method `F` (with `nullable`, also `undefined` /
//! `null`, which the site tests first). Codegen then calls `F`'s entry with
//! the receiver as `this`, with no member read (perry-codegen
//! `try_lower_proven_method_call`). A facts-verification build calls
//! [`perry_verify_facts_method`] there, after the receiver and before the
//! arguments, and it re-derives the claim on the live receiver with no user
//! code: the receiver is an object (never a primitive, `undefined` or
//! `null`) and its [[Get]] of `k`, by shape, is a data property holding a
//! function object of exactly `F`'s body: on its prototype chain when it has
//! no own property `k`, else its own (the holder itself as the receiver,
//! `C.prototype.m()`).
//!
//! VFSUITE1: a named read or store the facts prove calls one class accessor
//! (`ElisionFacts::accessors`) is the getter's or setter's direct call with
//! the receiver as `this` (perry-codegen `try_lower_proven_getter`,
//! `try_lower_proven_setter`). [`perry_verify_facts_accessor`] re-derives
//! that claim on the live receiver: an object, no own property of the key,
//! and the prototype chain gives an accessor whose getter (setter) is
//! exactly the proven compiled body.

use super::{CHECKS, POINTER_MASK, POINTER_TAG, SHORT_STRING_TAG, describe, report::Witness};
use super::{STRING_TAG, TAG_MASK};
use crate::object::ObjectHeader;
use crate::object::native_call_method::class_holder::{ChainMethod, MethodKey, chain_method};

/// One proven direct method call: `recv` the receiver, `key` the method
/// name (a string value), `info` the `JsFunctionInfo` of the function object
/// the facts say `recv.key` is (`<method>__eclo`). Returns 0; a claim that
/// does not hold writes the false-proof record and exits.
#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_method(
    recv: f64,
    key: f64,
    info: i64,
    site: i64,
    site_len: i64,
) -> i32 {
    CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let Some(why) = (unsafe { method_miss(recv, key, info as u64) }) else {
        return 0;
    };
    // The site metadata carries the predicate (`site_arg`).
    Witness::raw(site, site_len)
        .receiver(recv.to_bits())
        .fail_static(format!("{why}: {}", describe(recv.to_bits())))
}

/// What of the claim does not hold for `recv`, if anything.
///
/// # Safety
/// `recv` is any value, `key` a live string value.
unsafe fn method_miss(recv: f64, key: f64, info: u64) -> Option<&'static str> {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let (name, own) = match receiver_key(recv, key, &mut scratch) {
        Ok(found) => found,
        Err(why) => return Some(why),
    };
    let _no_move = crate::gc::GcSuppressScope::new();
    // The claim is the receiver's [[Get]] of the key. A receiver that owns
    // the key is where that starts (the holder of the method called on
    // itself, `C.prototype.m()`): its own data property must hold the body.
    if own {
        let addr = (recv.to_bits() & POINTER_MASK) as usize;
        let ordinary = crate::value::addr_class::try_read_gc_header(addr)
            .is_some_and(|h| crate::gc_type_is_object!(h.obj_type));
        if !ordinary {
            return Some("the receiver has an own property of the key");
        }
        return match chain_method(addr as *const ObjectHeader, &MethodKey::bytes(name)) {
            ChainMethod::Data { value, .. } if closure_info_of(value) == info => None,
            _ => Some("the receiver has an own property of the key"),
        };
    }
    let proto = crate::object::js_object_get_prototype_of(recv).to_bits();
    let start = (proto & TAG_MASK == POINTER_TAG)
        .then(|| (proto & POINTER_MASK) as *const ObjectHeader)
        .filter(|p| !p.is_null());
    let Some(start) = start else {
        return Some("the receiver has no prototype");
    };
    match chain_method(start, &MethodKey::bytes(name)) {
        ChainMethod::Data { value, .. } => (closure_info_of(value) != info)
            .then_some("the key's value on the prototype chain is another function"),
        ChainMethod::Get {
            accessor: Some(_), ..
        } => Some("the key resolves to an accessor"),
        ChainMethod::Get { accessor: None, .. } => {
            Some("the prototype chain does not resolve the key by shape")
        }
        ChainMethod::Absent => Some("no object on the prototype chain has the key"),
    }
}

/// The info word of the function object `value` names, or 0 for a value that
/// is not one.
///
/// # Safety
/// `value` is a live value's bits.
unsafe fn closure_info_of(value: u64) -> u64 {
    let f = (value & POINTER_MASK) as usize;
    if value & TAG_MASK == POINTER_TAG
        && crate::value::addr_class::is_above_handle_band(f)
        && crate::closure::is_closure_ptr(f)
    {
        (*(f as *const crate::closure::ClosureHeader)).info as u64
    } else {
        0
    }
}

/// The first two parts of the accessor claim: `recv` is an object and has no
/// own property `key` (a string value). The key's bytes, or what does not
/// hold.
///
/// # Safety
/// `recv` is any value, `key` a live string value.
unsafe fn receiver_without_own_key<'a>(
    recv: f64,
    key: f64,
    scratch: &'a mut [u8; crate::value::SHORT_STRING_MAX_LEN],
) -> Result<&'a [u8], &'static str> {
    match receiver_key(recv, key, scratch)? {
        (_, true) => Err("the receiver has an own property of the key"),
        (name, false) => Ok(name),
    }
}

/// `recv` is an object: the bytes of `key` (a string value) and whether the
/// receiver has an own property of it, or what does not hold.
///
/// # Safety
/// `recv` is any value, `key` a live string value.
unsafe fn receiver_key<'a>(
    recv: f64,
    key: f64,
    scratch: &'a mut [u8; crate::value::SHORT_STRING_MAX_LEN],
) -> Result<(&'a [u8], bool), &'static str> {
    let bits = recv.to_bits();
    let addr = (bits & POINTER_MASK) as usize;
    let object = bits & TAG_MASK == POINTER_TAG
        && crate::value::addr_class::is_above_handle_band(addr)
        && crate::value::addr_class::try_read_gc_header(addr)
            .is_some_and(|h| h.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0);
    if !object {
        return Err("the receiver is not an object");
    }
    let key = crate::value::flat_string_bits(key.to_bits());
    let name: &[u8] = match key & TAG_MASK {
        STRING_TAG => {
            let ptr = (key & POINTER_MASK) as *const crate::StringHeader;
            std::slice::from_raw_parts(crate::string::string_data(ptr), (*ptr).byte_len as usize)
        }
        SHORT_STRING_TAG => {
            let n = crate::JSValue::from_bits(key).short_string_to_buf(scratch);
            &scratch[..n]
        }
        _ => return Err("the site's key is not a string"),
    };
    let _no_move = crate::gc::GcSuppressScope::new();
    let canonical = crate::string::canonical_key(name);
    let own = crate::object::obj_value_has_own_key(
        recv,
        crate::value::js_nanbox_string(canonical as i64),
    );
    Ok((name, own))
}

/// One proven direct accessor call (VFSUITE1): `recv` the receiver, `key`
/// the property name (a string value), `entry` the address of the compiled
/// getter (`setter` 0) or setter (`setter` 1) body the site calls. Returns
/// 0; a claim that does not hold writes the false-proof record and exits.
#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_accessor(
    recv: f64,
    key: f64,
    entry: i64,
    setter: i32,
    site: i64,
    site_len: i64,
) -> i32 {
    CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let Some(why) = (unsafe { accessor_miss(recv, key, entry as usize, setter != 0) }) else {
        return 0;
    };
    // The site metadata carries the predicate (`site_arg`).
    Witness::raw(site, site_len)
        .receiver(recv.to_bits())
        .fail_static(format!("{why}: {}", describe(recv.to_bits())))
}

/// What of the accessor claim does not hold for `recv`, if anything. The
/// accessor is the one the runtime's own [[Get]] / [[Set]] of a class
/// instance meets (`instance_proto_accessor_bytes`), and the body it runs
/// is the one `invoke_instance_getter` / `invoke_instance_setter` call: the
/// compiled entry if the pair has one, else its function object's, which
/// is a class accessor's only through the class accessor trampoline.
///
/// # Safety
/// `recv` is any value, `key` a live string value.
unsafe fn accessor_miss(recv: f64, key: f64, entry: usize, setter: bool) -> Option<&'static str> {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let name = match receiver_without_own_key(recv, key, &mut scratch) {
        Ok(name) => name,
        Err(why) => return Some(why),
    };
    let obj = (recv.to_bits() & POINTER_MASK) as *const ObjectHeader;
    let Some((_, acc)) = crate::object::instance_proto_accessor_bytes(obj, name) else {
        return Some("the prototype chain gives no accessor of the key");
    };
    let (raw, value) = if setter {
        (acc.raw_set, acc.set)
    } else {
        (acc.raw_get, acc.get)
    };
    let body = if raw != 0 {
        raw
    } else if value != 0 && crate::closure::is_closure_bits(value) {
        let closure = (value & POINTER_MASK) as *const crate::closure::ClosureHeader;
        crate::object::class_accessor_source_func_ptr(closure).unwrap_or(0)
    } else {
        0
    };
    match (body, setter) {
        (0, false) if value == 0 => Some("the accessor has no getter"),
        (0, true) if value == 0 => Some("the accessor has no setter"),
        (b, false) if b != entry => Some("the accessor's getter is another function"),
        (b, true) if b != entry => Some("the accessor's setter is another function"),
        _ => None,
    }
}
