//! Generic `Array.prototype` methods over *array-like* receivers (#4597).
//!
//! ECMA-262 §23.1.3 specifies each `Array.prototype` method as operating on
//! `O = ToObject(this)` with `len = LengthOfArrayLike(O)` and indexed
//! `Get(O, k)` / `HasProperty(O, k)` — i.e. the algorithms are *generic* over
//! any object that exposes a `length` and indexed properties (plain objects,
//! `arguments`, functions, strings, typed arrays …), not just genuine
//! `Array` exotic objects.
//!
//! Perry's primary (hot) array methods in the sibling modules are specialised
//! to a real `ArrayHeader` receiver for speed. Those paths are untouched. The
//! functions here are reached *only* from the explicit
//! `Array.prototype.<m>.call(receiver, …)` / `.apply(…)` (and bound-local)
//! forms — lowered to `Expr::ArrayLikeMethod` in the HIR — where `receiver`
//! may be any value. They operate on the **original** receiver value so that:
//!   * the callback observes the original object as its 3rd argument
//!     (`(value, index, O)`), per spec, rather than a materialised clone, and
//!   * element reads are live `Get(O, k)` (data props, getters, function
//!     expandos), and holes are honoured via `HasProperty(O, k)`.
//!
//! Receiver coercion mirrors `ToObject`:
//!   * `undefined` / `null` → `TypeError`,
//!   * a real array → fast direct element access,
//!   * a string → length is the code-unit count, indices are 1-char strings,
//!   * any other heap object/closure → `Get`/`HasProperty` via the polymorphic
//!     object helpers,
//!   * a bare number/boolean → boxed into its `Number`/`Boolean` wrapper object
//!     (so inherited prototype `length`/indices are read and the callback's
//!     3rd argument is `instanceof Number`/`Boolean`),
//!   * a symbol/bigint → its wrapper, ordinarily an empty array-like (length 0).

use super::generic_object::{
    arg_at, object_concat, object_pop, object_push, object_reverse, object_shift, object_sort,
    object_splice, object_unshift,
};
use super::*;
use crate::closure::ClosureHeader;
use crate::value::{JSValue, TAG_HOLE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED};
use std::ptr;

#[inline(always)]
pub(super) fn undef() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

#[inline(always)]
fn boxed_bool(b: bool) -> f64 {
    f64::from_bits(if b { TAG_TRUE } else { crate::value::TAG_FALSE })
}

#[inline(always)]
pub(super) fn nanbox_arr(arr: *mut ArrayHeader) -> f64 {
    f64::from_bits(JSValue::pointer(arr as *const u8).bits())
}

#[inline(always)]
fn top16(bits: u64) -> u64 {
    bits >> 48
}

/// `ToObject(recv)` (ECMA-262 §7.1.18). `undefined` / `null` throw a
/// `TypeError`; a bare number / boolean primitive is boxed into its wrapper
/// object so the generic algorithms below (and the callback's 3rd argument)
/// observe an object with the right prototype chain — e.g.
/// `Array.prototype.map.call(false, fn)` must read length/indices inherited
/// from `Boolean.prototype` and pass a `Boolean` wrapper to `fn`. Strings,
/// symbols and bigints also receive their corresponding wrapper objects.
pub(crate) fn to_object(recv: f64) -> f64 {
    let b = recv.to_bits();
    if b == TAG_UNDEFINED || b == TAG_NULL {
        let msg = b"Cannot convert undefined or null to object";
        let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(s));
    }
    // A symbol is `POINTER_TAG`-shaped (heap-allocated), so it must be boxed
    // BEFORE the generic pointer early-return below — otherwise `ToObject` would
    // pass it through unchanged and a method returning `ToObject(this)` (e.g.
    // `[].sort.call(Symbol())`) yields the raw symbol, not an `instanceof
    // Symbol` wrapper (test262 sort/call-with-primitive).
    if unsafe { crate::symbol::js_is_symbol(recv) } != 0 {
        return crate::builtins::js_boxed_symbol_new(recv);
    }
    // Already a heap object / array / closure.
    if top16(b) == 0x7FFD {
        return recv;
    }
    // A primitive string boxes to a `String` wrapper object (ECMA-262
    // `ToObject`). The wrapper carries own indexed (`0`,`1`,…) and `length`
    // data properties (installed by `js_boxed_string_new`), so the array-like
    // length/index reads below resolve through the normal object path — and the
    // wrapper (not the primitive) is what flows to the callback as the `this`
    // object, so `obj instanceof String` is true. (test262
    // Array.prototype.{every,some,reduce,reduceRight,...}/15.4.4.*-1-7.)
    if is_string_value(b) {
        return crate::builtins::js_boxed_string_new(recv, 1);
    }
    if b == TAG_TRUE || b == crate::value::TAG_FALSE {
        return crate::builtins::js_boxed_boolean_new(recv);
    }
    // Numbers: real f64 values (`is_number`) and INT32-tagged small integers
    // (0x7FFE), which `is_number` excludes because the tag sits in the
    // string/special band.
    if JSValue::from_bits(b).is_number() {
        return crate::builtins::js_boxed_number_new(recv);
    }
    // BigInt boxes into a `BigInt` wrapper object (`ToObject`): no indexed
    // properties (still an empty array-like for the read/iterate methods), but a
    // method that *returns* `ToObject(this)` — `[].sort.call(0n)` — must yield an
    // object that is `instanceof BigInt` (test262 sort/call-with-primitive).
    // (Symbols are handled above, before the pointer early-return.)
    if JSValue::from_bits(b).is_bigint() {
        return crate::builtins::js_boxed_bigint_new(recv);
    }
    recv
}

/// `ToObject(this)` at an Array method-value boundary. A caller that has
/// already classified the receiver supplies its GC kind, so an object takes
/// one tag comparison without another header load. Unclassified pointers need
/// their kind: Symbol primitives share the pointer tag with objects.
#[inline(always)]
pub(crate) fn array_receiver(this: f64, known_kind: Option<u8>) -> f64 {
    if top16(this.to_bits()) == 0x7FFD {
        let kind = known_kind.or_else(|| {
            crate::value::addr_class::pointer_value_header(this.to_bits())
                .map(|header| header.obj_type)
        });
        if kind == Some(crate::gc::GC_TYPE_SYMBOL) {
            return to_object(this);
        }
        this
    } else {
        to_object(this)
    }
}

/// Validate `cb` is callable, returning its `ClosureHeader*` (throws a
/// `TypeError` otherwise, reusing the array-method renderer for parity with the
/// specialised paths).
#[inline]
pub(super) fn callable(cb: f64) -> *const ClosureHeader {
    crate::array::js_validate_array_map_callback(0, cb) as *const ClosureHeader
}

/// Re-read the callback after user code from its existing NaN-box root.
/// The method validated this fixed value once, after reading `length`; moving
/// collection changes its address, never its callability or immutable body.
#[inline]
pub(super) fn callback_pointer(cb: f64) -> *const ClosureHeader {
    JSValue::from_bits(cb.to_bits()).as_pointer::<ClosureHeader>()
}

/// `ToIntegerOrInfinity` clamped to a non-negative `i64` length
/// (`LengthOfArrayLike`'s `ToLength`).
#[inline]
fn to_length(v: f64) -> i64 {
    if v.is_nan() {
        return 0;
    }
    let n = v.trunc();
    if n <= 0.0 {
        0
    } else if n > 9_007_199_254_740_991.0 {
        9_007_199_254_740_991
    } else {
        n as i64
    }
}

/// A boxed non-array receiver for iterator `[[Get]]`/`length` access.
/// The real-array branch keeps its dense path and does not need boxing.
#[inline]
pub(super) fn generic_arraylike_receiver(recv: f64) -> Option<f64> {
    let (array, kind) = as_real_array_with_kind(recv);
    if !array.is_null() {
        return None;
    }
    let recv = array_receiver(recv, kind);
    matches!(
        classify_pointer(recv),
        Some(PtrKind::Proxy) | Some(PtrKind::Object)
    )
    .then_some(recv)
}

/// Genuine `ArrayHeader*` for a real or lazy array, otherwise null.
pub(super) fn as_real_array(recv: f64) -> *mut ArrayHeader {
    as_real_array_with_kind(recv).0
}

/// [`as_real_array`] plus the GC kind it read, `None` for a non-pointer.
#[inline(always)]
fn as_real_array_with_kind(recv: f64) -> (*mut ArrayHeader, Option<u8>) {
    let b = recv.to_bits();
    let Some(header) = crate::value::addr_class::pointer_value_header(b) else {
        return (ptr::null_mut(), None);
    };
    let raw = (b & 0x0000_FFFF_FFFF_FFFF) as *const ArrayHeader;
    let array = match header.obj_type {
        crate::gc_array_type_pat!() => unsafe {
            super::clean_headed_arr_ptr(raw, header) as *mut _
        },
        crate::gc::GC_TYPE_LAZY_ARRAY => clean_arr_ptr_mut(raw as *mut ArrayHeader),
        _ => ptr::null_mut(),
    };
    (array, Some(header.obj_type))
}

#[inline]
pub(super) fn is_string_value(bits: u64) -> bool {
    let t = top16(bits);
    // Heap string (0x7FFF) or small-string-optimised inline string (0x7FF9).
    t == 0x7FFF || t == 0x7FF9
}

