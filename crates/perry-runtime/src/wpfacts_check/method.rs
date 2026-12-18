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
//! `null`), it has no own property `k`, and its prototype chain resolves `k`
//! to a data property holding a function object of exactly `F`'s body.

use super::{describe, report::Witness, CHECKS, POINTER_MASK, POINTER_TAG, SHORT_STRING_TAG};
use super::{STRING_TAG, TAG_MASK};
use crate::object::native_call_method::class_holder::{chain_method, ChainMethod, MethodKey};
use crate::object::ObjectHeader;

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
    let bits = recv.to_bits();
    let addr = (bits & POINTER_MASK) as usize;
    let object = bits & TAG_MASK == POINTER_TAG
        && crate::value::addr_class::is_above_handle_band(addr)
        && crate::value::addr_class::try_read_gc_header(addr)
            .is_some_and(|h| h.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0);
    if !object {
        return Some("the receiver is not an object");
    }
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let name: &[u8] = match key.to_bits() & TAG_MASK {
        STRING_TAG => {
            let ptr = (key.to_bits() & POINTER_MASK) as *const crate::StringHeader;
            std::slice::from_raw_parts(crate::string::string_data(ptr), (*ptr).byte_len as usize)
        }
        SHORT_STRING_TAG => {
            let n = crate::JSValue::from_bits(key.to_bits()).short_string_to_buf(&mut scratch);
            &scratch[..n]
        }
        _ => return Some("the site's key is not a string"),
    };
    let _no_move = crate::gc::GcSuppressScope::new();
    let canonical = crate::string::canonical_key(name);
    if crate::object::obj_value_has_own_key(recv, crate::value::js_nanbox_string(canonical as i64))
    {
        return Some("the receiver has an own property of the key");
    }
    let proto = crate::object::js_object_get_prototype_of(recv).to_bits();
    let start = (proto & TAG_MASK == POINTER_TAG)
        .then(|| (proto & POINTER_MASK) as *const ObjectHeader)
        .filter(|p| !p.is_null());
    let Some(start) = start else {
        return Some("the receiver has no prototype");
    };
    match chain_method(start, &MethodKey::bytes(name)) {
        ChainMethod::Data { value, .. } => {
            let f = (value & POINTER_MASK) as usize;
            let live = if value & TAG_MASK == POINTER_TAG
                && crate::value::addr_class::is_above_handle_band(f)
                && crate::closure::is_closure_ptr(f)
            {
                (*(f as *const crate::closure::ClosureHeader)).info as u64
            } else {
                0
            };
            (live != info).then_some("the key's value on the prototype chain is another function")
        }
        ChainMethod::Get {
            accessor: Some(_), ..
        } => Some("the key resolves to an accessor"),
        ChainMethod::Get { accessor: None, .. } => {
            Some("the prototype chain does not resolve the key by shape")
        }
        ChainMethod::Absent => Some("no object on the prototype chain has the key"),
    }
}
