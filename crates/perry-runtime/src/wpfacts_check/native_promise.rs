//! VFPROM1: the settlement of a native `promise<T>` result (manifest ABI 0.6)
//! checked against the payload kind it declares.
//!
//! The facts take a handed library's `promise<T>` to be fulfilled with a
//! value of kind `T` (`perry-wpfacts` `native_abi.rs`). The call's own check
//! (`perry-codegen` `verify_facts/native.rs`) proves the Promise brand at the
//! return; this file proves the payload where it is born: in the settlement
//! itself, before any reaction of the program is queued, not in an added
//! `.then`. A promise already settled at the return is checked there.
//!
//! A pending promise carries the declared kind in its own `vf_payload` byte,
//! so `js_promise_resolve` / `js_promise_reject` look at nothing else for any
//! other promise. The site that reports a mismatch is kept by address: a
//! check is attached only to a promise native code minted
//! (`perry_ffi_promise_new` / the token API, the only promise entries a
//! handed library may import), which lives in non-moving space and holds its
//! cross-thread pin until it settles. A rejection is a native-born value and
//! is not checked, unless the descriptor says `rejects: "error"`.
//!
//! That rejection is checked in every build
//! ([`js_native_abi_promise_rejects_error`]): a reason that is not the
//! declared `Error` never reaches the program, which gets a `TypeError` made
//! here instead. Under verify-facts the same reason stops the program.
use super::*;
use crate::JSValue;
use crate::gc::RuntimeHandleScope;
use crate::object::descriptors::OwnProperty;
use crate::promise::{Promise, PromiseState};
use crate::value::{TAG_FALSE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED};
use std::collections::HashMap;
use std::sync::Mutex;

/// The payload kinds, as `verify_facts/native.rs` numbers them.
const NUMBER: u8 = 1;
const STRING: u8 = 2;
const BOOLEAN: u8 = 3;
const UNDEFINED: u8 = 4;
const JSON: u8 = 5;
/// Beside the payload kind (0: not described): `rejects: "error"`.
const REJECTS_ERROR: u8 = 16;
/// In `vf_payload` only, every build: `rejects: "error"`, enforced.
const REJECTS_ENFORCED: u8 = 32;

const PREDICATE: &str = "native promise payload";

/// A JSON text is a finite tree; deeper than this is a cycle or no parse result.
const MAX_DEPTH: u32 = 4096;

#[derive(Clone, Copy)]
struct Watch {
    kind: u8,
    site: i64,
    len: i64,
}

/// The pending checked promises, by address (see the module note).
static WATCHED: Mutex<Option<HashMap<usize, Watch>>> = Mutex::new(None);

fn release_watched_promises_in_freed_ranges(freed: &crate::arena::thread_exit::FreedRanges) {
    if let Some(pending) = WATCHED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_mut()
    {
        pending.retain(|address, _| !freed.contains(*address));
    }
}

/// The functions whose pending promises carry [`REJECTS_ENFORCED`], by the
/// promise's address, for the `TypeError`'s text alone.
static ENFORCED: Mutex<Option<HashMap<usize, (usize, usize)>>> = Mutex::new(None);

fn release_enforced_promises_in_freed_ranges(freed: &crate::arena::thread_exit::FreedRanges) {
    if let Some(pending) = ENFORCED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_mut()
    {
        pending.retain(|address, _| !freed.contains(*address));
    }
}

type Settle = unsafe fn(*mut Promise, f64, bool) -> f64;

/// [`settles`], stored by the first check that marks a promise. The settlement
/// paths reach the check only through this word, so a program built without
/// verify-facts links none of it.
static SETTLE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// [`enforces`], stored the same way by the first declared rejection.
static ENFORCE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn kind_name(kind: u8) -> &'static str {
    match kind & !REJECTS_ERROR {
        NUMBER => "promise<number>",
        STRING => "promise<string>",
        BOOLEAN => "promise<boolean>",
        UNDEFINED => "promise<void>",
        JSON => "promise<json>",
        _ => "promise<?>",
    }
}

