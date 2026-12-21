//! Arithmetic / comparison / `typeof` JSValue operations.
//!
//! Split out of the original monolithic `builtins.rs` (#topic: split-large-files).
//! Covers the FFI helpers the codegen lowers binary operators to (`js_add`,
//! `js_sub`, `js_mul`, `js_div`, `js_mod`, `js_eq`/`loose_eq`, `js_lt`/`le`/
//! `gt`/`ge`) plus `js_value_typeof` (cached typeof-string returns).

use super::*;

// Arithmetic operations on JSValue (with type coercion)

#[unsafe(no_mangle)]
pub extern "C" fn js_add(a: JSValue, b: JSValue) -> JSValue {
    // For MVP, just handle number + number
    JSValue::number(a.to_number() + b.to_number())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_sub(a: JSValue, b: JSValue) -> JSValue {
    JSValue::number(a.to_number() - b.to_number())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_mul(a: JSValue, b: JSValue) -> JSValue {
    JSValue::number(a.to_number() * b.to_number())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_div(a: JSValue, b: JSValue) -> JSValue {
    JSValue::number(a.to_number() / b.to_number())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_mod(a: JSValue, b: JSValue) -> JSValue {
    JSValue::number(a.to_number() % b.to_number())
}

// Comparison operations

crate::cteval!(pure);
#[unsafe(no_mangle)]
pub extern "C" fn js_eq(a: JSValue, b: JSValue) -> JSValue {
    // Delegate to the SSO-aware strict-equality entry in value.rs,
    // which already handles cross-representation string compares
    // (heap STRING_TAG + inline SHORT_STRING_TAG, in any order) plus
    // BigInt-by-value, INT32-vs-f64, and the negative-zero / NaN
    // edge cases. The previous implementation was bit-equality with
    // a number-only special case — `JSON.parse(...).foo === "perry"`
    // returned `false` because the JSON parser emits SSO for ≤ 5-byte
    // strings while `"perry"` literals are interned to heap strings,
    // and the bits diverge across representations even when the text
    // is identical.
    let result =
        crate::value::js_jsvalue_equals(f64::from_bits(a.bits()), f64::from_bits(b.bits()));
    JSValue::bool(result != 0)
}

/// Whether `v` has ECMAScript Type Object (not a primitive). True for plain
/// objects, arrays, functions, Dates and boxed primitive wrappers; false for
/// Symbols (which are NaN-boxed pointers but are primitives) and for the
/// native-handle id-space (sockets, zlib streams, … — see
/// `value::addr_class`) which must not be dereferenced as heap objects in a
/// coercion path.
fn eq_is_object(v: JSValue) -> bool {
    js_value_is_object(f64::from_bits(v.bits()))
}

/// JS abstract equality (==). Implements the coercion rules:
/// - Same type: use strict equality
/// - null == undefined: true
/// - number == string: coerce string to number
/// - boolean == anything: coerce boolean to number, recurse
/// - string == number: coerce string to number
#[unsafe(no_mangle)]
pub extern "C" fn js_loose_eq(a: JSValue, b: JSValue) -> JSValue {
    // Normalize raw module-slot object pointers (top16 == 0) to their
    // POINTER_TAG'd form so reference equality sees one representation.
    let a = JSValue::from_bits(crate::value::equality::normalize_raw_object_bits(a.bits()));
    let b = JSValue::from_bits(crate::value::equality::normalize_raw_object_bits(b.bits()));
    // Both numbers FIRST: IEEE 754 equality correctly handles NaN!=NaN
    // (NaN has well-defined bits, so the later same-bits fast path
    // would otherwise incorrectly return true for NaN==NaN). Also
    // handles +0 == -0 correctly (different bits, IEEE 754 says equal).
    if a.is_number() && b.is_number() {
        return JSValue::bool(a.as_number() == b.as_number());
    }
    // Same bits → always equal (handles null==null, undefined==undefined,
    // identical pointers, identical SSO encodings, etc.)
    if a.bits() == b.bits() {
        return JSValue::bool(true);
    }
    // null == undefined (and vice versa)
    if (a.is_null() && b.is_undefined()) || (a.is_undefined() && b.is_null()) {
        return JSValue::bool(true);
    }
    // null/undefined != anything else
    if a.is_null() || a.is_undefined() || b.is_null() || b.is_undefined() {
        return JSValue::bool(false);
    }
    // Object == Object → reference equality (ES2024 §7.2.15 step 1, same Type).
    // Distinct object identities already failed the same-bits fast path above,
    // so two objects here are never equal — and we must NOT unwrap a boxed
    // wrapper when the other side is also an object (`new Boolean(true) !=
    // new Boolean(true)` is `true`).
    if eq_is_object(a) && eq_is_object(b) {
        return JSValue::bool(false);
    }
    // Object == primitive → ToPrimitive(object), then retry (ES2024 §7.2.15
    // steps 10-11). Object-vs-object was settled above; symbols are primitives
    // (`eq_is_object` excludes them) and correctly fall through to not-equal.
    // Done before the BigInt block so `0n == { valueOf() { return 0n } }` works.
    // #6655: `rel_to_primitive` runs a user `valueOf`/`toString`, so it can
    // allocate, collect and evacuate. The *other* operand is a raw NaN-boxed
    // local here — not a GC root — so it must be rooted across the coercion and
    // re-read through its handle before the recursive call, or `==` compares
    // against a forwarded address.
    if eq_is_object(a) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let b_handle = scope.root_nanbox_f64(f64::from_bits(b.bits()));
        let pa = unsafe { rel_to_primitive(f64::from_bits(a.bits())) };
        let pa_handle = scope.root_nanbox_f64(pa);
        return js_loose_eq(
            JSValue::from_bits(pa_handle.get_nanbox_u64()),
            JSValue::from_bits(b_handle.get_nanbox_u64()),
        );
    }
    if eq_is_object(b) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let a_handle = scope.root_nanbox_f64(f64::from_bits(a.bits()));
        let pb = unsafe { rel_to_primitive(f64::from_bits(b.bits())) };
        let pb_handle = scope.root_nanbox_f64(pb);
        return js_loose_eq(
            JSValue::from_bits(a_handle.get_nanbox_u64()),
            JSValue::from_bits(pb_handle.get_nanbox_u64()),
        );
    }
    // BigInt abstract equality (ES2024 §7.2.15). Neither side is
    // null/undefined here and boxed wrappers have already gone through the
    // observable ToPrimitive operation above.
    if a.is_bigint() || b.is_bigint() {
        // BigInt == BigInt → compare by mathematical value.
        if a.is_bigint() && b.is_bigint() {
            return JSValue::bool(
                crate::bigint_hooks::js_bigint_cmp(a.as_bigint_ptr(), b.as_bigint_ptr()) == 0,
            );
        }
        let (big, other) = if a.is_bigint() { (a, b) } else { (b, a) };
        // BigInt == Boolean → ToNumber(boolean) then BigInt == Number.
        let other = if other.is_bool() {
            JSValue::number(if other.as_bool() { 1.0 } else { 0.0 })
        } else {
            other
        };
        // BigInt == Number → exact integer comparison (NaN/±Infinity/fractional
        // are never equal). `bigint_cmp_f64` returns 0 only on exact equality.
        if other.is_number() {
            return JSValue::bool(
                crate::bigint_hooks::bigint_cmp_f64(big.as_bigint_ptr(), other.as_number()) == 0,
            );
        }
        // BigInt == String → StringToBigInt(string); a non-numeric string makes
        // the result `false` (StringToBigInt is undefined → not equal).
        if other.is_any_string() {
            let s = unsafe { string_content_for_bigint(f64::from_bits(other.bits())) };
            return match crate::bigint_hooks::string_to_bigint(&s) {
                Some(ny) => {
                    JSValue::bool(crate::bigint_hooks::js_bigint_cmp(big.as_bigint_ptr(), ny) == 0)
                }
                None => JSValue::bool(false),
            };
        }
        // BigInt == Symbol / anything else → not equal.
        return JSValue::bool(false);
    }
    // Both strings (heap STRING_TAG and/or inline SHORT_STRING_TAG):
    // content compare. The previous `is_string() && is_string()` test
    // missed any SSO operand — `JSON.parse(...).foo == "perry"` returned
    // false because the JSON parser emits SSO for ≤5-byte strings while
    // string literals are interned to heap strings, and the bit patterns
    // diverged across representations even with identical text.
    if a.is_any_string() && b.is_any_string() {
        let result =
            crate::value::js_jsvalue_equals(f64::from_bits(a.bits()), f64::from_bits(b.bits()));
        return JSValue::bool(result != 0);
    }
    // Boolean on either side: coerce to number and recurse
    if a.is_bool() {
        let a_num = if a.as_bool() { 1.0 } else { 0.0 };
        return js_loose_eq(JSValue::number(a_num), b);
    }
    if b.is_bool() {
        let b_num = if b.as_bool() { 1.0 } else { 0.0 };
        return js_loose_eq(a, JSValue::number(b_num));
    }
    // String vs number: coerce string to number. `is_any_string` so
    // SSO operands get the same coercion as heap strings.
    if a.is_number() && b.is_any_string() {
        let b_num = js_number_coerce(f64::from_bits(b.bits()));
        return JSValue::bool(a.as_number() == b_num);
    }
    if a.is_any_string() && b.is_number() {
        let a_num = js_number_coerce(f64::from_bits(a.bits()));
        return JSValue::bool(a_num == b.as_number());
    }
    // Fallback: not equal
    JSValue::bool(false)
}

// ----------------------------------------------------------------------------
// Abstract Relational Comparison (ES2024 §7.2.13: `IsLessThan(x, y, LeftFirst)`)
// ----------------------------------------------------------------------------
//
// The previous `js_lt`/`le`/`gt`/`ge` did a bare `a.to_number() < b.to_number()`,
// which is wrong for every non-numeric operand: it never runs `ToPrimitive`
// (`{ valueOf() {…} } < 1`), never lexicographically compares two strings, and
// derefs BigInt / object operands as raw doubles (NaN → unordered → always
// `false`). The codegen keeps a bare-`fcmp` fast path for *statically numeric*
// operands; everything else now routes through `js_rel_{lt,le,gt,ge}` which call
// the full abstract relational comparison below.

const REL_FALSE: i32 = 0;
const REL_TRUE: i32 = 1;
const REL_UNDEFINED: i32 = 2;

const TAG_TRUE_BITS: u64 = 0x7FFC_0000_0000_0004;
const TAG_FALSE_BITS: u64 = 0x7FFC_0000_0000_0003;

#[inline]
fn rel_bool_f64(b: bool) -> f64 {
    f64::from_bits(if b { TAG_TRUE_BITS } else { TAG_FALSE_BITS })
}

/// `ToPrimitive(value, NUMBER)` returning the primitive as a NaN-boxed `f64`.
/// A `Date` coerces to its millisecond timestamp; an object with no usable
/// `valueOf`/`toString` primitive falls back to the ordinary `ToString`
/// (`"[object Object]"`, a function's source, …). Propagates any user
/// exception or `TypeError` by unwinding.
unsafe fn rel_to_primitive(value: f64) -> f64 {
    if crate::date::is_date_value(value) {
        // ToPrimitive(date, number) → Date.prototype.valueOf → the ms timestamp,
        // which is itself a Number (a plain `f64` is its own NaN-box).
        return crate::date_hook_slots::js_date_coerce_number(value);
    }
    // ToPrimitive(temporal, NUMBER) → the type's `valueOf`, which is a hard
    // `TypeError` for every `Temporal.*` value (the spec bans relational ordering
    // of Temporal values: `plainDate < plainDate` throws). Without this the cell
    // fell through to the `DefaultString` arm and compared ISO strings silently.
    if crate::temporal::is_temporal_value(value) {
        return crate::temporal::hooked::call_method(value, "valueOf", &[]);
    }
    match crate::value::to_primitive_number(value) {
        crate::value::OrdinaryToPrimitiveOutcome::Primitive(p) => p,
        crate::value::OrdinaryToPrimitiveOutcome::DefaultString => {
            let s = crate::value::js_jsvalue_to_string(value);
            crate::value::js_nanbox_string(s as i64)
        }
        crate::value::OrdinaryToPrimitiveOutcome::TypeError => {
            crate::collection_iter::throw_type_error("Cannot convert object to primitive value")
        }
    }
}

/// Lexicographic (byte-order) compare of two already-`ToPrimitive`'d string
/// values. Returns `< 0`, `0`, `> 0` like `memcmp`. (Lone-surrogate / true
/// UTF-16 code-unit ordering is a separate pre-existing WTF-8 gap.)
unsafe fn rel_string_compare(a: f64, b: f64) -> i32 {
    let pa = crate::value::js_get_string_pointer_unified(a) as *const crate::string::StringHeader;
    let pb = crate::value::js_get_string_pointer_unified(b) as *const crate::string::StringHeader;
    crate::string::js_string_compare(pa, pb)
}

/// `IsLessThan(x, y, LeftFirst)` — the abstract relational comparison.
/// `x_first` is `LeftFirst`: it controls only the order in which `ToPrimitive`
/// runs on the two operands (observable when a `valueOf`/`toString` has side
/// effects). Returns [`REL_TRUE`], [`REL_FALSE`], or [`REL_UNDEFINED`].
unsafe fn abstract_relational(x: f64, y: f64, x_first: bool) -> i32 {
    // #6655: `rel_to_primitive` runs a user `Symbol.toPrimitive` / `valueOf` /
    // `toString`, which can allocate, trigger a GC and *evacuate* live objects.
    // Every raw NaN-boxed `f64` in a local here is invisible to the collector,
    // so pre-fix the second operand was held unrooted across the first
    // coercion, and `px` — frequently a *freshly allocated* heap string from
    // the `DefaultString` arm — was held unrooted across the second. Root both
    // inputs before the first coercion and both primitives as they are
    // produced, then read every value back through its handle. Same discipline
    // as `dynamic_bigint_binary_op` / `js_dynamic_ushr` in `value/dynamic_arith.rs`.
    let scope = crate::gc::RuntimeHandleScope::new();
    let x_in = scope.root_nanbox_f64(x);
    let y_in = scope.root_nanbox_f64(y);
    let (px_handle, py_handle) = if x_first {
        let px = scope.root_nanbox_f64(rel_to_primitive(x_in.get_nanbox_f64()));
        let py = scope.root_nanbox_f64(rel_to_primitive(y_in.get_nanbox_f64()));
        (px, py)
    } else {
        let py = scope.root_nanbox_f64(rel_to_primitive(y_in.get_nanbox_f64()));
        let px = scope.root_nanbox_f64(rel_to_primitive(x_in.get_nanbox_f64()));
        (px, py)
    };
    let px = px_handle.get_nanbox_f64();
    let py = py_handle.get_nanbox_f64();

    // NOTE: `vx` / `vy` are *snapshots*. Tag predicates (`is_any_string`,
    // `is_bigint`, …) stay valid across a GC because evacuation preserves the
    // tag, but any pointer payload read out of them (`as_bigint_ptr`) must be
    // re-derived from the handle at the point of use — see the BigInt arms below.
    let vx = JSValue::from_bits(px.to_bits());
    let vy = JSValue::from_bits(py.to_bits());

    // Both String → code-unit (byte) compare; never `undefined`.
    if vx.is_any_string() && vy.is_any_string() {
        return if rel_string_compare(px_handle.get_nanbox_f64(), py_handle.get_nanbox_f64()) < 0 {
            REL_TRUE
        } else {
            REL_FALSE
        };
    }

    let x_big = vx.is_bigint();
    let y_big = vy.is_bigint();

    // BigInt vs String / String vs BigInt: parse the string as a BigInt
    // (StringToBigInt); a non-numeric string makes the comparison `undefined`.
    if x_big && vy.is_any_string() {
        let s = string_content_for_bigint(py_handle.get_nanbox_f64());
        // `string_to_bigint` allocates the parsed BigInt, so re-derive the `x`
        // pointer from its handle *after* that call — the snapshot in `vx` may
        // name a forwarded address by now (#6655).
        return match crate::bigint_hooks::string_to_bigint(&s) {
            None => REL_UNDEFINED,
            Some(ny) => {
                let px_ptr =
                    JSValue::from_bits(px_handle.get_nanbox_f64().to_bits()).as_bigint_ptr();
                if crate::bigint_hooks::js_bigint_cmp(px_ptr, ny) < 0 {
                    REL_TRUE
                } else {
                    REL_FALSE
                }
            }
        };
    }
    if vx.is_any_string() && y_big {
        let s = string_content_for_bigint(px_handle.get_nanbox_f64());
        return match crate::bigint_hooks::string_to_bigint(&s) {
            None => REL_UNDEFINED,
            Some(nx) => {
                let py_ptr =
                    JSValue::from_bits(py_handle.get_nanbox_f64().to_bits()).as_bigint_ptr();
                if crate::bigint_hooks::js_bigint_cmp(nx, py_ptr) < 0 {
                    REL_TRUE
                } else {
                    REL_FALSE
                }
            }
        };
    }

    // Both BigInt → exact integer compare. `js_bigint_cmp` does not allocate,
    // but re-read both pointers through the handles anyway so this arm stays
    // correct if it ever grows an allocating step.
    if x_big && y_big {
        let px_ptr = JSValue::from_bits(px_handle.get_nanbox_f64().to_bits()).as_bigint_ptr();
        let py_ptr = JSValue::from_bits(py_handle.get_nanbox_f64().to_bits()).as_bigint_ptr();
        return if crate::bigint_hooks::js_bigint_cmp(px_ptr, py_ptr) < 0 {
            REL_TRUE
        } else {
            REL_FALSE
        };
    }

    // BigInt vs Number (mixed): exact mathematical compare. `js_number_coerce`
    // is `ToNumber` and throws on a Symbol operand, as the spec requires.
    if x_big {
        // `js_number_coerce` on a string primitive can allocate; re-derive the
        // BigInt pointer from its handle after the coercion (#6655).
        let yn = js_number_coerce(py_handle.get_nanbox_f64());
        let px_ptr = JSValue::from_bits(px_handle.get_nanbox_f64().to_bits()).as_bigint_ptr();
        return match crate::bigint_hooks::bigint_cmp_f64(px_ptr, yn) {
            2 => REL_UNDEFINED,
            c if c < 0 => REL_TRUE,
            _ => REL_FALSE,
        };
    }
    if y_big {
        let xn = js_number_coerce(px_handle.get_nanbox_f64());
        let py_ptr = JSValue::from_bits(py_handle.get_nanbox_f64().to_bits()).as_bigint_ptr();
        // `bigint_cmp_f64(y, xn)` is the sign of (y − x); x < y ⇔ that is positive.
        return match crate::bigint_hooks::bigint_cmp_f64(py_ptr, xn) {
            2 => REL_UNDEFINED,
            c if c > 0 => REL_TRUE,
            _ => REL_FALSE,
        };
    }

    // Both Number (after ToNumber). NaN on either side → undefined.
    let xn = js_number_coerce(px_handle.get_nanbox_f64());
    let yn = js_number_coerce(py_handle.get_nanbox_f64());
    if xn.is_nan() || yn.is_nan() {
        return REL_UNDEFINED;
    }
    if xn < yn {
        REL_TRUE
    } else {
        REL_FALSE
    }
}

/// Materialize a string primitive's bytes into an owned `String` for
/// `StringToBigInt`. Handles both heap (`STRING_TAG`) and inline SSO strings.
unsafe fn string_content_for_bigint(value: f64) -> String {
    let ptr =
        crate::value::js_get_string_pointer_unified(value) as *const crate::string::StringHeader;
    if ptr.is_null() {
        return String::new();
    }
    let len = (*ptr).byte_len as usize;
    let data = (ptr as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
    let bytes = std::slice::from_raw_parts(data, len);
    String::from_utf8_lossy(bytes).into_owned()
}

/// Can this primitive operand be converted to Number without allocation,
/// user code, or observable coercion ordering?
///
/// `abstract_relational` opens a `RuntimeHandleScope`, roots both operands and
/// runs `ToPrimitive` on each — necessary only because a *heap* operand can run
/// user `valueOf`/`toString`. Numbers, undefined, null, and booleans contain no
/// pointer and their ToPrimitive/ToNumber results are fixed by the spec, so the
/// whole apparatus is dead weight. Strings stay on the full path because two
/// strings compare lexicographically; BigInts, Symbols, objects, and internal
/// sentinels stay there for their distinct semantics and errors.
///
/// NaN must stay `false` for all four operators, which Rust's `<`/`>`/`<=`/`>=`
/// on `f64` already deliver.
#[inline(always)]
fn rel_numeric_operand(v: f64) -> Option<f64> {
    const TAG_BAND_FLOOR: u64 = 0x7FF9_0000_0000_0000;
    if (v.to_bits() & 0x7FFF_0000_0000_0000) < TAG_BAND_FLOOR {
        return Some(v);
    }
    match v.to_bits() {
        crate::value::TAG_UNDEFINED => Some(f64::NAN),
        crate::value::TAG_NULL | crate::value::TAG_FALSE => Some(0.0),
        crate::value::TAG_TRUE => Some(1.0),
        _ => None,
    }
}

/// Is `ToPrimitive(value, number)` the String `%Object.prototype.toString%`
/// returns, reached with no user code? For an instance of a declared class
/// while `%Object.prototype%` is pristine: no object of its chain before
/// `%Object.prototype%` owns a symbol key (so `@@toPrimitive` and
/// `@@toStringTag` are absent) or a `valueOf` or `toString`, so both resolve
/// to `%Object.prototype%`'s builtins. OrdinaryToPrimitive then calls
/// `valueOf`, which returns the object, and `toString`, which returns
/// `"[object " + builtinTag + "]"`. Read from shapes; allocates nothing.
fn object_to_primitive_is_default_string(value: f64) -> bool {
    let v = JSValue::from_bits(value.to_bits());
    v.is_pointer()
        && crate::object::builtin_proto::pristine(
            crate::object::builtin_proto::BuiltinProto::Object,
        )
        && unsafe {
            crate::object::native_call_method::class_holder::class_instance_chain_lacks(
                v,
                &[b"valueOf", b"toString"],
            )
        }
}

/// A relational comparison of a number-like primitive with an object whose
/// `ToPrimitive` is the default String ([`object_to_primitive_is_default_string`]):
/// that String's `ToNumber` is NaN, so `IsLessThan` is undefined and every
/// relational operator answers `false`.
#[inline]
fn rel_object_with_number(x: f64, y: f64) -> bool {
    (rel_numeric_operand(x).is_some() && object_to_primitive_is_default_string(y))
        || (rel_numeric_operand(y).is_some() && object_to_primitive_is_default_string(x))
}

crate::cteval!(pure);
/// `x < y` — codegen routes here for any relational `<` whose operands are not
/// both statically numeric. Returns a NaN-boxed boolean (`f64`).
#[unsafe(no_mangle)]
pub extern "C" fn js_rel_lt(x: f64, y: f64) -> f64 {
    if let Some(order) = crate::string::compare_primitive_strings(x, y) {
        return rel_bool_f64(order < 0);
    }
    if let (Some(a), Some(b)) = (rel_numeric_operand(x), rel_numeric_operand(y)) {
        return rel_bool_f64(a < b);
    }
    if rel_object_with_number(x, y) {
        return rel_bool_f64(false);
    }
    rel_bool_f64(unsafe { abstract_relational(x, y, true) } == REL_TRUE)
}

/// `x > y` ⇔ `IsLessThan(y, x, false)` is true (right operand `ToPrimitive`'d first).
#[unsafe(no_mangle)]
pub extern "C" fn js_rel_gt(x: f64, y: f64) -> f64 {
    if let Some(order) = crate::string::compare_primitive_strings(x, y) {
        return rel_bool_f64(order > 0);
    }
    if let (Some(a), Some(b)) = (rel_numeric_operand(x), rel_numeric_operand(y)) {
        return rel_bool_f64(a > b);
    }
    if rel_object_with_number(x, y) {
        return rel_bool_f64(false);
    }
    rel_bool_f64(unsafe { abstract_relational(y, x, false) } == REL_TRUE)
}

crate::cteval!(pure);
/// `x <= y` ⇔ `IsLessThan(y, x, false)` is `false` (not `true`, not `undefined`).
#[unsafe(no_mangle)]
pub extern "C" fn js_rel_le(x: f64, y: f64) -> f64 {
    if let Some(order) = crate::string::compare_primitive_strings(x, y) {
        return rel_bool_f64(order <= 0);
    }
    if let (Some(a), Some(b)) = (rel_numeric_operand(x), rel_numeric_operand(y)) {
        return rel_bool_f64(a <= b);
    }
    if rel_object_with_number(x, y) {
        return rel_bool_f64(false);
    }
    rel_bool_f64(unsafe { abstract_relational(y, x, false) } == REL_FALSE)
}

/// `x >= y` ⇔ `IsLessThan(x, y, true)` is `false` (not `true`, not `undefined`).
#[unsafe(no_mangle)]
pub extern "C" fn js_rel_ge(x: f64, y: f64) -> f64 {
    if let Some(order) = crate::string::compare_primitive_strings(x, y) {
        return rel_bool_f64(order >= 0);
    }
    if let (Some(a), Some(b)) = (rel_numeric_operand(x), rel_numeric_operand(y)) {
        return rel_bool_f64(a >= b);
    }
    if rel_object_with_number(x, y) {
        return rel_bool_f64(false);
    }
    rel_bool_f64(unsafe { abstract_relational(x, y, true) } == REL_FALSE)
}

// The `js_rel_*` helpers are reached only from Perry-emitted LLVM (the relational
// fallthrough in codegen), so a bitcode/auto-optimize link can dead-strip them
// and leave `undefined _js_rel_lt …`. Pin them with `#[used]` statics — same
// pattern as the write-barrier roots in `gc/barrier.rs`.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_REL_LT: extern "C" fn(f64, f64) -> f64 = js_rel_lt;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_REL_GT: extern "C" fn(f64, f64) -> f64 = js_rel_gt;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_REL_LE: extern "C" fn(f64, f64) -> f64 = js_rel_le;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_REL_GE: extern "C" fn(f64, f64) -> f64 = js_rel_ge;

#[unsafe(no_mangle)]
pub extern "C" fn js_lt(a: JSValue, b: JSValue) -> JSValue {
    JSValue::from_bits(js_rel_lt(f64::from_bits(a.bits()), f64::from_bits(b.bits())).to_bits())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_le(a: JSValue, b: JSValue) -> JSValue {
    JSValue::from_bits(js_rel_le(f64::from_bits(a.bits()), f64::from_bits(b.bits())).to_bits())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_gt(a: JSValue, b: JSValue) -> JSValue {
    JSValue::from_bits(js_rel_gt(f64::from_bits(a.bits()), f64::from_bits(b.bits())).to_bits())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ge(a: JSValue, b: JSValue) -> JSValue {
    JSValue::from_bits(js_rel_ge(f64::from_bits(a.bits()), f64::from_bits(b.bits())).to_bits())
}

// `typeof` returns one of eight strings, so each is allocated once and cached
// rather than rebuilt per call.
//
// #7211: these cells are GC ROOTS and are registered as such
// (`scan_typeof_string_roots_mut`, wired in `gc/mod.rs`). They are at module
// scope rather than inside `js_value_typeof` for exactly that reason — a
// scanner has to be able to reach them.
//
// Before that registration this cache was a deterministic use-after-free, and
// it is the bug that killed `sfw-registry --help` 10/10 under a
// `PERRY_GC_MOVING_LOOP_POLLS=1` build. `js_string_from_bytes` allocates in the
// NURSERY; nothing else references the result; so the first minor either swept
// it or evacuated it, and this raw pointer named the abandoned bytes from then
// on. Every later `typeof x === "string"` handed `js_string_equals` a from-space
// address. `PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_PROTECT_FROMSPACE_DEPTH=800`
// reported it precisely: `obj_type=3 size=40 retired_by_minor=#0` — a string,
// 32-byte header plus `"string"`, retired by the very first collection.
//
// `retired_by_minor=#0` is the tell for this whole shape, and it is worth
// recognising: an ordinary #7154-class stale register goes bad at whichever
// collection lands inside a few-instruction window, so it is timing-dependent.
// A cache that is never rooted goes bad at the FIRST collection and stays bad,
// which is why this reproduced 10/10 while the register bugs needed a zod
// workload and ten rounds.
//
// It is invisible to `scripts/gc_root_dominance_check.py` by construction: that
// tool reads emitted LLVM IR, and this is a runtime-side table. The static
// checker could never have found it, which is why the runtime instruments had
// to be pointed at the registry first.
//
// One hot-TLS array rather than eight `std::thread_local!`s: `typeof` on a
// branchy fast path (`typeof merge !== "undefined"` per command in an ECS
// apply loop) paid a `_tlv_get_addr` resolution per call just to reach the
// cached pointer. The slot constants keep the eight names.
const TYPEOF_UNDEFINED: usize = 0;
const TYPEOF_OBJECT: usize = 1;
const TYPEOF_BOOLEAN: usize = 2;
const TYPEOF_NUMBER: usize = 3;
const TYPEOF_STRING: usize = 4;
const TYPEOF_FUNCTION: usize = 5;
const TYPEOF_BIGINT: usize = 6;
const TYPEOF_SYMBOL: usize = 7;
const TYPEOF_CACHE_SLOTS: usize = 8;

crate::perry_thread_local! {
    static TYPEOF_CACHE: [std::cell::Cell<*mut StringHeader>; TYPEOF_CACHE_SLOTS] =
        const { [const { std::cell::Cell::new(std::ptr::null_mut()) }; TYPEOF_CACHE_SLOTS] };
}

/// Get or initialize a cached `typeof` string.
fn get_cached(slot: usize, s: &str) -> *mut StringHeader {
    TYPEOF_CACHE.with(|cells| {
        let cell = &cells[slot];
        let ptr = cell.get();
        if !ptr.is_null() {
            return ptr;
        }
        let new_ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
        cell.set(new_ptr);
        new_ptr
    })
}

/// GC mutable-root scanner for the eight cached `typeof` strings (#7211).
///
/// Marks them, so an unreferenced cache entry is never swept, AND rewrites
/// them, so an evacuating minor that relocates one leaves the cell naming the
/// new address instead of from-space. Both halves matter: marking alone would
/// still hand out a pre-move pointer after a copying minor, which is the
/// distinction `gc-rooting-invariant.md` keeps having to make.
///
/// `STRING_TAG` rather than the default `POINTER_TAG` because these are
/// `StringHeader`s, matching `json::scan_parse_roots_mut`'s interned-key
/// treatment.
pub fn scan_typeof_string_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    TYPEOF_CACHE.with(|cells| {
        for cell in cells {
            let mut ptr = cell.get() as *const StringHeader;
            if ptr.is_null() {
                continue;
            }
            if visitor.visit_tagged_raw_const_ptr_slot(&mut ptr, crate::value::STRING_TAG) {
                cell.set(ptr as *mut StringHeader);
            }
        }
    });
}

/// The eight cells and their payloads, in `scan_typeof_string_roots_mut`
/// order. Test-only. It exists so a test can assert the scanner reaches EVERY
/// cell: that scanner is eight hand-written `visit(...)` calls, and a dropped
/// line is invisible to any test that exercises only some of them.
#[cfg(test)]
fn typeof_cache_entries_for_test() -> [(usize, &'static str); 8] {
    [
        (TYPEOF_UNDEFINED, "undefined"),
        (TYPEOF_OBJECT, "object"),
        (TYPEOF_BOOLEAN, "boolean"),
        (TYPEOF_NUMBER, "number"),
        (TYPEOF_STRING, "string"),
        (TYPEOF_FUNCTION, "function"),
        (TYPEOF_BIGINT, "bigint"),
        (TYPEOF_SYMBOL, "symbol"),
    ]
}

/// Drop every cached `typeof` string. Test-only: a rooting test has to start
/// from an empty cache so the strings it then allocates are its own, in a
/// known arena, rather than survivors of whichever test ran first on this
/// thread.
#[cfg(test)]
pub(crate) fn reset_typeof_string_cache_for_test() {
    for (slot, _) in typeof_cache_entries_for_test() {
        TYPEOF_CACHE.with(|cells| cells[slot].set(std::ptr::null_mut()));
    }
}

/// Allocate all eight cached strings, exactly as eight `typeof` calls of eight
/// different value shapes would. Test-only; reaching `bigint` and `symbol`
/// from Rust otherwise means building a BigInt and a registered Symbol.
#[cfg(test)]
pub(crate) fn populate_typeof_string_cache_for_test() {
    for (slot, text) in typeof_cache_entries_for_test() {
        get_cached(slot, text);
    }
}

/// Read the eight cells without populating them. Test-only.
#[cfg(test)]
pub(crate) fn typeof_string_cache_cells_for_test() -> [*mut StringHeader; 8] {
    typeof_cache_entries_for_test().map(|(slot, _)| TYPEOF_CACHE.with(|cells| cells[slot].get()))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub(crate) enum ValueTypeofTag {
    Undefined = 0,
    Object = 1,
    Boolean = 2,
    Number = 3,
    String = 4,
    Function = 5,
    BigInt = 6,
    Symbol = 7,
}

/// ECMA-262 `Type(value) is Object`, the one shared answer for runtime
/// helpers. A `POINTER_TAG` word names a GC-headed object (honest pointers),
/// so its header alone separates the symbol cells (primitives) from every
/// object kind. `HANDLE_TAG` ids (Web Fetch, streams, native registry
/// objects) and V8 handles are objects. Class constructors are function
/// objects; INT32 words are numbers. Raw untagged words are not values here.
#[inline]
pub(crate) fn js_value_is_object(value: f64) -> bool {
    let bits = value.to_bits();
    if let Some(header) = crate::value::addr_class::pointer_value_header(bits) {
        return match header.obj_type {
            crate::gc::GC_TYPE_SYMBOL => false,
            // Fresh symbols keep the legacy string allocation kind; only a
            // matching magic word needs the collision-safe symbol proof.
            crate::gc::GC_TYPE_STRING => {
                let addr = (bits & crate::value::POINTER_MASK) as usize;
                !(unsafe { crate::symbol::may_be_symbol_header(addr as *const u8) }
                    && crate::symbol::is_registered_symbol(addr))
            }
            _ => true,
        };
    }
    let jsval = JSValue::from_bits(bits);
    jsval.is_handle() || crate::value::is_js_handle(value)
}

/// Classify a value once, independently of the string representation exposed
/// by the `typeof` operator. Keeping every exceptional Perry representation in
/// this one classifier makes the literal-comparison entry point below exactly
/// agree with [`js_value_typeof`]: class refs, callable proxies, raw typed-array
/// pointers, stream handles, Symbols, closures, and class-expression objects
/// cannot drift between the two APIs. The Node-API host's `napi_typeof` reads
/// the same classifier for the same reason (#10461).
#[inline]
pub(crate) fn classify_value_typeof(value: f64) -> ValueTypeofTag {
    let jsval = JSValue::from_bits(value.to_bits());

    if jsval.is_undefined() || jsval.bits() == crate::value::TAG_HOLE {
        // #9462: `TAG_HOLE` is the internal empty-slot sentinel, and its bit
        // pattern IS a NaN — without this arm it fell all the way through to
        // the "regular f64 number" tail and `typeof` answered "number". User
        // code only ever observes an unset slot as `undefined`, which is also
        // what node reports.
        ValueTypeofTag::Undefined
    } else if jsval.is_null() {
        // typeof null === "object" in JavaScript
        ValueTypeofTag::Object
    } else if jsval.is_bool() {
        ValueTypeofTag::Boolean
    } else if jsval.is_any_string() {
        // String pointer (STRING_TAG) OR inline SSO (SHORT_STRING_TAG).
        // `typeof` doesn't distinguish between representations — both
        // are observed as "string" from user code. An asymmetric KeyObject is
        // a marked heap string, and node's KeyObject is an object.
        if crate::string::asymmetric_key_meta(value).is_some() {
            ValueTypeofTag::Object
        } else {
            ValueTypeofTag::String
        }
    } else if crate::value::is_js_handle(value) {
        // JS handle from V8 runtime — ask V8 whether it's a callable, otherwise default
        // to "object". Issue #258: pre-fix this always returned "object" even for
        // V8 functions; the registered callback now flips it to "function" when the
        // handle wraps a v8::Function.
        if crate::value::js_handle_is_function(value) {
            ValueTypeofTag::Function
        } else {
            ValueTypeofTag::Object
        }
    } else if jsval.is_handle() {
        ValueTypeofTag::Object
    } else if jsval.is_pointer() {
        let addr = jsval.as_pointer::<u8>() as usize;
        // One kind read: a POINTER_TAG word names a GC-headed object (honest
        // pointers), including leaked symbol cells in immortal space.
        if let Some(header) = crate::value::addr_class::pointer_value_header(jsval.bits()) {
            let word = header.kind_facts_word();
            if perry_abi::gc_header_word_is_callable(word) {
                return ValueTypeofTag::Function;
            }
            #[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
            if crate::web_ffi::members::is_function(value) {
                return ValueTypeofTag::Function;
            }
            return match word.to_ne_bytes()[0] {
                crate::gc::GC_TYPE_SYMBOL => ValueTypeofTag::Symbol,
                // Fresh symbols retain the legacy string allocation kind. Only
                // a matching magic word needs its collision-safe symbol proof.
                crate::gc::GC_TYPE_STRING
                    if unsafe { crate::symbol::may_be_symbol_header(addr as *const u8) }
                        && crate::symbol::is_registered_symbol(addr) =>
                {
                    ValueTypeofTag::Symbol
                }
                _ => ValueTypeofTag::Object,
            };
        }
        // A null POINTER_TAG word is not produced by any constructor.
        ValueTypeofTag::Object
    } else if jsval.is_bigint() {
        ValueTypeofTag::BigInt
    } else {
        // Issue #654: typed-array pointers arrive as a raw `i64 → f64`
        // bitcast (no NaN-box tag) per the codegen for `new Float64Array(...)`
        // et al. Without this arm, `typeof a` returned "number" because the
        // raw pointer bits flow through the `is_pointer()` check above
        // (POINTER_TAG fails) and land in this fallthrough. Match against
        // the typed-array registry — addresses recorded by `typed_array_alloc`
        // — so `typeof` reports "object" per JS spec.
        let bits = value.to_bits();
        let top16 = bits >> 48;
        // #10694: a raw word must be allocator-owned before the brand read.
        if top16 == 0 && bits >= 0x10000 && crate::buffer::header_is_owned(bits as usize) {
            let addr = bits as usize;
            if crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some() {
                return ValueTypeofTag::Object;
            }
        }
        // Date is now a NaN-boxed `DateCell` pointer (#2089), handled in the
        // `is_pointer()` arm above — it no longer reaches this numeric
        // fallthrough.
        // Regular f64 number
        ValueTypeofTag::Number
    }
}

/// Integer form of `typeof`, for comparisons against a compile-time literal.
/// Avoids materializing a cached heap string and then comparing its contents.
/// The numeric values are part of the codegen/runtime ABI; keep them in sync
/// with `TYPEOF_LITERAL_TAGS` in `perry-codegen/src/expr/compare.rs`.
#[unsafe(no_mangle)]
pub extern "C" fn js_value_typeof_tag(value: f64) -> u32 {
    classify_value_typeof(value) as u32
}

/// Return the typeof a value as a string
/// Takes an f64 that uses NaN-boxing to distinguish types.
/// Returns a pointer to a string: "undefined", "boolean", "number", "string", "object", "function"
///
/// Optimization: typeof only returns 8 possible strings, so each classified
/// result is mapped to a pre-allocated cached StringHeader pointer. The cache
/// is a registered GC root — see the `thread_local!` above.
#[unsafe(no_mangle)]
pub extern "C" fn js_value_typeof(value: f64) -> *mut StringHeader {
    match classify_value_typeof(value) {
        ValueTypeofTag::Undefined => get_cached(TYPEOF_UNDEFINED, "undefined"),
        ValueTypeofTag::Object => get_cached(TYPEOF_OBJECT, "object"),
        ValueTypeofTag::Boolean => get_cached(TYPEOF_BOOLEAN, "boolean"),
        ValueTypeofTag::Number => get_cached(TYPEOF_NUMBER, "number"),
        ValueTypeofTag::String => get_cached(TYPEOF_STRING, "string"),
        ValueTypeofTag::Function => get_cached(TYPEOF_FUNCTION, "function"),
        ValueTypeofTag::BigInt => get_cached(TYPEOF_BIGINT, "bigint"),
        ValueTypeofTag::Symbol => get_cached(TYPEOF_SYMBOL, "symbol"),
    }
}

#[cfg(test)]
mod rel_numeric_fastpath_tests {
    use super::*;

    const INT32: u64 = 0x7FFE_0000_0000_0000;
    const UNDEF: u64 = 0x7FFC_0000_0000_0001;
    const NULLV: u64 = 0x7FFC_0000_0000_0002;
    const FALSEV: u64 = 0x7FFC_0000_0000_0003;
    const TRUEV: u64 = 0x7FFC_0000_0000_0004;

    fn i32v(n: i32) -> f64 {
        f64::from_bits(INT32 | (n as u32 as u64))
    }
    fn is_true(v: f64) -> bool {
        v.to_bits() == TAG_TRUE_BITS
    }

    #[test]
    fn primitive_string_relations_match_utf16_for_heap_and_inline_values() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let words = [
            "",
            "a",
            "ab",
            "abcde",
            "abcdefghij",
            "é",
            "\u{10000}",
            "\u{e000}",
        ];
        let mut values = Vec::new();
        for word in words {
            let heap = crate::string::js_string_from_bytes(word.as_ptr(), word.len() as u32);
            values.push((
                word,
                scope.root_nanbox_f64(crate::value::js_nanbox_string(heap as i64)),
            ));
            if word.len() <= crate::value::SHORT_STRING_MAX_LEN {
                let short = crate::value::JSValue::try_short_string(word.as_bytes()).unwrap();
                values.push((word, scope.root_nanbox_f64(f64::from_bits(short.bits()))));
            }
        }
        for (a, av) in &values {
            for (b, bv) in &values {
                let order = a.encode_utf16().cmp(b.encode_utf16());
                let (x, y) = (av.get_nanbox_f64(), bv.get_nanbox_f64());
                assert_eq!(is_true(js_rel_lt(x, y)), order.is_lt(), "{a:?} < {b:?}");
                assert_eq!(is_true(js_rel_gt(x, y)), order.is_gt(), "{a:?} > {b:?}");
                assert_eq!(is_true(js_rel_le(x, y)), !order.is_gt(), "{a:?} <= {b:?}");
                assert_eq!(is_true(js_rel_ge(x, y)), !order.is_lt(), "{a:?} >= {b:?}");
            }
        }
    }

    #[test]
    fn integer_typeof_classifier_covers_the_primitive_tag_families() {
        let cases = [
            (f64::from_bits(UNDEF), ValueTypeofTag::Undefined),
            (f64::from_bits(NULLV), ValueTypeofTag::Object),
            (f64::from_bits(TRUEV), ValueTypeofTag::Boolean),
            (42.5, ValueTypeofTag::Number),
            (i32v(-123), ValueTypeofTag::Number),
            (
                f64::from_bits(crate::value::SHORT_STRING_TAG | (1_u64 << 40) | b'x' as u64),
                ValueTypeofTag::String,
            ),
            (
                f64::from_bits(crate::value::BIGINT_TAG | 1),
                ValueTypeofTag::BigInt,
            ),
            (
                f64::from_bits(crate::value::POINTER_TAG | 42),
                ValueTypeofTag::Object,
            ),
        ];
        for (value, expected) in cases {
            assert_eq!(classify_value_typeof(value), expected);
            assert_eq!(js_value_typeof_tag(value), expected as u32);
        }
    }

    #[test]
    fn typeof_an_asymmetric_key_object_string_is_object() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let text = "-----BEGIN PUBLIC KEY-----";
        let make = || {
            let ptr = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
            scope.root_nanbox_f64(crate::value::js_nanbox_string(ptr as i64))
        };
        let plain = make();
        let key = make();
        let key_ptr = JSValue::from_bits(key.get_nanbox_f64().to_bits()).as_string_ptr();
        unsafe { crate::string::mark_as_asymmetric_key(key_ptr as *mut _, 1, 1) };
        assert_eq!(
            classify_value_typeof(plain.get_nanbox_f64()),
            ValueTypeofTag::String
        );
        assert_eq!(
            classify_value_typeof(key.get_nanbox_f64()),
            ValueTypeofTag::Object
        );
    }

    /// #10956 (successor): a cell is a function only if its GC header says
    /// CLOSURE. A non-closure cell whose +4 word holds a Function ShapeId —
    /// forged here; recycled arena bytes can hold anything — must still be
    /// an object: `typeof` asks the header, and `is_closure_ptr` proves the
    /// header before trusting the word.
    #[test]
    fn typeof_ignores_a_function_shape_word_in_a_non_closure_cell() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        unsafe {
            let fn_shape = crate::closure::shape::function_base_shape(
                crate::closure::shape::FunctionProtoKind::Function,
            );
            assert!(crate::object::shapes::is_exotic_layout_word(fn_shape.0));
            let err = crate::error::js_error_new() as *mut u8;
            let word = err.add(crate::closure::CLOSURE_SHAPE_OFFSET) as *mut u32;
            let saved = word.read();
            // GC_STORE_AUDIT(POINTER_FREE): plants a u32 ShapeId in a non-pointer word.
            word.write(fn_shape.0);
            assert!(!crate::closure::is_closure_ptr(err as usize));
            let err_v = crate::value::js_nanbox_pointer(err as i64);
            assert_eq!(classify_value_typeof(err_v), ValueTypeofTag::Object);
            assert_eq!(js_value_typeof_tag(err_v), ValueTypeofTag::Object as u32);
            // GC_STORE_AUDIT(POINTER_FREE): restores the scalar word.
            word.write(saved);

            // A real closure is still a function.
            let func = crate::closure::js_closure_alloc(std::ptr::null(), 7);
            let func = crate::value::js_nanbox_pointer(func as i64);
            assert_eq!(classify_value_typeof(func), ValueTypeofTag::Function);
        }
    }

    /// The early-out accepts exactly the operands whose ToPrimitive/ToNumber
    /// result is fixed and which have nothing to root; everything else must
    /// fall through to the full abstract relational comparison.
    #[test]
    fn fast_path_accepts_numbers_and_simple_singletons() {
        assert!(rel_numeric_operand(1.5).is_some());
        assert!(rel_numeric_operand(-0.0).is_some());
        assert!(rel_numeric_operand(f64::INFINITY).is_some());
        assert!(rel_numeric_operand(f64::NEG_INFINITY).is_some());
        assert!(rel_numeric_operand(f64::NAN).is_some());
        // A 0x7FFE word is no Number (P3 B4b): it takes the full comparison.
        assert_eq!(rel_numeric_operand(i32v(7)), None);
        assert!(rel_numeric_operand(f64::from_bits(UNDEF)).unwrap().is_nan());
        assert_eq!(rel_numeric_operand(f64::from_bits(NULLV)), Some(0.0));
        assert_eq!(rel_numeric_operand(f64::from_bits(FALSEV)), Some(0.0));
        assert_eq!(rel_numeric_operand(f64::from_bits(TRUEV)), Some(1.0));
    }

    #[test]
    fn simple_singleton_relational_comparisons_match_to_number() {
        let undefined = f64::from_bits(UNDEF);
        let null = f64::from_bits(NULLV);
        let false_value = f64::from_bits(FALSEV);
        let true_value = f64::from_bits(TRUEV);

        for got in [
            js_rel_lt(undefined, 1.0),
            js_rel_gt(undefined, 1.0),
            js_rel_le(undefined, 1.0),
            js_rel_ge(undefined, 1.0),
        ] {
            assert!(!is_true(got), "undefined must compare as NaN");
        }
        assert!(is_true(js_rel_lt(null, 1.0)));
        assert!(is_true(js_rel_ge(null, 0.0)));
        assert!(is_true(js_rel_le(false_value, 0.0)));
        assert!(is_true(js_rel_gt(true_value, 0.0)));
    }

    /// NaN makes all four operators false. This is the one way a naive `fcmp`
    /// early-out silently diverges from the spec, so pin it in both operand
    /// positions.
    #[test]
    fn nan_is_false_for_every_operator() {
        let n = f64::NAN;
        for (name, got) in [
            ("NaN <  x", js_rel_lt(n, 1.0)),
            ("NaN >  x", js_rel_gt(n, 1.0)),
            ("NaN <= x", js_rel_le(n, 1.0)),
            ("NaN >= x", js_rel_ge(n, 1.0)),
            ("x <  NaN", js_rel_lt(1.0, n)),
            ("x >  NaN", js_rel_gt(1.0, n)),
            ("x <= NaN", js_rel_le(1.0, n)),
            ("x >= NaN", js_rel_ge(1.0, n)),
        ] {
            assert!(!is_true(got), "{name} must be false");
        }
    }

    /// `-0 < 0` is false while `-0 <= 0` is true.
    #[test]
    fn signed_zero_matches_the_spec() {
        assert!(!is_true(js_rel_lt(-0.0, 0.0)));
        assert!(!is_true(js_rel_gt(-0.0, 0.0)));
        assert!(is_true(js_rel_le(-0.0, 0.0)));
        assert!(is_true(js_rel_ge(-0.0, 0.0)));
    }

    /// #9462: `TAG_HOLE` is a NaN bit pattern, so without its own arm it fell
    /// through every tag test to the "regular f64 number" tail and `typeof`
    /// answered "number". User code only ever observes an unset slot as
    /// `undefined`. This arm is defence in depth once the leak source in
    /// `js_array_get_f64` is fixed — it is what keeps the NEXT producer of a
    /// stray hole from re-opening the same symptom.
    #[test]
    fn an_array_hole_is_typeof_undefined() {
        let hole = f64::from_bits(crate::value::TAG_HOLE);
        assert_eq!(
            js_value_typeof_tag(hole),
            js_value_typeof_tag(f64::from_bits(crate::value::TAG_UNDEFINED)),
            "a hole classifies exactly as undefined"
        );
        // Controls: a real NaN is still a number, and so is an ordinary double.
        assert_ne!(js_value_typeof_tag(f64::NAN), js_value_typeof_tag(hole));
        assert_eq!(js_value_typeof_tag(f64::NAN), js_value_typeof_tag(1.5));
        // TDZ shares the 0x7FFC singleton namespace and must not be swept up.
        assert_ne!(
            js_value_typeof_tag(f64::from_bits(crate::value::TAG_TDZ)),
            js_value_typeof_tag(hole)
        );
    }

    #[test]
    fn ordinary_numeric_comparisons_are_unchanged() {
        assert!(is_true(js_rel_lt(1.0, 2.0)));
        assert!(!is_true(js_rel_lt(2.0, 1.0)));
        assert!(is_true(js_rel_ge(2.0, 2.0)));
        assert!(is_true(js_rel_le(2.0, 2.0)));
        assert!(is_true(js_rel_gt(f64::INFINITY, 1e308)));
        assert!(is_true(js_rel_lt(f64::NEG_INFINITY, 0.0)));
        assert!(is_true(js_rel_lt(3.0, 9.0)));
        assert!(!is_true(js_rel_gt(3.0, 9.0)));
        assert!(is_true(js_rel_lt(3.0, 3.5)));
        assert!(is_true(js_rel_gt(3.5, 3.0)));
    }
}

#[cfg(test)]
mod qstypeof_tests {
    use super::{classify_value_typeof, ValueTypeofTag};

    #[test]
    fn qstypeof3_pointer_free_plain_object_is_not_callable() {
        let _lock = crate::gc::global_side_table_test_lock();
        let scope = crate::gc::RuntimeHandleScope::new();
        let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        unsafe {
            obj.with_mut_ptr::<crate::ObjectHeader, _>(|p| {
                let gc = crate::gc::header_from_trusted_user_ptr(p.cast()).cast_mut();
                (*gc)._reserved = ((*gc)._reserved & !crate::gc::GC_LAYOUT_STATE_MASK)
                    | crate::gc::GC_LAYOUT_POINTER_FREE;
                let boxed = f64::from_bits(crate::value::POINTER_TAG | p as u64);
                assert_eq!(classify_value_typeof(boxed), ValueTypeofTag::Object);
                assert!(crate::object::shapes::store_kind::store_facts_agree(p));
            });
        }
    }

    #[test]
    fn class_birth_callability_survives_shape_changes_and_audit_catches_corruption() {
        let _lock = crate::gc::global_side_table_test_lock();
        let scope = crate::gc::RuntimeHandleScope::new();
        let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 4));
        unsafe {
            obj.with_mut_ptr::<crate::ObjectHeader, _>(|p| {
                let boxed = f64::from_bits(crate::value::POINTER_TAG | p as u64);
                assert_eq!(classify_value_typeof(boxed), ValueTypeofTag::Object);
                crate::object::js_object_mark_class(p as i64);
                assert_eq!(classify_value_typeof(boxed), ValueTypeofTag::Function);
                assert!(crate::object::shapes::store_kind::store_facts_agree(p));
                let gc = crate::gc::header_from_trusted_user_ptr(p.cast()).cast_mut();
                (*gc)._reserved ^= crate::gc::GC_OBJECT_CALLABLE;
                assert!(
                    !crate::object::shapes::store_kind::store_facts_agree(p),
                    "R6 must detect a missing Class callability fact"
                );
                (*gc)._reserved ^= crate::gc::GC_OBJECT_CALLABLE;
            });
            let name =
                scope.root_string_ptr(crate::string::js_string_from_bytes(b"extra".as_ptr(), 5));
            obj.across_mut::<crate::ObjectHeader, _>(|| {
                obj.with_mut_ptr::<crate::ObjectHeader, _>(|p| {
                    name.with_const_ptr::<crate::StringHeader, _>(|k| {
                        crate::object::js_object_set_field_by_name(p, k, 42.0)
                    });
                });
            });
            obj.with_mut_ptr::<crate::ObjectHeader, _>(|p| {
                let boxed = f64::from_bits(crate::value::POINTER_TAG | p as u64);
                assert_eq!(classify_value_typeof(boxed), ValueTypeofTag::Function);
                assert!(crate::object::shapes::store_kind::store_facts_agree(p));
            });
        }
    }

    #[test]
    fn callable_ordinary_birth_agrees_with_shape_and_audit_catches_corruption() {
        let _lock = crate::gc::global_side_table_test_lock();
        let scope = crate::gc::RuntimeHandleScope::new();
        let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 4));
        unsafe {
            obj.with_mut_ptr::<crate::ObjectHeader, _>(|p| {
                crate::object::shapes::publish_callable_object_kind(
                    p,
                    crate::object::shapes::ShapeObjectKind::CallableOrdinary,
                );
                let boxed = f64::from_bits(crate::value::POINTER_TAG | p as u64);
                assert_eq!(classify_value_typeof(boxed), ValueTypeofTag::Function);
                assert!(crate::object::shapes::store_kind::store_facts_agree(p));
                let gc = crate::gc::header_from_trusted_user_ptr(p.cast()).cast_mut();
                (*gc)._reserved ^= crate::gc::GC_OBJECT_CALLABLE;
                assert!(!crate::object::shapes::store_kind::store_facts_agree(p));
                (*gc)._reserved ^= crate::gc::GC_OBJECT_CALLABLE;
                assert!(crate::object::shapes::store_kind::store_facts_agree(p));
            });
        }
    }

    #[test]
    fn kind_disjoint_flags_do_not_make_other_gc_types_callable() {
        for kind in 0..=u8::MAX {
            let flags = crate::gc::GC_OBJECT_CALLABLE.to_ne_bytes();
            let bytes = [kind, 0, flags[0], flags[1]];
            assert_eq!(
                perry_abi::gc_header_word_is_callable(u32::from_ne_bytes(bytes)),
                matches!(
                    kind,
                    crate::gc_object_type_pat!()
                        | crate::gc::GC_TYPE_PROXY
                        | crate::gc::GC_TYPE_CLOSURE
                )
            );
        }
    }
}