/// `LengthOfArrayLike(ToObject(recv))`.
/// Classification of a (non-array, non-string) `POINTER_TAG` receiver, used to
/// pick a *safe* property-access path. Exotic GC cells (Date, Map, Set, BigInt,
/// Error, …) must NOT be dereferenced as an `ObjectHeader` (that SIGBUSes) nor
/// passed to `js_object_get_index_polymorphic` (whose final fallback reads them
/// as an `ArrayHeader`). Typed arrays / buffers carry NO GC header, so they are
/// detected via their registries *before* the GC-header byte is read.
enum PtrKind {
    /// Plain object or function/closure — `length`/index reads via the object
    /// helpers (prototype-chain aware) are safe.
    Object,
    /// A typed array or buffer with native indexed storage.
    IndexedNative,
    /// Date / RegExp / Error / … exotic cell that carries expando own
    /// properties in the `exotic_expando` side table (`d = new Date();
    /// d.length = 2; d[0] = 11`). Array-like reads resolve through that
    /// table (test262 Array.prototype.*-1-11/-1-14 "applied to Date").
    ExpandoExotic(crate::object::exotic_expando::ExoticKind),
    /// A Proxy id — every array-like op routes through its traps.
    Proxy,
    /// Map / Set / Symbol / BigInt / … — no safe array-like access;
    /// treated as an empty array-like.
    Exotic,
}

pub(super) fn proxy_string_key(k: i64) -> f64 {
    let s = k.to_string();
    let key = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(JSValue::string_ptr(key).bits())
}

fn proxy_named_key(name: &str) -> f64 {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    f64::from_bits(JSValue::string_ptr(key).bits())
}

fn classify_pointer(recv: f64) -> Option<PtrKind> {
    let b = recv.to_bits();
    if crate::proxy_hooks::proxy_is_proxy(recv) != 0 {
        return Some(PtrKind::Proxy);
    }
    if top16(b) != 0x7FFD {
        return None;
    }
    // Proxies are small registered ids (pointer-shaped, below the heap floor)
    // — classify BEFORE any address-based probe. All array-like ops route
    // through the proxy traps (so a revoked proxy's Get(length) throws —
    // test262 {map,filter,splice,concat}/create-revoked-proxy).
    if crate::proxy_hooks::proxy_is_proxy(recv) != 0 {
        return Some(PtrKind::Proxy);
    }
    let raw = (b & 0x0000_FFFF_FFFF_FFFF) as usize;
    // Typed arrays / buffers are `std::alloc`-backed (no GC header) — probe
    // their registries before any GC-header read.
    if crate::buffer::is_registered_buffer(raw)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(raw).is_some()
    {
        return Some(PtrKind::IndexedNative);
    }
    if raw < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return Some(PtrKind::Exotic);
    }
    // Non-heap registry ids (stream/fetch handles) must not be dereferenced
    // as a GcHeader. (The Linux heap-range check alone admits the id bands.)
    if !crate::value::addr_class::is_above_handle_band(raw)
        || !crate::object::is_valid_obj_ptr(raw as *const u8)
    {
        return Some(PtrKind::Exotic);
    }
    let obj_type = unsafe {
        let hdr = (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        (*hdr).obj_type
    };
    if crate::gc_type_is_object!(obj_type) || obj_type == crate::gc::GC_TYPE_CLOSURE {
        return Some(PtrKind::Object);
    }
    if let Some(kind) = crate::object::exotic_expando::exotic_expando_kind(raw) {
        return Some(PtrKind::ExpandoExotic(kind));
    }
    Some(PtrKind::Exotic)
}

/// `LengthOfArrayLike(ToObject(recv))`.
pub(crate) fn al_length(recv: f64) -> i64 {
    let arr = as_real_array(recv);
    if !arr.is_null() {
        return unsafe { (*arr).length as i64 };
    }
    let b = recv.to_bits();
    if is_string_value(b) {
        let sh = crate::value::js_jsvalue_to_string(recv);
        if sh.is_null() {
            return 0;
        }
        return crate::string::js_string_length(sh) as i64;
    }
    match classify_pointer(recv) {
        Some(PtrKind::Object) => {
            // Read once with the original receiver, including class and
            // inherited accessors. A second prototype lookup would both lose
            // the class getter's result and bind inherited getters incorrectly.
            let scope = crate::gc::RuntimeHandleScope::new();
            let receiver = scope.root_nanbox_f64(recv);
            let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
            let len_val = unsafe {
                crate::object::native_get::get_by_canonical_key(receiver.get_nanbox_f64(), key)
            };
            // `LengthOfArrayLike` is `ToLength(ToNumber(Get(O, "length")))`.
            // A non-numeric `length` (e.g. `length: true` → 1, `length: "2"` →
            // 2) must be ToNumber-coerced first — the raw NaN-boxed bool/string
            // bits would otherwise read as NaN → 0.
            to_length(crate::builtins::js_number_coerce(len_val))
        }
        // Get once, before argument conversion or callbacks can resize the view.
        Some(PtrKind::IndexedNative) => to_length(crate::builtins::js_number_coerce(
            crate::value::js_value_length_property_f64(recv),
        )),
        // Proxy: Get("length") through the `get` trap (throws on revoked).
        Some(PtrKind::Proxy) => to_length(crate::builtins::js_number_coerce(
            crate::proxy_hooks::proxy_get(recv, proxy_named_key("length")),
        )),
        // Date/RegExp/Error expando receiver: `length` lives in the exotic
        // side table.
        Some(PtrKind::ExpandoExotic(kind)) => {
            let raw = (b & 0x0000_FFFF_FFFF_FFFF) as usize;
            match crate::object::exotic_expando::value_lookup(kind, raw, "length") {
                Some(bits) => to_length(crate::builtins::js_number_coerce(f64::from_bits(bits))),
                None => 0,
            }
        }
        // Exotic cells / bare primitives → empty array-like.
        Some(PtrKind::Exotic) | None => 0,
    }
}

/// `Get(ToObject(recv), k)` (returns `undefined` for absent/out-of-range).
pub(crate) fn al_get(recv: f64, k: i64) -> f64 {
    let arr = as_real_array(recv);
    if !arr.is_null() {
        if k < 0 {
            return undef();
        }
        // #9221: explicit Array.prototype.<method>.call(array, ...) must use
        // the same recorded-prototype Get as a direct `array[k]`. Default-chain
        // arrays retain the old `js_array_get_f64` lane, and Proxy prototypes
        // remain on their dedicated path (the classification returns None).
        if real_array_uses_recorded_spec_path(arr) {
            return crate::array::array_spec_get(arr, k as u32);
        }
        // SAFETY: `as_real_array` resolved this head. On this default-chain
        // arm the prototype probe neither materialized a prototype nor collected.
        return unsafe { super::indexing::array_get_resolved(arr, k as u32) };
    }
    let b = recv.to_bits();
    if is_string_value(b) {
        return crate::object::js_object_get_index_polymorphic(b as i64, k as f64);
    }
    match classify_pointer(recv) {
        // `js_object_get_index_polymorphic` is safe for objects/closures and
        // for typed arrays / buffers (handled at its top).
        Some(PtrKind::IndexedNative) => {
            crate::object::js_object_get_index_polymorphic(b as i64, k as f64)
        }
        Some(PtrKind::Object) => {
            let v = crate::object::js_object_get_index_polymorphic(b as i64, k as f64);
            // `js_object_get_index_polymorphic` walks own + explicit-`setPrototypeOf`
            // chains, but not the *default* `Object.prototype` for a plain `{}`
            // object. The generic Array algorithms `Get(O, k)` per spec, so an
            // index living on `Object.prototype[k]` must resolve. Fall back to a
            // chain read only when the direct read missed.
            if v.to_bits() == TAG_UNDEFINED {
                // An OWN property — even a setter-only accessor — shadows
                // anything inherited (test262 some/15.4.4.17-7-c-i-19):
                // `Get` resolves to undefined, never the prototype value.
                let raw_addr = (b & 0x0000_FFFF_FFFF_FFFF) as usize;
                let key_s = k.to_string();
                if crate::object::get_accessor_descriptor(raw_addr, &key_s).is_some() {
                    return undef();
                }
                let key = crate::string::js_string_from_bytes(key_s.as_ptr(), key_s.len() as u32);
                let key_v = f64::from_bits(JSValue::string_ptr(key).bits());
                if crate::object::js_object_has_own(recv, key_v).to_bits() == TAG_TRUE {
                    return undef();
                }
                let chained = object_get_property_chain(raw_addr, k);
                if chained.to_bits() == TAG_UNDEFINED && k >= 0 && k <= u32::MAX as i64 {
                    // Canonical Object.prototype probe (data or accessor) —
                    // the recorded/default proto tables may miss it.
                    if crate::array::object_prototype_has_index_prop(k as u32) {
                        return super::sort::object_prototype_index_get(k as u32);
                    }
                }
                chained
            } else {
                v
            }
        }
        // Date/RegExp/Error expando receiver: indexed expandos live in the
        // exotic side table.
        Some(PtrKind::ExpandoExotic(kind)) => {
            let raw = (b & 0x0000_FFFF_FFFF_FFFF) as usize;
            match crate::object::exotic_expando::value_lookup(kind, raw, &k.to_string()) {
                Some(bits) => f64::from_bits(bits),
                None => undef(),
            }
        }
        Some(PtrKind::Proxy) => crate::proxy_hooks::proxy_get(recv, proxy_string_key(k)),
        Some(PtrKind::Exotic) | None => undef(),
    }
}