/// The checked return of a native call declared `promise<T>`: `value` is the
/// branded promise, `kind` the payload kind.
#[unsafe(no_mangle)]
pub extern "C" fn perry_verify_facts_native_promise(value: f64, kind: i32, site: i64, len: i64) {
    CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let witness = Witness::raw(site, len);
    let kind = kind as u8;
    let bits = value.to_bits();
    if crate::promise::js_value_is_promise(value) == 0 {
        witness.fail(
            PREDICATE,
            format!("{}: no promise: {}", kind_name(kind), describe(bits)),
        );
    }
    let promise = (bits & POINTER_MASK) as *mut Promise;
    unsafe {
        match (*promise).state {
            PromiseState::Fulfilled => {
                check(witness, kind, (*promise).value);
            }
            PromiseState::Rejected => {
                check_rejection(witness, kind, (*promise).reason);
            }
            PromiseState::Pending => {
                if (*promise).native_pinned == 0 {
                    witness.fail(
                        PREDICATE,
                        format!(
                            "{}: a pending promise native code did not mint, {}",
                            kind_name(kind),
                            describe(bits)
                        ),
                    );
                }
                SETTLE.store(
                    settles as Settle as usize,
                    std::sync::atomic::Ordering::Relaxed,
                );
                (*promise).vf_payload = kind | ((*promise).vf_payload & REJECTS_ENFORCED);
                static REGISTER: std::sync::Once = std::sync::Once::new();
                REGISTER.call_once(|| {
                    crate::arena::thread_exit::register_thread_exit_range_hook(
                        release_watched_promises_in_freed_ranges,
                    );
                });
                WATCHED
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .get_or_insert_with(HashMap::new)
                    .insert(promise as usize, Watch { kind, site, len });
            }
        }
    }
}

/// `js_promise_resolve` / `js_promise_reject` of a promise whose `vf_payload`
/// is set, before its state changes. Returns `value`, re-read after the
/// collection a JSON walk can run.
///
/// # Safety
/// `promise` is a live pending Promise.
#[cold]
#[inline(never)]
pub(crate) unsafe fn native_promise_settles(
    promise: *mut Promise,
    value: f64,
    fulfilled: bool,
) -> f64 {
    let payload = std::mem::take(&mut (*promise).vf_payload);
    let run = |slot: &std::sync::atomic::AtomicUsize, value: f64| match slot
        .load(std::sync::atomic::Ordering::Relaxed)
    {
        0 => value,
        f => std::mem::transmute::<usize, Settle>(f)(promise, value, fulfilled),
    };
    let value = match payload & !REJECTS_ENFORCED {
        0 => value,
        _ => run(&SETTLE, value),
    };
    match payload & REJECTS_ENFORCED {
        0 => value,
        _ => run(&ENFORCE, value),
    }
}

/// The return of a native call declared `rejects: "error"`, in every build:
/// the program sees no other rejection of `value` than the declared `Error`.
/// `name`, `len`: the native function, a constant of the program image.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_promise_rejects_error(value: f64, name: *const u8, len: i64) {
    if crate::promise::js_value_is_promise(value) == 0 {
        return;
    }
    let promise = (value.to_bits() & POINTER_MASK) as *mut Promise;
    let name = (name as usize, len as usize);
    unsafe {
        match (*promise).state {
            PromiseState::Fulfilled => {}
            PromiseState::Rejected => {
                let reason = declared_rejection(name, (*promise).reason);
                crate::promise::then::replace_reason(promise, reason);
            }
            PromiseState::Pending => {
                ENFORCE.store(
                    enforces as Settle as usize,
                    std::sync::atomic::Ordering::Relaxed,
                );
                (*promise).vf_payload |= REJECTS_ENFORCED;
                static REGISTER: std::sync::Once = std::sync::Once::new();
                REGISTER.call_once(|| {
                    crate::arena::thread_exit::register_thread_exit_range_hook(
                        release_enforced_promises_in_freed_ranges,
                    );
                });
                ENFORCED
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .get_or_insert_with(HashMap::new)
                    .insert(promise as usize, name);
            }
        }
    }
}

