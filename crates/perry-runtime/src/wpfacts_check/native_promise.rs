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
//! cross-thread pin until it settles. A rejection is a native-born value: the
//! ABI declares no rejection kind, so a rejection is not checked.
use super::*;
use crate::gc::RuntimeHandleScope;
use crate::object::descriptors::OwnProperty;
use crate::promise::{Promise, PromiseState};
use crate::value::{TAG_FALSE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED};
use crate::JSValue;
use std::collections::HashMap;
use std::sync::Mutex;

/// The payload kinds, as `verify_facts/native.rs` numbers them.
const NUMBER: u8 = 1;
const STRING: u8 = 2;
const BOOLEAN: u8 = 3;
const UNDEFINED: u8 = 4;
const JSON: u8 = 5;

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

type Settle = unsafe fn(*mut Promise, f64, bool) -> f64;

/// [`settles`], stored by the first check that marks a promise. The settlement
/// paths reach the check only through this word, so a program built without
/// verify-facts links none of it.
static SETTLE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn kind_name(kind: u8) -> &'static str {
    match kind {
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
            PromiseState::Rejected => {}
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
                (*promise).vf_payload = kind;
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
    match SETTLE.load(std::sync::atomic::Ordering::Relaxed) {
        0 => value,
        f => std::mem::transmute::<usize, Settle>(f)(promise, value, fulfilled),
    }
}

/// The settlement half of [`perry_verify_facts_native_promise`].
unsafe fn settles(promise: *mut Promise, value: f64, fulfilled: bool) -> f64 {
    (*promise).vf_payload = 0;
    let watch = WATCHED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_mut()
        .and_then(|watched| watched.remove(&(promise as usize)));
    match watch {
        Some(watch) if fulfilled => check(Witness::raw(watch.site, watch.len), watch.kind, value),
        _ => value,
    }
}

/// `value` is of `kind`, or the witness stops the program. Returns `value`.
fn check(witness: Witness<true>, kind: u8, value: f64) -> f64 {
    let bits = value.to_bits();
    let ok = match kind {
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
}