/// `Get(O, ToString(k))` over the prototype chain, reading the first own
/// indexed data property found. Companion to `object_has_property_chain`; used
/// only as a fallback when the polymorphic index read misses (so the default
/// `Object.prototype` is consulted for an inherited indexed element).
fn object_get_property_chain(obj_ptr: usize, k: i64) -> f64 {
    let s = k.to_string();
    let key = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    let mut cur = obj_ptr;
    for _ in 0..1000 {
        if cur == 0 {
            return undef();
        }
        let cur_val = f64::from_bits(crate::value::js_nanbox_pointer(cur as i64).to_bits());
        let key_val = f64::from_bits(JSValue::string_ptr(key).bits());
        if crate::object::js_object_has_own(cur_val, key_val).to_bits() == TAG_TRUE {
            return crate::object::js_object_get_index_polymorphic(cur as i64, k as f64);
        }
        let proto_bits = match crate::object::prototype_chain::object_static_prototype(cur) {
            Some(bits) => bits,
            None => match unsafe {
                crate::object::prototype_chain::default_object_prototype_for_owner(cur)
            } {
                Some(bits) => bits,
                None => return undef(),
            },
        };
        if proto_bits == TAG_NULL {
            return undef();
        }
        let top16 = proto_bits >> 48;
        let next = if top16 == 0x7FFD {
            (proto_bits & 0x0000_FFFF_FFFF_FFFF) as usize
        } else if top16 == 0 && proto_bits > 0x10000 {
            proto_bits as usize
        } else {
            return undef();
        };
        if next == cur {
            return undef();
        }
        cur = next;
    }
    undef()
}

/// Whether a genuine Array receiver must use the #9219 recorded-prototype
/// classification for indexed Get/HasProperty. The process latch keeps the
/// per-array side-table probe out of programs that never retarget an array;
/// the classification itself excludes Proxy prototypes so their existing
/// dedicated trap path is not invoked twice.
#[inline]
fn real_array_uses_recorded_spec_path(arr: *const ArrayHeader) -> bool {
    #[cfg(feature = "native-host-objects")]
    let recorded = unsafe { crate::array::array_object_flags_resolved(arr) }
        & crate::gc::GC_ARRAY_CUSTOM_PROTO
        != 0;
    #[cfg(not(feature = "native-host-objects"))]
    let recorded = crate::object::prototype_chain::array_static_proto_recorded();
    recorded && unsafe { crate::array::array_custom_prototype(arr).is_some() }
}

/// `HasProperty(ToObject(recv), k)`.
pub(crate) fn al_has(recv: f64, k: i64) -> bool {
    if k < 0 {
        return false;
    }
    let arr = as_real_array(recv);
    if !arr.is_null() {
        unsafe {
            // User code can shrink the array under the captured length: a
            // recorded prototype still answers for the index.
            if k >= (*arr).length as i64 {
                return k < i64::from(u32::MAX)
                    && real_array_uses_recorded_spec_path(arr)
                    && crate::array::array_spec_has_index(arr, k as u32);
            }
            // Past a sparse Array's store the element lives in its named
            // layout: the complete HasProperty answers, never a raw slot.
            if k >= i64::from((*arr).capacity) {
                return crate::array::array_spec_has_index(arr, k as u32);
            }
            let el = *(crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64)
                .add(k as usize);
            if el.to_bits() != TAG_HOLE {
                return true;
            }
        }
        // #9221: a hole is absent only from the receiver. On a retargeted
        // array, HasProperty must walk the recorded chain; this is exactly the
        // `ArrayCustomProto::{Null, Array, Other}` policy used by direct reads.
        if real_array_uses_recorded_spec_path(arr) {
            return crate::array::array_spec_has_index(arr, k as u32);
        }
        return false;
    }
    let b = recv.to_bits();
    if is_string_value(b) {
        return k < al_length(recv);
    }
    match classify_pointer(recv) {
        Some(PtrKind::Object) => {
            let s = k.to_string();
            // An own accessor (even setter-only) counts as present.
            if crate::object::get_accessor_descriptor((b & 0x0000_FFFF_FFFF_FFFF) as usize, &s)
                .is_some()
            {
                return true;
            }
            let key = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
            let key_val = f64::from_bits(JSValue::string_ptr(key).bits());
            if object_has_property_chain((b & 0x0000_FFFF_FFFF_FFFF) as usize, key_val) {
                return true;
            }
            // Canonical Object.prototype probe (data or accessor).
            k >= 0
                && k <= u32::MAX as i64
                && crate::array::object_prototype_has_index_prop(k as u32)
        }
        // HasProperty consults the live extent, never a shadowing length
        // getter. The iteration bound was captured by LengthOfArrayLike.
        Some(PtrKind::IndexedNative) => {
            let addr = (b & crate::value::POINTER_MASK) as usize;
            k < i64::from(unsafe { crate::typedarray_props::owner_length(addr) })
        }
        Some(PtrKind::ExpandoExotic(kind)) => {
            let raw = (b & 0x0000_FFFF_FFFF_FFFF) as usize;
            crate::object::exotic_expando::exotic_has_own_property(kind, raw, &k.to_string())
        }
        Some(PtrKind::Proxy) => {
            crate::value::js_is_truthy(crate::proxy_hooks::proxy_has(recv, proxy_string_key(k)))
                != 0
        }
        Some(PtrKind::Exotic) | None => false,
    }
}

/// `[[HasProperty]]` (ECMA-262 §10.1.7) over the recorded prototype chain for an
/// ordinary heap object. `js_object_has_property` (the `in` operator backend)
/// only scans the receiver's *own* keys for the plain-object case, so the
/// generic Array algorithms (which spec on `HasProperty`) missed inherited
/// indexed properties — e.g. an element living on `Object.prototype[k]` or a
/// `proto` from `Object.create(proto)`. Walk own-then-prototype here so
/// `Array.prototype.forEach.call(obj, …)` visits inherited indices.
fn object_has_property_chain(obj_ptr: usize, key_val: f64) -> bool {
    let mut cur = obj_ptr;
    // Bound the walk to guard against user-induced prototype cycles.
    for _ in 0..1000 {
        if cur == 0 {
            return false;
        }
        let cur_val = f64::from_bits(crate::value::js_nanbox_pointer(cur as i64).to_bits());
        if crate::object::js_object_has_own(cur_val, key_val).to_bits() == TAG_TRUE {
            return true;
        }
        // Advance to the recorded [[Prototype]] (explicit `setPrototypeOf`) or
        // the default `Object.prototype` for a plain `{}` object.
        let proto_bits = match crate::object::prototype_chain::object_static_prototype(cur) {
            Some(bits) => bits,
            None => match unsafe {
                crate::object::prototype_chain::default_object_prototype_for_owner(cur)
            } {
                Some(bits) => bits,
                None => return false,
            },
        };
        if proto_bits == TAG_NULL {
            return false;
        }
        let top16 = proto_bits >> 48;
        let next = if top16 == 0x7FFD {
            (proto_bits & 0x0000_FFFF_FFFF_FFFF) as usize
        } else if top16 == 0 && proto_bits > 0x10000 {
            proto_bits as usize
        } else {
            return false;
        };
        if next == cur {
            return false;
        }
        cur = next;
    }
    false
}