/// The settlement half of [`js_native_abi_promise_rejects_error`].
unsafe fn enforces(promise: *mut Promise, value: f64, fulfilled: bool) -> f64 {
    let name = ENFORCED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_mut()
        .and_then(|enforced| enforced.remove(&(promise as usize)))
        .unwrap_or((0, 0));
    if fulfilled {
        value
    } else {
        declared_rejection(name, value)
    }
}

/// `reason` when it is the `Error` the manifest declares, else a `TypeError`
/// naming the function and the declaration.
unsafe fn declared_rejection(name: (usize, usize), reason: f64) -> f64 {
    // Neither the reason nor the caller's promise moves while this reads them.
    let _no_move = crate::gc::GcSuppressScope::new();
    let Err(why) = plain_error(reason) else {
        return reason;
    };
    let function = match name {
        (0, _) => "a native library function".into(),
        (at, len) => String::from_utf8_lossy(std::slice::from_raw_parts(at as *const u8, len)),
    };
    let text = format!(
        "{function} rejected its promise with a value its manifest does not declare (\"rejects\": \"error\"): {why}"
    );
    let message = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    crate::value::js_nanbox_pointer(crate::error::js_typeerror_new(message) as i64)
}

/// The settlement half of [`perry_verify_facts_native_promise`].
unsafe fn settles(promise: *mut Promise, value: f64, fulfilled: bool) -> f64 {
    let watch = WATCHED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_mut()
        .and_then(|watched| watched.remove(&(promise as usize)));
    match watch {
        Some(watch) => {
            let witness = Witness::raw(watch.site, watch.len);
            if fulfilled {
                check(witness, watch.kind, value)
            } else {
                check_rejection(witness, watch.kind, value)
            }
        }
        None => value,
    }
}

/// `value` is of `kind`, or the witness stops the program. Returns `value`.
fn check(witness: Witness<true>, kind: u8, value: f64) -> f64 {
    let bits = value.to_bits();
    let ok = match kind & !REJECTS_ERROR {
        0 => true,
        NUMBER => JSValue::from_bits(bits).is_number(),
        STRING => matches!(bits & TAG_MASK, STRING_TAG | SHORT_STRING_TAG),
        BOOLEAN => bits == TAG_TRUE || bits == TAG_FALSE,
        UNDEFINED => bits == TAG_UNDEFINED,
        JSON => {
            let scope = RuntimeHandleScope::new();
            let root = scope.root_nanbox_f64(value);
            if let Err(why) = unsafe { json(value, 0) } {
                witness.fail(PREDICATE, format!("{}: {why}", kind_name(kind)));
            }
            return root.get_nanbox_f64();
        }
        _ => false,
    };
    if !ok {
        witness.fail(
            PREDICATE,
            format!("{}: fulfilled with {}", kind_name(kind), describe(bits)),
        );
    }
    value
}

/// `value`, the rejection of a promise declared `rejects: "error"`, is an
/// `Error` made from a message: [[Prototype]] %Error.prototype%, own keys
/// `message` and `stack` only. Returns `value`.
fn check_rejection(witness: Witness<true>, kind: u8, value: f64) -> f64 {
    if kind & REJECTS_ERROR == 0 {
        return value;
    }
    let scope = RuntimeHandleScope::new();
    let root = scope.root_nanbox_f64(value);
    if let Err(why) = unsafe { plain_error(value) } {
        witness.fail(PREDICATE, format!("rejects \"error\": {why}"));
    }
    root.get_nanbox_f64()
}

unsafe fn plain_error(value: f64) -> Result<(), String> {
    if !crate::error::is_error_instance(value) {
        return Err(format!("no Error: {}", describe(value.to_bits())));
    }
    let scope = RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(value);
    let expected = crate::object::builtin_prototype_value("Error");
    let proto = crate::object::js_object_get_prototype_of(error.get_nanbox_f64());
    if proto.to_bits() != expected.to_bits() {
        return Err(format!(
            "[[Prototype]] is not Error.prototype: {}",
            describe(error.get_nanbox_f64().to_bits())
        ));
    }
    let names = scope.root_nanbox_f64(crate::object::js_object_get_own_property_names(
        error.get_nanbox_f64(),
    ));
    let list =
        || crate::value::js_nanbox_get_pointer(names.get_nanbox_f64()) as *const crate::ArrayHeader;
    for i in 0..crate::array::js_array_length(list()) {
        let key = crate::array::js_array_get_f64(list(), i);
        let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let name = crate::string::js_string_key_bytes(JSValue::from_bits(key.to_bits()), &mut buf)
            .map(<[u8]>::to_vec)
            .unwrap_or_default();
        if name != b"message" && name != b"stack" {
            let shown = String::from_utf8_lossy(&name);
            return Err(format!("own property \"{shown}\""));
        }
    }
    Ok(())
}