// ---------------------------------------------------------------------------
// Callback iteration methods. The callback receives `(value, index, O)` with
// `O` the *original* receiver value; `this_arg` binds the callback's `this`.
//
// GC discipline (#8082): every `js_closure_call*` — and `al_has`/`al_get`,
// whose getter/proxy paths run arbitrary JS — is a collection point that can
// MOVE the receiver, the callback, and any result under construction. The
// forced-moving Next production gate caught `js_arraylike_map` writing
// through a pre-collection element pointer into retired from-space. Each
// loop therefore roots those values in a `RuntimeHandleScope` and re-reads
// them from their handles at every use; nothing heap-derived may be held in
// a local across an iteration.
// ---------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_forEach(recv: f64, cb: f64, this_arg: f64) -> f64 {
    // #5989: a Set/Map reaching this array-like fallback (a member-access
    // `<expr>.forEach(cb, thisArg)` receiver codegen couldn't prove a
    // collection) has no `.length`; delegate to its real `forEach` — see
    // `super::generic_mutators::arraylike_collection_foreach`.
    if super::generic_mutators::arraylike_collection_foreach(recv, cb, this_arg) {
        return undef();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_arg);
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // Spec order: LengthOfArrayLike(O) is read *before* the IsCallable(cb)
    // check (ECMA-262 §23.1.3.*), so a `length` getter fires even when the
    // callback is missing/non-callable. Read `len` first, then validate `cb`.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall3::resolve(callable(cb_h.get_nanbox_f64()));
    for k in 0..len {
        if !al_has(recv_h.get_nanbox_f64(), k) {
            continue;
        }
        let v = al_get(recv_h.get_nanbox_f64(), k);
        cb_site.call(
            callback_pointer(cb_h.get_nanbox_f64()),
            crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
            v,
            k as f64,
            recv_h.get_nanbox_f64(),
        );
    }
    undef()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_map(recv: f64, cb: f64, this_arg: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_arg);
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // Spec order: LengthOfArrayLike(O) is read *before* the IsCallable(cb)
    // check (ECMA-262 §23.1.3.*), so a `length` getter fires even when the
    // callback is missing/non-callable. Read `len` first, then validate `cb`.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall3::resolve(callable(cb_h.get_nanbox_f64()));
    // ArraySpeciesCreate → ArrayCreate throws RangeError for len ≥ 2^32
    // (test262 map/create-non-array-invalid-len) — BEFORE any callback runs.
    if len > u32::MAX as i64 {
        crate::array::array_length_range_error();
    }
    // ArraySpeciesCreate(O, len): an Array-subclass receiver's result is an
    // instance of its species (the subclass, unless it says otherwise).
    let sink = unsafe {
        crate::array::species::SpeciesSink::new(
            &scope,
            recv_h.get_nanbox_f64(),
            len.max(0) as usize,
        )
    };
    for k in 0..len {
        if !al_has(recv_h.get_nanbox_f64(), k) {
            continue; // preserve holes
        }
        let v = al_get(recv_h.get_nanbox_f64(), k);
        let mapped = cb_site.call(
            callback_pointer(cb_h.get_nanbox_f64()),
            crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
            v,
            k as f64,
            recv_h.get_nanbox_f64(),
        );
        // The sink re-reads the result's address after the callback (#8082).
        unsafe { sink.define(k as usize, mapped) };
    }
    sink.finish()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_filter(recv: f64, cb: f64, this_arg: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_arg);
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // Spec order: LengthOfArrayLike(O) is read *before* the IsCallable(cb)
    // check (ECMA-262 §23.1.3.*), so a `length` getter fires even when the
    // callback is missing/non-callable. Read `len` first, then validate `cb`.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall3::resolve(callable(cb_h.get_nanbox_f64()));
    // ArraySpeciesCreate(O, 0).
    let mut sink =
        unsafe { crate::array::species::SpeciesSink::new(&scope, recv_h.get_nanbox_f64(), 0) };
    // One reusable handle keeps `v` (read BEFORE the callback, pushed AFTER
    // it — the spec's value, not a re-read) alive across the call without
    // growing the handle stack per element.
    let v_h = scope.root_nanbox_f64(undef());
    for k in 0..len {
        if !al_has(recv_h.get_nanbox_f64(), k) {
            continue;
        }
        v_h.set_nanbox_f64(al_get(recv_h.get_nanbox_f64(), k));
        let keep = cb_site.call(
            callback_pointer(cb_h.get_nanbox_f64()),
            crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
            v_h.get_nanbox_f64(),
            k as f64,
            recv_h.get_nanbox_f64(),
        );
        if crate::value::js_is_truthy(keep) != 0 {
            // The value is read from its handle first, exactly as before.
            unsafe { sink.push(v_h.get_nanbox_f64()) };
        }
    }
    sink.finish()
}

/// Generic `Array.prototype.flatMap.call(receiver, mapper, thisArg)`
/// (ECMA-262 §23.1.3.11): ToObject, LengthOfArrayLike, then for every present
/// index the mapper's result is flattened one level into a fresh array. This is
/// what a method call reaches when the receiver is not a plain array, e.g. a
/// Proxy over one (Solid's store drafts).
#[unsafe(no_mangle)]
#[allow(non_snake_case)] // mirrors the JS API surface
pub extern "C" fn js_arraylike_flatMap(recv: f64, cb: f64, this_arg: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_arg);
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // LengthOfArrayLike before IsCallable, as for the other callback methods.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall3::resolve(callable(cb_h.get_nanbox_f64()));
    // ArraySpeciesCreate(O, 0), then FlattenIntoArray with the mapper.
    let mut sink =
        unsafe { crate::array::species::SpeciesSink::new(&scope, recv_h.get_nanbox_f64(), 0) };
    for k in 0..len {
        if !al_has(recv_h.get_nanbox_f64(), k) {
            continue;
        }
        let v = al_get(recv_h.get_nanbox_f64(), k);
        let mapped = cb_site.call(
            callback_pointer(cb_h.get_nanbox_f64()),
            crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
            v,
            k as f64,
            recv_h.get_nanbox_f64(),
        );
        // The mapper's result is spread by one level when it is an Array.
        unsafe { flatten_element(&mut sink, mapped, 1) };
    }
    sink.finish()
}

/// FlattenIntoArray's step for one element (ECMA-262 §23.1.3.13.1): an Array
/// (IsArray: also an Array-subclass instance and a Proxy for one) is spread
/// while `depth > 0`, its present elements by HasProperty / Get; anything
/// else is defined at the sink's running index.
pub(super) unsafe fn flatten_element(
    sink: &mut crate::array::species::SpeciesSink<'_>,
    element: f64,
    depth: u32,
) {
    if depth == 0 || crate::value::js_is_truthy(crate::array::js_array_is_array(element)) == 0 {
        sink.push(element);
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(element);
    let len = al_length(source.get_nanbox_f64());
    for k in 0..len {
        if !al_has(source.get_nanbox_f64(), k) {
            continue;
        }
        let inner = al_get(source.get_nanbox_f64(), k);
        flatten_element(sink, inner, depth - 1);
    }
}

/// `Array.prototype.flat` (ECMA-262 §23.1.3.13) with the species resolution:
/// `ArraySpeciesCreate(O, 0)`, then FlattenIntoArray to `depth` levels.
/// `len` is the receiver's length, read before `depth` was converted.
pub(super) fn flat_with_species(receiver: f64, len: i64, depth: u32) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_h = scope.root_nanbox_f64(to_object(receiver));
    let mut sink =
        unsafe { crate::array::species::SpeciesSink::new(&scope, recv_h.get_nanbox_f64(), 0) };
    for k in 0..len {
        if !al_has(recv_h.get_nanbox_f64(), k) {
            continue;
        }
        let element = al_get(recv_h.get_nanbox_f64(), k);
        unsafe { flatten_element(&mut sink, element, depth) };
    }
    sink.finish()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_some(recv: f64, cb: f64, this_arg: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_arg);
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // Spec order: LengthOfArrayLike(O) is read *before* the IsCallable(cb)
    // check (ECMA-262 §23.1.3.*), so a `length` getter fires even when the
    // callback is missing/non-callable. Read `len` first, then validate `cb`.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall3::resolve(callable(cb_h.get_nanbox_f64()));
    for k in 0..len {
        if !al_has(recv_h.get_nanbox_f64(), k) {
            continue;
        }
        let v = al_get(recv_h.get_nanbox_f64(), k);
        let hit = cb_site.call(
            callback_pointer(cb_h.get_nanbox_f64()),
            crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
            v,
            k as f64,
            recv_h.get_nanbox_f64(),
        );
        if crate::value::js_is_truthy(hit) != 0 {
            return boxed_bool(true);
        }
    }
    boxed_bool(false)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_every(recv: f64, cb: f64, this_arg: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_arg);
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // Spec order: LengthOfArrayLike(O) is read *before* the IsCallable(cb)
    // check (ECMA-262 §23.1.3.*), so a `length` getter fires even when the
    // callback is missing/non-callable. Read `len` first, then validate `cb`.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall3::resolve(callable(cb_h.get_nanbox_f64()));
    for k in 0..len {
        if !al_has(recv_h.get_nanbox_f64(), k) {
            continue;
        }
        let v = al_get(recv_h.get_nanbox_f64(), k);
        let hit = cb_site.call(
            callback_pointer(cb_h.get_nanbox_f64()),
            crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
            v,
            k as f64,
            recv_h.get_nanbox_f64(),
        );
        if crate::value::js_is_truthy(hit) == 0 {
            return boxed_bool(false);
        }
    }
    boxed_bool(true)
}