/// `value` is what `JSON.parse` makes (ECMA-262 25.5.1): a string, number,
/// boolean or null, or an extensible ordinary Object (Array) whose
/// [[Prototype]] is %Object.prototype% (%Array.prototype%) and whose own
/// properties are writable, enumerable, configurable data properties holding
/// such values (an Array's: its indices below `length`, no hole).
unsafe fn json(value: f64, depth: u32) -> Result<(), String> {
    let bits = value.to_bits();
    if JSValue::from_bits(bits).is_number()
        || matches!(bits & TAG_MASK, STRING_TAG | SHORT_STRING_TAG)
        || bits == TAG_TRUE
        || bits == TAG_FALSE
        || bits == TAG_NULL
    {
        return Ok(());
    }
    if bits & TAG_MASK != POINTER_TAG || crate::proxy_hooks::proxy_is_proxy(value) != 0 {
        return Err(format!("no JSON value: {}", describe(bits)));
    }
    if depth >= MAX_DEPTH {
        return Err(format!("nested deeper than {MAX_DEPTH}"));
    }
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(value);
    let array = crate::array::js_array_is_array(value).to_bits() == TAG_TRUE;
    let builtin = if array { "Array" } else { "Object" };
    let expected = crate::object::builtin_prototype_value(builtin);
    let proto = crate::object::js_object_get_prototype_of(object.get_nanbox_f64());
    if proto.to_bits() != expected.to_bits() {
        return Err(format!(
            "[[Prototype]] is not {builtin}.prototype: {}",
            describe(object.get_nanbox_f64().to_bits())
        ));
    }
    if crate::object::js_object_is_extensible(object.get_nanbox_f64()).to_bits() != TAG_TRUE {
        return Err("not extensible".into());
    }
    let names = scope.root_nanbox_f64(crate::object::js_object_get_own_property_names(
        object.get_nanbox_f64(),
    ));
    let list =
        || crate::value::js_nanbox_get_pointer(names.get_nanbox_f64()) as *const crate::ArrayHeader;
    let count = crate::array::js_array_length(list());
    let mut length = None;
    let mut indices = 0u64;
    for i in 0..count {
        let key = crate::array::js_array_get_f64(list(), i);
        let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let name = crate::string::js_string_key_bytes(JSValue::from_bits(key.to_bits()), &mut buf)
            .map(<[u8]>::to_vec)
            .unwrap_or_default();
        let shown = String::from_utf8_lossy(&name).into_owned();
        let property = crate::object::descriptors::own_property(object.get_nanbox_f64(), key);
        if array && name == b"length" {
            if let Some(OwnProperty::Data(len, _)) = property {
                length = Some(len);
                continue;
            }
            return Err("Array length is no data property".into());
        }
        let Some(OwnProperty::Data(child, attrs)) = property else {
            return Err(format!("own property \"{shown}\" is no data property"));
        };
        if !(attrs.writable() && attrs.enumerable() && attrs.configurable()) {
            return Err(format!(
                "own property \"{shown}\" is not writable, enumerable and configurable"
            ));
        }
        if array {
            if !is_array_index(&name) {
                return Err(format!("Array own property \"{shown}\" is no index"));
            }
            indices += 1;
        }
        json(child, depth + 1).map_err(|why| format!("\"{shown}\": {why}"))?;
    }
    if array && length.map(f64::to_bits) != Some((indices as f64).to_bits()) {
        return Err(format!(
            "Array of length {length:?} has {indices} elements (a hole)"
        ));
    }
    Ok(())
}