// find / findIndex / findLast / findLastIndex do NOT skip holes (spec uses
// Get, treating absent as undefined).

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_find(recv: f64, cb: f64, this_arg: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_arg);
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // Spec order: LengthOfArrayLike(O) is read *before* the IsCallable(cb)
    // check (ECMA-262 §23.1.3.*), so a `length` getter fires even when the
    // callback is missing/non-callable. Read `len` first, then validate `cb`.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall3::resolve(callable(cb_h.get_nanbox_f64()));
    // `v` is read before the callback and returned after it — root it.
    let v_h = scope.root_nanbox_f64(undef());
    for k in 0..len {
        v_h.set_nanbox_f64(al_get(recv_h.get_nanbox_f64(), k));
        let hit = cb_site.call(
            callback_pointer(cb_h.get_nanbox_f64()),
            crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
            v_h.get_nanbox_f64(),
            k as f64,
            recv_h.get_nanbox_f64(),
        );
        if crate::value::js_is_truthy(hit) != 0 {
            return v_h.get_nanbox_f64();
        }
    }
    undef()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_findIndex(recv: f64, cb: f64, this_arg: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_arg);
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // Spec order: LengthOfArrayLike(O) is read *before* the IsCallable(cb)
    // check (ECMA-262 §23.1.3.*), so a `length` getter fires even when the
    // callback is missing/non-callable. Read `len` first, then validate `cb`.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall3::resolve(callable(cb_h.get_nanbox_f64()));
    for k in 0..len {
        let v = al_get(recv_h.get_nanbox_f64(), k);
        let hit = cb_site.call(
            callback_pointer(cb_h.get_nanbox_f64()),
            crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
            v,
            k as f64,
            recv_h.get_nanbox_f64(),
        );
        if crate::value::js_is_truthy(hit) != 0 {
            return k as f64;
        }
    }
    -1.0
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_findLast(recv: f64, cb: f64, this_arg: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_arg);
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // Spec order: LengthOfArrayLike(O) is read *before* the IsCallable(cb)
    // check (ECMA-262 §23.1.3.*), so a `length` getter fires even when the
    // callback is missing/non-callable. Read `len` first, then validate `cb`.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall3::resolve(callable(cb_h.get_nanbox_f64()));
    // `v` is read before the callback and returned after it — root it.
    let v_h = scope.root_nanbox_f64(undef());
    let mut k = len - 1;
    while k >= 0 {
        v_h.set_nanbox_f64(al_get(recv_h.get_nanbox_f64(), k));
        let hit = cb_site.call(
            callback_pointer(cb_h.get_nanbox_f64()),
            crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
            v_h.get_nanbox_f64(),
            k as f64,
            recv_h.get_nanbox_f64(),
        );
        if crate::value::js_is_truthy(hit) != 0 {
            return v_h.get_nanbox_f64();
        }
        k -= 1;
    }
    undef()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_findLastIndex(recv: f64, cb: f64, this_arg: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_h = scope.root_nanbox_f64(this_arg);
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // Spec order: LengthOfArrayLike(O) is read *before* the IsCallable(cb)
    // check (ECMA-262 §23.1.3.*), so a `length` getter fires even when the
    // callback is missing/non-callable. Read `len` first, then validate `cb`.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall3::resolve(callable(cb_h.get_nanbox_f64()));
    let mut k = len - 1;
    while k >= 0 {
        let v = al_get(recv_h.get_nanbox_f64(), k);
        let hit = cb_site.call(
            callback_pointer(cb_h.get_nanbox_f64()),
            crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
            v,
            k as f64,
            recv_h.get_nanbox_f64(),
        );
        if crate::value::js_is_truthy(hit) != 0 {
            return k as f64;
        }
        k -= 1;
    }
    -1.0
}

// ---------------------------------------------------------------------------
// reduce / reduceRight — accumulator, optional initial value.
// ---------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_reduce(recv: f64, cb: f64, has_init: i32, init: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // Spec order: LengthOfArrayLike(O) is read *before* the IsCallable(cb)
    // check (ECMA-262 §23.1.3.*), so a `length` getter fires even when the
    // callback is missing/non-callable. Read `len` first, then validate `cb`.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall4::resolve(callable(cb_h.get_nanbox_f64()));
    // The accumulator crosses every callback — keep it in a rooted handle.
    let acc_h = scope.root_nanbox_f64(init);
    let mut k = 0i64;
    if has_init == 0 {
        // Seed from the first present element.
        loop {
            if k >= len {
                super::generic_mutators::throw_reduce_empty();
            }
            if al_has(recv_h.get_nanbox_f64(), k) {
                acc_h.set_nanbox_f64(al_get(recv_h.get_nanbox_f64(), k));
                k += 1;
                break;
            }
            k += 1;
        }
    }
    while k < len {
        if al_has(recv_h.get_nanbox_f64(), k) {
            let v = al_get(recv_h.get_nanbox_f64(), k);
            acc_h.set_nanbox_f64(cb_site.call(
                callback_pointer(cb_h.get_nanbox_f64()),
                crate::closure::plain_call_receiver(),
                acc_h.get_nanbox_f64(),
                v,
                k as f64,
                recv_h.get_nanbox_f64(),
            ));
        }
        k += 1;
    }
    acc_h.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_reduceRight(recv: f64, cb: f64, has_init: i32, init: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cb_h = scope.root_nanbox_f64(cb);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    // Spec order: LengthOfArrayLike(O) is read *before* the IsCallable(cb)
    // check (ECMA-262 §23.1.3.*), so a `length` getter fires even when the
    // callback is missing/non-callable. Read `len` first, then validate `cb`.
    let len = al_length(recv_h.get_nanbox_f64());
    let cb_site = crate::closure::DirectCall4::resolve(callable(cb_h.get_nanbox_f64()));
    // The accumulator crosses every callback — keep it in a rooted handle.
    let acc_h = scope.root_nanbox_f64(init);
    let mut k = len - 1;
    if has_init == 0 {
        loop {
            if k < 0 {
                super::generic_mutators::throw_reduce_empty();
            }
            if al_has(recv_h.get_nanbox_f64(), k) {
                acc_h.set_nanbox_f64(al_get(recv_h.get_nanbox_f64(), k));
                k -= 1;
                break;
            }
            k -= 1;
        }
    }
    while k >= 0 {
        if al_has(recv_h.get_nanbox_f64(), k) {
            let v = al_get(recv_h.get_nanbox_f64(), k);
            acc_h.set_nanbox_f64(cb_site.call(
                callback_pointer(cb_h.get_nanbox_f64()),
                crate::closure::plain_call_receiver(),
                acc_h.get_nanbox_f64(),
                v,
                k as f64,
                recv_h.get_nanbox_f64(),
            ));
        }
        k -= 1;
    }
    acc_h.get_nanbox_f64()
}