/// A canonical array index (ECMA-262 6.1.7): decimal, no leading zero, below 2^32 - 1.
fn is_array_index(name: &[u8]) -> bool {
    !name.is_empty()
        && name.iter().all(u8::is_ascii_digit)
        && (name == b"0" || name[0] != b'0')
        && std::str::from_utf8(name)
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .is_some_and(|n| n < u32::MAX as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn array_indices_are_canonical() {
        assert!(is_array_index(b"0"));
        assert!(is_array_index(b"4294967294"));
        assert!(!is_array_index(b"4294967295"));
        assert!(!is_array_index(b"01"));
        assert!(!is_array_index(b"length"));
        assert!(!is_array_index(b""));
    }

    #[test]
    fn scalar_kinds_check_the_value() {
        let w = Witness::raw(0, 0);
        assert_eq!(check(w, NUMBER, 1.5).to_bits(), 1.5f64.to_bits());
        assert_eq!(
            check(w, BOOLEAN, f64::from_bits(TAG_TRUE)).to_bits(),
            TAG_TRUE
        );
        assert_eq!(
            check(w, UNDEFINED, f64::from_bits(TAG_UNDEFINED)).to_bits(),
            TAG_UNDEFINED
        );
        assert_eq!(check(w, JSON, f64::from_bits(TAG_NULL)).to_bits(), TAG_NULL);
    }

    #[test]
    fn a_json_payload_is_a_plain_tree() {
        unsafe {
            assert!(json(2.0, 0).is_ok());
            assert!(json(f64::from_bits(TAG_UNDEFINED), 0).is_err());
            let object = crate::object::js_object_alloc(0, 0);
            let value = f64::from_bits(JSValue::object_ptr(object as *mut u8).bits());
            assert!(json(value, 0).is_ok(), "{:?}", json(value, 0));
        }
    }

    fn error(text: &str, type_error: bool) -> f64 {
        let message = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        let error = match type_error {
            true => crate::error::js_typeerror_new(message),
            false => crate::error::js_error_new_with_message(message),
        };
        crate::value::js_nanbox_pointer(error as i64)
    }

    /// `rejects: "error"` in a build without verify-facts: the declared
    /// Error passes as it is, anything else becomes a TypeError naming the
    /// function; a promise rejected before the call returned included.
    #[test]
    fn a_rejection_the_manifest_does_not_declare_is_a_type_error() {
        static NAME: &[u8] = b"js_lib_open";
        let settle = |reason: f64, before: bool| unsafe {
            let promise = crate::promise::js_promise_new_cross_thread();
            let value = crate::value::js_nanbox_pointer(promise as i64);
            if before {
                crate::promise::js_promise_reject(promise, reason);
            }
            js_native_abi_promise_rejects_error(value, NAME.as_ptr(), NAME.len() as i64);
            if !before {
                crate::promise::js_promise_reject(promise, reason);
            }
            assert!((*promise).state == PromiseState::Rejected);
            assert_eq!((*promise).vf_payload, 0);
            (*promise).reason
        };
        for before in [false, true] {
            let declared = error("lost", false);
            assert_eq!(settle(declared, before).to_bits(), declared.to_bits());
            for lie in [3.0, f64::from_bits(TAG_UNDEFINED), error("lost", true)] {
                let seen = settle(lie, before);
                assert_ne!(seen.to_bits(), lie.to_bits());
                assert!(crate::error::is_error_instance(seen));
                let error = (seen.to_bits() & POINTER_MASK) as *mut crate::error::ErrorHeader;
                let text = crate::error::js_error_get_message(error);
                let text = crate::string::string_as_str(text).into_owned();
                assert!(
                    text.contains("js_lib_open") && text.contains("\"rejects\": \"error\""),
                    "{text}"
                );
            }
        }
        // A fulfilment is left alone and leaves nothing behind.
        unsafe {
            let promise = crate::promise::js_promise_new_cross_thread();
            let value = crate::value::js_nanbox_pointer(promise as i64);
            js_native_abi_promise_rejects_error(value, NAME.as_ptr(), NAME.len() as i64);
            crate::promise::js_promise_resolve(promise, 7.0);
            assert_eq!((*promise).value, 7.0);
            assert!(
                !ENFORCED
                    .lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .contains_key(&(promise as usize))
            );
        }
    }
}