// ---------------------------------------------------------------------------
// Search methods.
// ---------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_indexOf(recv: f64, value: f64, from: f64, has_from: i32) -> f64 {
    // `from`'s conversion and every indexed read can run code that collects.
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = scope.root_args(&[value, from]);
    let recv = scope.root_nanbox_f64(to_object(recv));
    let len = al_length(recv.get_nanbox_f64());
    if len == 0 {
        return -1.0;
    }
    // ToIntegerOrInfinity(fromIndex), clamped.
    let mut start = if has_from == 0 {
        0
    } else {
        let n = crate::array::search::from_index_to_integer(args.at(1));
        if n >= len as f64 {
            return -1.0;
        } else if n >= 0.0 {
            n as i64
        } else if n >= -(len as f64) {
            len + n as i64
        } else {
            0
        }
    };
    if start < 0 {
        start = 0;
    }
    for k in start..len {
        if !al_has(recv.get_nanbox_f64(), k) {
            continue;
        }
        let v = al_get(recv.get_nanbox_f64(), k);
        if crate::value::js_jsvalue_equals(v, args.at(0)) == 1 {
            return k as f64;
        }
    }
    -1.0
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_lastIndexOf(recv: f64, value: f64, from: f64, has_from: i32) -> f64 {
    // `from`'s conversion and every indexed read can run code that collects.
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = scope.root_args(&[value, from]);
    let recv = scope.root_nanbox_f64(to_object(recv));
    let len = al_length(recv.get_nanbox_f64());
    if len == 0 {
        return -1.0;
    }
    let mut start = if has_from == 0 {
        len - 1
    } else {
        let n = crate::array::search::from_index_to_integer(args.at(1));
        if n >= 0.0 {
            (n as i64).min(len - 1)
        } else if n >= -(len as f64) {
            len + n as i64
        } else {
            return -1.0;
        }
    };
    while start >= 0 {
        if al_has(recv.get_nanbox_f64(), start) {
            let v = al_get(recv.get_nanbox_f64(), start);
            if crate::value::js_jsvalue_equals(v, args.at(0)) == 1 {
                return start as f64;
            }
        }
        start -= 1;
    }
    -1.0
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_includes(recv: f64, value: f64, from: f64, has_from: i32) -> f64 {
    // `from`'s conversion and every indexed read can run code that collects.
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = scope.root_args(&[value, from]);
    let recv = scope.root_nanbox_f64(to_object(recv));
    let len = al_length(recv.get_nanbox_f64());
    if len == 0 {
        return boxed_bool(false);
    }
    let mut start = if has_from == 0 {
        0
    } else {
        let n = crate::array::search::from_index_to_integer(args.at(1));
        if n >= len as f64 {
            return boxed_bool(false);
        } else if n >= 0.0 {
            n as i64
        } else if n >= -(len as f64) {
            len + n as i64
        } else {
            0
        }
    };
    if start < 0 {
        start = 0;
    }
    // includes does NOT skip holes — absent indices read as undefined.
    for k in start..len {
        let v = al_get(recv.get_nanbox_f64(), k);
        if crate::value::js_jsvalue_same_value_zero(v, args.at(0)) == 1 {
            return boxed_bool(true);
        }
    }
    boxed_bool(false)
}

// ---------------------------------------------------------------------------
// at / join / slice — no callback identity concerns. Join materialises its
// receiver; slice copies only its selected interval so oversized array-like
// lengths can be validated before allocation or indexed reads.
// ---------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_at(recv: f64, index: f64) -> f64 {
    // Boxing the receiver, its `length` getter and the index's `valueOf` can
    // each collect: both operands are read from their roots after them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let index_h = scope.root_nanbox_f64(index);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    let len = al_length(recv_h.get_nanbox_f64());
    let relative = crate::builtins::js_to_integer_or_infinity(index_h.get_nanbox_f64());
    let k = if relative < 0.0 {
        len as f64 + relative
    } else {
        relative
    };
    if k < 0.0 || k >= len as f64 {
        return undef();
    }
    al_get(recv_h.get_nanbox_f64(), k as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_join(recv: f64, sep: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let sep = scope.root_nanbox_f64(sep);
    let recv = scope.root_nanbox_f64(to_object(recv));
    let len = al_length(recv.get_nanbox_f64());
    let joined = super::join::join_array_like(recv, len, sep.get_nanbox_f64(), |index| {
        al_get(recv.get_nanbox_f64(), index)
    });
    f64::from_bits(JSValue::string_ptr(joined).bits())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_slice(
    recv: f64,
    start: f64,
    has_start: i32,
    end: f64,
    has_end: i32,
) -> f64 {
    // Boxing the receiver, its `length` getter and each index's `valueOf` can
    // collect: every operand is read from its root after them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let start_h = scope.root_nanbox_f64(start);
    let end_h = scope.root_nanbox_f64(end);
    let recv_h = scope.root_nanbox_f64(to_object(recv));
    let len = al_length(recv_h.get_nanbox_f64());
    let s = if has_start == 0 {
        0
    } else {
        relative_index(start_h.get_nanbox_f64(), len)
    };
    // ECMA-262 §23.1.3.25 step 4: an `end` of `undefined` (whether omitted OR
    // passed explicitly, e.g. `Array.prototype.slice.call(arr, 1, undefined)`)
    // means "to the end" (relativeEnd = len). Only a present, non-undefined
    // `end` is run through ToIntegerOrInfinity, which maps `undefined` to 0.
    let e = if has_end == 0 || end.to_bits() == crate::value::TAG_UNDEFINED {
        len
    } else {
        relative_index(end_h.get_nanbox_f64(), len)
    };
    let count = e.saturating_sub(s);

    // ArraySpeciesCreate(O, count) ultimately performs ArrayCreate(count),
    // which rejects lengths above the Array index limit before consulting any
    // source index. Do not narrow the result length to u32 (or materialise the
    // entire receiver) first: an array-like may legitimately have a ToLength
    // value up to 2^53 - 1. (test262 slice/*-invalid-len)
    if count > u32::MAX as i64 {
        crate::array::array_length_range_error();
    }

    let (result, result_is_plain) = unsafe {
        super::species::array_species_create(recv_h.get_nanbox_f64(), count.max(0) as usize)
    };
    let result_h = scope.root_nanbox_f64(result);
    // A species constructor's result ends with Set(A, "length", count, true);
    // the default arm's plain array was created with that length.
    let finish = |result_h: &crate::gc::RuntimeHandle<'_>| -> f64 {
        if !result_is_plain {
            unsafe {
                super::species::species_result_set_length(
                    result_h.get_nanbox_f64(),
                    count.max(0) as usize,
                );
            }
        }
        result_h.get_nanbox_f64()
    };
    // A plain object that owns and inherits no indexed property has no element
    // in any range: the species result is already `count` holes.
    let recv_bits = JSValue::from_bits(recv_h.get_nanbox_f64().to_bits());
    if recv_bits.is_pointer()
        && unsafe {
            crate::array::arraylike_has_no_indexed_properties(
                recv_bits.as_pointer::<crate::object::ObjectHeader>(),
            )
        }
    {
        return finish(&result_h);
    }
    let value_h = scope.root_nanbox_f64(undef());
    for n in 0..count {
        let k = s + n;
        if !al_has(recv_h.get_nanbox_f64(), k) {
            continue; // preserve holes
        }
        value_h.set_nanbox_f64(al_get(recv_h.get_nanbox_f64(), k));
        unsafe {
            if result_is_plain {
                super::js_array_set_f64(
                    crate::value::js_nanbox_get_pointer(result_h.get_nanbox_f64())
                        as *mut ArrayHeader,
                    n as u32,
                    value_h.get_nanbox_f64(),
                );
            } else {
                super::species::species_result_define(
                    result_h.get_nanbox_f64(),
                    n as usize,
                    value_h.get_nanbox_f64(),
                );
            }
        }
    }
    finish(&result_h)
}

/// A relative index argument (`slice` / `splice` / `toSpliced` / `fill`) as
/// an absolute index: `ToIntegerOrInfinity(value)`, a negative result counted
/// from the end, clamped to `[0, len]`. The conversion runs an object's
/// `valueOf` and throws for a Symbol or a BigInt, so a caller reads its
/// receiver and its other operands from their roots afterwards.
pub(super) fn relative_index(value: f64, len: i64) -> i64 {
    let relative = crate::builtins::js_to_integer_or_infinity(value);
    if relative < 0.0 {
        (len as f64 + relative).max(0.0) as i64
    } else {
        relative.min(len as f64) as i64
    }
}

// Keep the generic entry points anchored against dead-strip in the default
// (codegen-only reference) compile path.
// Keep the generic entry points anchored against dead-strip in the default
// (codegen-only reference) compile path (see #3320 — `#[unsafe(no_mangle)]` alone is
// not enough once the bitcode is re-linked).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAYLIKE_CB: [extern "C" fn(f64, f64, f64) -> f64; 9] = [
    js_arraylike_forEach,
    js_arraylike_map,
    js_arraylike_filter,
    js_arraylike_some,
    js_arraylike_every,
    js_arraylike_find,
    js_arraylike_findIndex,
    js_arraylike_findLast,
    js_arraylike_findLastIndex,
];
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAYLIKE_REDUCE: [extern "C" fn(f64, f64, i32, f64) -> f64; 2] =
    [js_arraylike_reduce, js_arraylike_reduceRight];
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAYLIKE_SEARCH: [extern "C" fn(f64, f64, f64, i32) -> f64; 3] = [
    js_arraylike_indexOf,
    js_arraylike_lastIndexOf,
    js_arraylike_includes,
];
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAYLIKE_AT: extern "C" fn(f64, f64) -> f64 = js_arraylike_at;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAYLIKE_JOIN: extern "C" fn(f64, f64) -> f64 = js_arraylike_join;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAYLIKE_SLICE: extern "C" fn(f64, f64, i32, f64, i32) -> f64 = js_arraylike_slice;

/// A receiver that reached a dense `ArrayHeader` entry point but is actually
/// a plain object/closure at runtime (a variable whose static type was
/// inferred `Array` and later reassigned — `var x = [1, 0]; … x = {0:1,1:0};
/// x.sort()`, test262 sort/S15.4.4.11_A6_T2 #5, splice/S15.4.4.12_A4_T1 #7).
/// Returns it NaN-boxed for the generic engine, or `None` for real arrays.
pub(crate) fn non_array_object_receiver(arr: *const ArrayHeader) -> Option<f64> {
    if let Some(proxy) = array_ptr_as_proxy(arr) {
        return Some(proxy);
    }
    let raw = arr as usize;
    if raw < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    if !crate::value::addr_class::is_above_handle_band(raw)
        || !crate::object::is_valid_obj_ptr(raw as *const u8)
    {
        return None;
    }
    let obj_type = unsafe {
        let hdr = (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        (*hdr).obj_type
    };
    if crate::gc_type_is_object!(obj_type) || obj_type == crate::gc::GC_TYPE_CLOSURE {
        Some(f64::from_bits(JSValue::pointer(raw as *const u8).bits()))
    } else {
        None
    }
}

/// If `arr` points to a *plain* object (an object literal — `GC_TYPE_OBJECT`
/// with `class_id == 0` or an anonymous shape id), return it NaN-boxed as a
/// receiver value, else `None`. Used by the dense `Array.prototype` mutator
/// entry points to detect a borrowed array-like receiver (`obj.pop =
/// Array.prototype.pop; obj.pop()`, whose thunk calls the dense helper with the
/// object pointer) and route it to the spec-generic engine. Real arrays / typed
/// arrays / buffers / class instances return `None` and keep the dense path.
pub fn plain_object_value(arr: *const ArrayHeader) -> Option<f64> {
    let recv = f64::from_bits(JSValue::pointer(arr as *const u8).bits());
    if !matches!(classify_pointer(recv), Some(PtrKind::Object)) {
        return None;
    }
    let class_id = crate::object::js_object_get_class_id(arr as *const crate::object::ObjectHeader);
    if class_id != 0
        && !unsafe {
            crate::object::shapes::object_is_plain_record(arr as *const crate::object::ObjectHeader)
        }
        && !super::subclass::is_array_subclass_class_id(class_id)
    {
        return None;
    }
    Some(recv)
}

/// Walk the receiver's [[Prototype]] chain looking for a *real array* link —
/// the `function foo() {}; foo.prototype = new Array(1, 2, 3); new foo()`
/// shape (test262 filter/15.4.4.20-6-*, some/15.4.4.17-8-*). Such a receiver
/// inherits `Array.prototype` methods through the array, so the generic
/// engine must serve them; a plain `{}` (no array on the chain) keeps the
/// normal "not a function" behavior.
fn proto_chain_contains_real_array(obj_ptr: usize) -> bool {
    let mut cur = obj_ptr;
    for _ in 0..64 {
        let proto_bits = match crate::object::prototype_chain::object_static_prototype(cur) {
            Some(bits) => bits,
            None => match unsafe {
                crate::object::prototype_chain::default_object_prototype_for_owner(cur)
            } {
                Some(bits) => bits,
                None => return false,
            },
        };
        if proto_bits == TAG_NULL {
            return false;
        }
        let t16 = proto_bits >> 48;
        let next = if t16 == 0x7FFD {
            (proto_bits & 0x0000_FFFF_FFFF_FFFF) as usize
        } else if t16 == 0 && proto_bits > 0x10000 {
            proto_bits as usize
        } else {
            return false;
        };
        if next == cur {
            return false;
        }
        let next_val = f64::from_bits(crate::value::js_nanbox_pointer(next as i64).to_bits());
        if !as_real_array(next_val).is_null() {
            return true;
        }
        cur = next;
    }
    false
}

/// Dynamic-dispatch hook: a plain-object receiver whose prototype chain
/// contains a real array inherits the `Array.prototype` methods through it.
/// Routes the generic-engine methods; returns `None` for receivers with an
/// own user method of this name, no array on the chain, or unsupported names.
pub fn try_array_proto_chain_method(
    object: f64,
    method: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    if !matches!(classify_pointer(object), Some(PtrKind::Object)) {
        return None;
    }
    let raw = (object.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *const crate::object::ObjectHeader;
    let key = crate::string::js_string_from_bytes(method.as_ptr(), method.len() as u32);
    let own = crate::object::js_object_get_field_by_name_f64(raw, key);
    if matches!(classify_own_slot(own, method), OwnSlot::UserMethod) {
        return None;
    }
    if !proto_chain_contains_real_array(raw as usize) {
        return None;
    }
    dispatch_arraylike_read_method(object, method, args_ptr, args_len)
}

/// Dispatch a non-mutating generic `Array.prototype` method (the spec-generic
/// engine over `[[Get]]`/`length`) on an arbitrary array-like receiver.
/// Returns `None` for an unsupported method name. The receiver may be a plain
/// object, a Proxy (#5196), etc. — `al_get`/`al_length` route element reads
/// through the receiver's `[[Get]]` (so proxy `get` traps fire). Callers are
/// responsible for any receiver/own-property gating they need.
pub fn dispatch_arraylike_read_method(
    object: f64,
    method: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let a = |i: usize| arg_at(args_ptr, args_len, i);
    let has = |i: usize| (args_len > i) as i32;
    Some(match method {
        "forEach" => js_arraylike_forEach(object, a(0), a(1)),
        "map" => js_arraylike_map(object, a(0), a(1)),
        "filter" => js_arraylike_filter(object, a(0), a(1)),
        "some" => js_arraylike_some(object, a(0), a(1)),
        "every" => js_arraylike_every(object, a(0), a(1)),
        "find" => js_arraylike_find(object, a(0), a(1)),
        "findIndex" => js_arraylike_findIndex(object, a(0), a(1)),
        "findLast" => js_arraylike_findLast(object, a(0), a(1)),
        "findLastIndex" => js_arraylike_findLastIndex(object, a(0), a(1)),
        "reduce" => js_arraylike_reduce(object, a(0), has(1), a(1)),
        "reduceRight" => js_arraylike_reduceRight(object, a(0), has(1), a(1)),
        "indexOf" => js_arraylike_indexOf(object, a(0), a(1), has(1)),
        "lastIndexOf" => js_arraylike_lastIndexOf(object, a(0), a(1), has(1)),
        "includes" => js_arraylike_includes(object, a(0), a(1), has(1)),
        "at" => js_arraylike_at(object, a(0)),
        "join" => js_arraylike_join(object, a(0)),
        "slice" => js_arraylike_slice(object, a(0), has(0), a(1), has(1)),
        "sort" => js_arraylike_sort(object, a(0)),
        "concat" => js_arraylike_concat(object, args_ptr, args_len as i32),
        "flatMap" => js_arraylike_flatMap(object, a(0), a(1)),
        "flat" => super::flat_clone::js_arraylike_flat(object, a(0)),
        "toReversed" => super::generic_copy::js_arraylike_toReversed(object),
        "toSorted" => super::generic_copy::js_arraylike_toSorted(object, a(0)),
        "toSpliced" => super::generic_copy::js_arraylike_toSpliced(object, args_ptr, args_len),
        "with" => super::generic_copy::js_arraylike_with(object, a(0), a(1)),
        "keys" => super::iter_object::array_keys_iter(object),
        "entries" => super::iter_object::array_entries_iter(object),
        "values" => super::iter_object::array_values_iter(object),
        _ => return None,
    })
}

/// Run a generic `Array.prototype` mutator on `recv` for the reified prototype
/// method thunks (`Array.prototype.pop`, etc.). A real-array receiver routes to
/// the dense helpers; a plain array-like object routes to the spec-generic
/// engine; any other receiver yields `undefined`. `recv` is the call-site
/// `this` (the receiver parameter) the thunk read.
pub fn array_proto_mutator(recv: f64, method: &str, args_ptr: *const f64, args_len: usize) -> f64 {
    let (arr, kind) = as_real_array_with_kind(recv);
    if !arr.is_null() {
        return unsafe { real_array_mutator(arr, method, args_ptr, args_len) };
    }
    // Arrays already are objects. Only the non-array branch needs boxing;
    // its classification above also distinguishes Symbols without a reread.
    let recv = array_receiver(recv, kind);
    run_object_mutator(recv, method, args_ptr, args_len).unwrap_or_else(undef)
}

#[inline]
fn arg_or_undef(args_ptr: *const f64, args_len: usize, i: usize) -> f64 {
    if i < args_len && !args_ptr.is_null() {
        unsafe { *args_ptr.add(i) }
    } else {
        undef()
    }
}

/// Dense-array branch of [`array_proto_mutator`]. Reuses the existing dense
/// runtime helpers (matching the `js_native_call_method` array arms).
pub(super) unsafe fn real_array_mutator(
    arr: *mut ArrayHeader,
    method: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    match method {
        "pop" => crate::array::js_array_pop_f64(arr),
        "shift" => crate::array::js_array_shift_f64(arr),
        // `js_array_reverse` returns the receiver read back after any collection.
        "reverse" => nanbox_arr(crate::array::js_array_reverse(arr)),
        "push" => {
            // Spec §23.1.3.21 step 6 calls Set(O,"length",…) even with 0 args,
            // so frozen / non-writable-length throws regardless of arg count.
            crate::array::push_guard(arr, args_len as u32);
            // Each push can collect: read the arguments from roots, not from
            // the raw buffer.
            let scope = crate::gc::RuntimeHandleScope::new();
            let args = super::generic_object::root_args(&scope, args_ptr, args_len);
            let mut a = arr;
            for arg in &args {
                a = crate::array::js_array_push_f64_spec(a, arg.get_nanbox_f64());
            }
            crate::array::js_array_length(a) as f64
        }
        "unshift" => {
            // Route everything through js_array_unshift_variadic so the
            // frozen / non-writable-length guards fire even for 0-arg calls.
            let count = if args_ptr.is_null() { 0 } else { args_len };
            let r = crate::array::js_array_unshift_variadic(arr, args_ptr, count as u32);
            crate::array::js_array_length(r) as f64
        }
        "sort" => {
            let cmp =
                crate::array::js_validate_array_comparator(arg_or_undef(args_ptr, args_len, 0))
                    as *const ClosureHeader;
            nanbox_arr(crate::array::js_array_sort_with_comparator(arr, cmp))
        }
        "concat" => {
            let count = if args_ptr.is_null() {
                0
            } else {
                args_len as i32
            };
            nanbox_arr(crate::array::js_array_concat_variadic(arr, args_ptr, count))
        }
        "splice" => {
            if let Some(result) =
                crate::array::splice_with_object_operand(nanbox_arr(arr), args_ptr, args_len)
            {
                return result;
            }
            // ToIntegerOrInfinity with i32 clamping: NaN → 0, +Infinity →
            // i32::MAX (clamps to len downstream), -Infinity → i32::MIN
            // (relative-from-end clamps to 0). The old `is_infinite() → 0`
            // made `splice(Infinity, 3)` delete from the front (test262
            // splice/S15.4.4.12_A2.1_T3).
            let arg_i32 = |i: usize| -> i32 {
                crate::array::js_array_splice_delete_count(arg_or_undef(args_ptr, args_len, i))
            };
            let start = if args_len >= 1 { arg_i32(0) } else { 0 };
            let delete_count = if args_len == 0 {
                0
            } else if args_len == 1 {
                i32::MAX
            } else {
                arg_i32(1)
            };
            let items: Vec<f64> = if args_len > 2 && !args_ptr.is_null() {
                std::slice::from_raw_parts(args_ptr.add(2), args_len - 2).to_vec()
            } else {
                Vec::new()
            };
            let items_ptr = if items.is_empty() {
                ptr::null()
            } else {
                items.as_ptr()
            };
            let mut out_arr: *mut ArrayHeader = ptr::null_mut();
            let deleted = crate::array::js_array_splice(
                arr,
                start,
                delete_count,
                items_ptr,
                items.len() as u32,
                &mut out_arr,
            );
            nanbox_arr(deleted)
        }
        _ => undef(),
    }
}

/// Classify the own `method_name` slot of an array-like receiver: `Absent`
/// (no callable), `UserMethod` (a genuine user closure/function), or
/// `BorrowedBuiltin` (a `BOUND_METHOD` closure — `obj.pop = Array.prototype.pop`).
/// Only `Absent` and `BorrowedBuiltin` route to the generic engine; a borrowed
/// builtin, dispatched normally, binds the wrong receiver (its captured
/// `Array.prototype`) and loops, so the engine must run on the real receiver.
enum OwnSlot {
    Absent,
    UserMethod,
    BorrowedBuiltin,
}

fn classify_own_slot(v: f64, method: &str) -> OwnSlot {
    let jv = JSValue::from_bits(v.to_bits());
    if !jv.is_pointer() {
        return OwnSlot::Absent;
    }
    let c = jv.as_pointer::<ClosureHeader>();
    if c.is_null() {
        return OwnSlot::Absent;
    }
    let fp = crate::closure::get_valid_func_ptr(c);
    if fp.is_null() {
        return OwnSlot::Absent;
    }
    if fp == crate::closure::BOUND_METHOD_FUNC_PTR {
        // Native exports share the bound-method sentinel with borrowed
        // Array methods. Their captured namespace owns the implementation:
        // Buffer.concat must never become Array.prototype.concat (#11618).
        if unsafe { crate::closure::real_capture_count((*c).capture_count) } >= 3 {
            let receiver = crate::closure::js_closure_get_capture_f64(c, 0);
            let receiver = JSValue::from_bits(receiver.to_bits());
            if receiver.is_pointer()
                && crate::object::js_object_get_class_id(receiver.as_pointer())
                    == crate::object::native_module::NATIVE_MODULE_CLASS_ID
            {
                return OwnSlot::UserMethod;
            }
        }
        return OwnSlot::BorrowedBuiltin;
    }
    // A raw built-in prototype-method closure (`{ splice:
    // Array.prototype.splice }` stores the thunk itself, not a bound
    // reification) must also run the generic engine on THIS receiver —
    // dispatching it as a user method loses the receiver entirely
    // (test262 splice/S15.4.4.12_A6.1_T3).
    //
    // #5902: but "a non-constructable builtin closure" is NOT the same claim as
    // "a borrowed *Array* builtin". Every builtin prototype method answers that
    // test, so `obj.concat = String.prototype.concat` was misclassified and ran
    // the ARRAY algorithm — `[obj, "two", undefined]` instead of
    // `"onetwoundefined"` (test262 concat/S15.5.4.6_A4_T1), even though the
    // equivalent `String.prototype.concat.call(obj, …)` was already correct.
    // Require the slot to hold the actual `Array.prototype[method]`; anything
    // else is a foreign builtin that must reach its own reflective thunk via
    // the normal dispatch, which binds `this` to the receiver.
    if crate::object::native_module::builtin_closure_is_native_non_constructor_value(v)
        && crate::object::is_array_prototype_method_value(v, method)
    {
        return OwnSlot::BorrowedBuiltin;
    }
    OwnSlot::UserMethod
}

/// True when `object` owns a user method (an own callable field, not a borrowed
/// builtin) named `method`, so an array-like read/iterate fast path must defer
/// to it rather than hijack the name. Mirrors the own-slot gate that
/// [`try_object_arraylike_mutator`] applies to the mutating family, for callers
/// (the Array-subclass read arm) that reach `dispatch_arraylike_read_method`
/// directly.
pub(crate) fn object_owns_user_method(object: f64, method: &str) -> bool {
    let raw = (object.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *const crate::object::ObjectHeader;
    let key = crate::string::js_string_from_bytes(method.as_ptr(), method.len() as u32);
    let own = crate::object::js_object_get_field_by_name_f64(raw, key);
    value_is_own_user_method(own, method)
}

/// [`object_owns_user_method`]'s classification of a value the caller has
/// ALREADY read, so an own accessor's getter is not run a second time.
pub(crate) fn value_is_own_user_method(value: f64, method: &str) -> bool {
    matches!(classify_own_slot(value, method), OwnSlot::UserMethod)
}

/// Dispatch a generic `Array.prototype` mutator over an array-like receiver.
///
/// Returns `Some(result)` only when `object` is a plain heap object / closure
/// (classified `Object`) — i.e. NOT a real array, typed array, buffer, exotic
/// cell, or primitive — so the dense real-array fast paths in
/// `js_native_call_method` keep their existing behavior. The caller routes
/// `pop` / `shift` / `push` / `unshift` / `reverse` / `splice` here before the
/// dense array arms that would otherwise read the object as an `ArrayHeader`.
///
/// A `class X extends Array` instance (see [`super::subclass`]) is also admitted
/// by the relaxed guard below, so its inherited mutators run on the object.
pub fn try_object_arraylike_mutator(
    object: f64,
    method: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    if !matches!(classify_pointer(object), Some(PtrKind::Object)) {
        return None;
    }
    // Restrict to *plain* objects — object literals (`class_id == 0` or an
    // anonymous shape id). A real user class instance (`class Stack { push(){…} }`)
    // owns a registered class id; hijacking its same-named method would be a
    // regression, so leave those to the normal vtable dispatch.
    let raw = (object.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *const crate::object::ObjectHeader;
    let class_id = crate::object::js_object_get_class_id(raw);
    if class_id != 0
        && !unsafe { crate::object::shapes::object_is_plain_record(raw) }
        && !super::subclass::is_array_subclass_class_id(class_id)
    {
        return None;
    }
    // Fire the generic engine when the own `method_name` slot is absent (the
    // `Array.prototype.<m>.call(obj, …)` borrow, dispatched by name) or holds a
    // borrowed builtin method (`obj.pop = Array.prototype.pop`, whose normal
    // dispatch binds its captured `Array.prototype` and loops). A genuine user
    // method (`{ push(x) {…} }`) is left to the normal dispatch.
    let key = crate::string::js_string_from_bytes(method.as_ptr(), method.len() as u32);
    let own = crate::object::js_object_get_field_by_name_f64(raw, key);
    match classify_own_slot(own, method) {
        OwnSlot::UserMethod => return None,
        OwnSlot::BorrowedBuiltin => {}
        // No method of the name on the object or its chain (the read above
        // is the chain's `Get`). `obj.push(v)` is `Call(Get(obj, "push"), obj,
        // [v])`: the array algorithm runs only when that `Get` selects
        // `Array.prototype`'s method, which an Array subclass instance and an
        // object with a real array on its chain inherit without holding it
        // as a property. Any other object (`{ length: 0 }.push(7)`:
        // TypeError) is left to the ordinary dispatch.
        OwnSlot::Absent => {
            if !super::subclass::is_array_subclass_class_id(class_id)
                && !proto_chain_contains_real_array(raw as usize)
            {
                return None;
            }
        }
    }
    run_object_mutator(object, method, args_ptr, args_len)
}

/// Run a borrowed `Array.prototype` mutator over an ordinary object,
/// including class instances, functions and Proxies. Proxy receivers share
/// the trap-routed algorithms with the prototype thunks. Unlike [`try_object_arraylike_mutator`], this applies no class or own
/// property gate: callers have established that the array algorithm must run.
pub fn run_object_mutator(
    recv: f64,
    method: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    match classify_pointer(recv) {
        Some(PtrKind::Proxy) => {
            if let Some(result) =
                super::push_pop::proxy_array_mutator(recv, method, args_ptr, args_len)
            {
                return Some(result);
            }
        }
        Some(PtrKind::Object | PtrKind::ExpandoExotic(_)) => {}
        _ => return None,
    }
    let result = match method {
        "pop" => object_pop(recv),
        "shift" => object_shift(recv),
        "push" => object_push(recv, args_ptr, args_len),
        "unshift" => object_unshift(recv, args_ptr, args_len),
        "reverse" => object_reverse(recv),
        "splice" => object_splice(recv, args_ptr, args_len),
        "sort" => {
            let cmp = crate::array::js_validate_array_comparator(arg_at(args_ptr, args_len, 0))
                as *const ClosureHeader;
            object_sort(recv, cmp)
        }
        "concat" => object_concat(recv, args_ptr, args_len),
        _ => return None,
    };
    Some(result)
}

#[cfg(test)]
mod class_mutator_tests;

#[cfg(test)]
mod receiver_tests {
    use super::*;

    #[test]
    fn array_receiver_boxes_both_known_and_unclassified_symbols() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let symbol = unsafe { crate::symbol::js_symbol_new_empty() };
        for kind in [None, Some(crate::gc::GC_TYPE_SYMBOL)] {
            let boxed = array_receiver(symbol, kind);
            let (_, payload) = crate::builtins::boxed_primitive_payload(boxed)
                .expect("ToObject must produce a primitive wrapper");
            assert_eq!(payload.to_bits(), symbol.to_bits());
            assert_eq!(
                crate::builtins::boxed_primitive_to_string_tag(boxed),
                Some("Symbol")
            );
            assert_ne!(boxed.to_bits(), symbol.to_bits());
            assert_eq!(al_length(boxed), 0);
        }
    }

    #[test]
    fn array_receiver_reuses_the_callers_object_kind_without_a_header_load() {
        // The kind is already proven by the caller. This address is never
        // dereferenced: reclassifying it would read unmapped memory.
        let object =
            crate::value::js_nanbox_pointer(crate::value::addr_class::HANDLE_BAND_MAX as i64);
        for kind in [crate::gc::GC_TYPE_OBJECT, crate::gc::GC_TYPE_ARRAY] {
            assert_eq!(
                array_receiver(object, Some(kind)).to_bits(),
                object.to_bits()
            );
        }
    }
}
