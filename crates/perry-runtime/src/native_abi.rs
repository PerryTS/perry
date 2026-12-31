//! Strict runtime validators for manifest-declared native-library ABI calls.
//!
//! These helpers are intentionally narrower than the legacy conversion helpers
//! used by the rest of the runtime. Manifest lowering calls them before handing
//! raw scalars, pointers, buffer spans, strings, or promises to native code.

use crate::object::ObjectHeader;
use crate::promise::Promise;
use crate::value::{JSValue, POINTER_MASK, TAG_FALSE, TAG_TRUE};

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
const MIN_SAFE_INTEGER: f64 = -9_007_199_254_740_991.0;

#[cold]
fn throw_type_error(message: &str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

#[cold]
fn throw_range_error(message: &str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(msg))
}

fn strict_number(value: f64, message: &str) -> f64 {
    let js_value = JSValue::from_bits(value.to_bits());
    if js_value.is_number() {
        js_value.as_number()
    } else {
        throw_type_error(message)
    }
}

fn strict_integer(value: f64, message: &str) -> f64 {
    let number = strict_number(value, message);
    if !number.is_finite() || number.fract() != 0.0 {
        throw_type_error(message);
    }
    number
}

fn strict_safe_integer(value: f64, message: &str) -> f64 {
    let number = strict_integer(value, message);
    if !(MIN_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(&number) {
        throw_type_error(message);
    }
    number
}

/// The `(data, byte_length)` window of a `buffer+len` argument: any byte cell
/// `bytes::span` reads, which is every `ArrayBufferView` (`Buffer`, every
/// typed-array kind, `DataView`, their subarrays and views) plus
/// `ArrayBuffer` / `SharedArrayBuffer`. The pointer is the view's first byte
/// (`backing + byteOffset`, never a copy); the length counts BYTES
/// (`length * BYTES_PER_ELEMENT`). A detached or out-of-bounds view is the
/// empty window `(null, 0)`, as its JS `byteLength` is 0.
fn strict_byte_span(value: f64) -> (*const u8, usize) {
    // #10694: `span` reads the cell's header, so a raw (top16 == 0) word must
    // be one the allocator owns; `object_ref_addr` vouches for it.
    let raw_ptr = crate::value::addr_class::object_ref_addr(value);
    let span = (raw_ptr != 0).then(|| {
        crate::buffer::bytes::no_gc(|_| {
            crate::buffer::bytes::span(crate::value::js_nanbox_pointer(raw_ptr as i64), false)
                .map(|span| (span.ptr as *const u8, span.len))
        })
    });
    match span {
        Some(Ok(window)) => window,
        Some(Err(crate::buffer::bytes::NotBytes::Detached)) => (std::ptr::null(), 0),
        // Thrown outside `no_gc`: unwinding must not leave its scope open.
        _ => throw_type_error(
            "Expected an ArrayBuffer, a typed array, a DataView or a Buffer for native buffer span",
        ),
    }
}

/// `buffer+len` with `"nullable": true`: `null` and `undefined` (including an
/// omitted trailing argument) are the empty window `(null, 0)`.
fn nullable_byte_span(value: f64) -> (*const u8, usize) {
    match value.to_bits() {
        crate::value::TAG_NULL | crate::value::TAG_UNDEFINED => (std::ptr::null(), 0),
        _ => strict_byte_span(value),
    }
}

/// Validate that a manifest `f64` parameter is a JavaScript number.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_f64(value: f64) -> f64 {
    strict_number(value, "Expected number for native f64 parameter")
}

/// Validate a manifest `number?` parameter: a number passes as an `f64`
/// (an int32-boxed number widened), `undefined` passes as its own bits,
/// anything else is a `TypeError` (no ToNumber runs).
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_optional_f64(value: f64) -> f64 {
    if value.to_bits() == crate::value::TAG_UNDEFINED {
        return value;
    }
    strict_number(
        value,
        "Expected number or undefined for native number? parameter",
    )
}

/// The `bytes` result of a manifest function: `value` is a `Uint8Array` the
/// library made (a Node Buffer, a DataView, an ArrayBuffer or anything else
/// is a `TypeError`). The program receives a plain `Uint8Array` born here,
/// over its own ArrayBuffer, holding a copy of the bytes. So whatever the
/// library keeps, hands out or did to its own cell (expandos, a prototype, a
/// shared or resizable backing) reaches no program value.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_bytes_result(value: f64) -> f64 {
    if let Some(addr) = byte_cell(value)
        && crate::buffer::is_uint8array_buffer(addr)
        && let Ok(copy) =
            crate::buffer::bytes::copy_value(crate::buffer::bytes::Brand::Uint8Array, value)
    {
        return copy;
    }
    throw_type_error("Native library function declared to return bytes did not return a Uint8Array")
}

/// Verify-facts: is `value` a `Uint8Array` as [`js_native_abi_bytes_result`]
/// makes it: an owner, not a view, with no ArrayBuffer object, own property
/// or [[Prototype]] of its own made yet?
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_is_bytes_result(value: f64) -> i32 {
    byte_cell(value).is_some_and(|addr| {
        crate::buffer::is_uint8array_buffer(addr)
            && !crate::buffer::store::is_view(addr)
            && unsafe { crate::buffer::store::bag(addr).is_null() }
    }) as i32
}

fn byte_cell(value: f64) -> Option<usize> {
    let value = JSValue::from_bits(value.to_bits());
    let addr = value
        .is_pointer()
        .then(|| value.as_pointer::<u8>() as usize)?;
    crate::buffer::header::byte_cell_type(addr).map(|_| addr)
}

/// Guard for internal typed-f64 Perry function clones.
///
/// Unlike `js_native_abi_check_f64`, this does not throw. A failed guard means
/// codegen must call the generic JSValue wrapper instead of the typed clone.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_f64_arg_guard(value: f64) -> i32 {
    let js_value = JSValue::from_bits(value.to_bits());
    (js_value.is_number()) as i32
}

/// Convert an already-guarded JS number/int32 argument to the raw f64 ABI used
/// by internal typed-f64 clones.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_f64_arg_to_raw(value: f64) -> f64 {
    crate::builtins::js_number_coerce(value)
}

/// Guard for internal typed-i32 Perry function clones.
///
/// This is intentionally non-throwing. Tagged JS int32 values are accepted
/// directly; plain JS numbers are accepted only when they are finite, integral,
/// in the signed 32-bit range, and NOT `-0`. Everything else must use the
/// generic JSValue body.
///
/// **`-0` is rejected on purpose.** It is finite, integral and in range, so the
/// obvious predicate lets it through — and then `js_typed_i32_arg_to_raw` maps
/// it to the raw `0`, which the specialized entry re-boxes as `+0` on the way
/// out. Every consumer of this guard admits a body that can return a parameter
/// *unchanged* (`expr_is_typed_i32_safe` accepts a bare `LocalGet`; a spec-ABI
/// entry stamps the raw slot over the declared type for the whole body), so a
/// `-0` argument would make the fast arm and the boxed arm disagree —
/// `Object.is(f(-0), -0)` true on the slow path, false on the fast one. There
/// is no `-0` in the i32 domain to round-trip through, so the guard has to be
/// the place this is caught: rejecting sends `-0` down the always-correct
/// generic body.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_i32_arg_guard(value: f64) -> i32 {
    let js_value = JSValue::from_bits(value.to_bits());
    if !js_value.is_number() {
        return 0;
    }
    let number = js_value.as_number();
    (number.is_finite()
        && number.fract() == 0.0
        && !(number == 0.0 && number.is_sign_negative())
        && number >= i32::MIN as f64
        && number <= i32::MAX as f64) as i32
}

/// Convert an already-guarded JS number/int32 argument to the raw i32 ABI used
/// by internal typed-i32 parameter slots.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_i32_arg_to_raw(value: f64) -> i32 {
    let js_value = JSValue::from_bits(value.to_bits());
    js_value.as_number() as i32
}

/// Guard for internal typed-i1 Perry function clones.
///
/// This deliberately accepts only the exact JS boolean singleton tags. Truthy
/// numbers, strings, objects, null, and undefined must fall back to the generic
/// JSValue function body.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_i1_arg_guard(value: f64) -> i32 {
    matches!(value.to_bits(), TAG_TRUE | TAG_FALSE) as i32
}

/// Convert an already-guarded JS boolean argument to an integer bit. Codegen
/// narrows this to LLVM `i1` before calling the typed-i1 clone.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_i1_arg_to_raw(value: f64) -> i32 {
    (value.to_bits() == TAG_TRUE) as i32
}

/// Guard for internal typed-string Perry function clones.
///
/// This is intentionally narrower than `js_get_string_pointer_unified`: it
/// accepts only actual heap/short JS strings and must not perform property-key
/// coercions such as number-to-string. Failed guards route to the generic
/// JSValue body.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_string_arg_guard(value: f64) -> i32 {
    let js_value = JSValue::from_bits(value.to_bits());
    (js_value.is_string() || js_value.is_short_string()) as i32
}

/// Convert an already-guarded JS string argument to the raw `StringHeader*`
/// ABI used by internal typed-string clones.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_string_arg_to_raw(value: f64) -> i64 {
    crate::value::js_get_string_pointer_unified(value)
}

// Codegen calls these helpers from generated LLVM IR when it selects an
// internal typed clone. They have no Rust call sites, so keep explicit
// function-pointer references to prevent whole-program LTO/dead-strip from
// removing the exported symbols.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_F64_ARG_GUARD: extern "C" fn(f64) -> i32 = js_typed_f64_arg_guard;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_F64_ARG_TO_RAW: extern "C" fn(f64) -> f64 = js_typed_f64_arg_to_raw;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_I32_ARG_GUARD: extern "C" fn(f64) -> i32 = js_typed_i32_arg_guard;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_I32_ARG_TO_RAW: extern "C" fn(f64) -> i32 = js_typed_i32_arg_to_raw;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_I1_ARG_GUARD: extern "C" fn(f64) -> i32 = js_typed_i1_arg_guard;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_I1_ARG_TO_RAW: extern "C" fn(f64) -> i32 = js_typed_i1_arg_to_raw;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_STRING_ARG_GUARD: extern "C" fn(f64) -> i32 = js_typed_string_arg_guard;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_STRING_ARG_TO_RAW: extern "C" fn(f64) -> i64 = js_typed_string_arg_to_raw;

// Manifest calls are emitted from generated LLVM IR and therefore have no
// Rust call graph edge in a release staticlib. Keep every newly public exact-
// width boundary helper alive under whole-program LTO/dead stripping.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_NATIVE_ABI_CHECK_I8: extern "C" fn(f64) -> i8 = js_native_abi_check_i8;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_NATIVE_ABI_CHECK_I16: extern "C" fn(f64) -> i16 = js_native_abi_check_i16;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_NATIVE_ABI_CHECK_U8: extern "C" fn(f64) -> u8 = js_native_abi_check_u8;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_NATIVE_ABI_CHECK_U16: extern "C" fn(f64) -> u16 = js_native_abi_check_u16;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_NATIVE_ABI_CHECK_ISIZE: extern "C" fn(f64) -> isize = js_native_abi_check_isize;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_NATIVE_ABI_MATERIALIZE_I64: extern "C" fn(i64) -> f64 =
    js_native_abi_materialize_i64;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_NATIVE_ABI_MATERIALIZE_U64: extern "C" fn(u64) -> f64 =
    js_native_abi_materialize_u64;

// Static-name and static-method lowering emits these by-id wrappers directly
// from generated LLVM IR. Keep roots here so LTO cannot strip the symbols just
// because the Rust crate graph has no ordinary caller.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_OBJECT_GET_FIELD_BY_PROPERTY_ID_F64: extern "C" fn(*const ObjectHeader, i64) -> f64 =
    crate::object::js_object_get_field_by_property_id_f64;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_OBJECT_SET_FIELD_BY_PROPERTY_ID: extern "C" fn(*mut ObjectHeader, i64, f64) =
    crate::object::js_object_set_field_by_property_id;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_NATIVE_CALL_METHOD_BY_ID: unsafe extern "C-unwind" fn(
    f64,
    i64,
    *const f64,
    usize,
) -> f64 = crate::object::js_native_call_method_by_id;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CALL_LATE_OWN_VALUE: unsafe extern "C-unwind" fn(
    f64,
    i64,
    i64,
    *const f64,
    usize,
) -> f64 = crate::object::js_call_late_own_value;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_NATIVE_CALL_METHOD_APPLY_BY_ID: unsafe extern "C-unwind" fn(f64, i64, i64) -> f64 =
    crate::object::js_native_call_method_apply_by_id;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ARRAY_DESTRUCTURE_NEEDS_ITERATOR: extern "C" fn(f64) -> i32 =
    crate::array::js_array_destructure_needs_iterator;

/// Validate and lower a manifest `f32` parameter.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_f32(value: f64) -> f32 {
    let number = strict_number(value, "Expected number for native f32 parameter");
    if number.is_finite() && (number < f32::MIN as f64 || number > f32::MAX as f64) {
        throw_type_error("Native f32 parameter is out of range");
    }
    number as f32
}

/// Validate and lower a manifest `i32` parameter.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_i32(value: f64) -> i32 {
    // Nearly every argument. What is no number is NaN here, equal to nothing.
    let whole = value as i32;
    if f64::from(whole) == value {
        return whole;
    }
    let number = strict_integer(
        value,
        "Expected int32-compatible number for native i32 parameter",
    );
    if number < i32::MIN as f64 || number > i32::MAX as f64 {
        throw_type_error("Native i32 parameter is out of range");
    }
    number as i32
}

/// Validate and lower a manifest `i8` parameter.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_i8(value: f64) -> i8 {
    let number = strict_integer(value, "Expected integer for native i8 parameter");
    if number < i8::MIN as f64 || number > i8::MAX as f64 {
        throw_type_error("Native i8 parameter is out of range");
    }
    number as i8
}

/// Validate and lower a manifest `i16` parameter.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_i16(value: f64) -> i16 {
    let number = strict_integer(value, "Expected integer for native i16 parameter");
    if number < i16::MIN as f64 || number > i16::MAX as f64 {
        throw_type_error("Native i16 parameter is out of range");
    }
    number as i16
}

/// Validate and lower a manifest `i64` parameter: a safe integer or a `bigint`.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_i64(value: f64) -> i64 {
    if JSValue::from_bits(value.to_bits()).is_bigint() {
        return js_native_abi_check_bigint_i64(value);
    }
    let number = strict_safe_integer(value, "Expected safe integer for native i64 parameter");
    number as i64
}

/// Validate and lower a manifest `u32` or standalone `buffer_len` parameter.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_u32(value: f64) -> u32 {
    // As in `js_native_abi_check_i32`.
    let whole = value as u32;
    if f64::from(whole) == value {
        return whole;
    }
    let number = strict_integer(
        value,
        "Expected uint32-compatible number for native u32 parameter",
    );
    if number < 0.0 || number > u32::MAX as f64 {
        throw_type_error("Native u32 parameter is out of range");
    }
    number as u32
}

/// Validate and lower a manifest `u8`/`byte` parameter.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_u8(value: f64) -> u8 {
    let number = strict_integer(value, "Expected integer for native u8 parameter");
    if number < 0.0 || number > u8::MAX as f64 {
        throw_type_error("Native u8 parameter is out of range");
    }
    number as u8
}

/// Validate and lower a manifest `u16` parameter.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_u16(value: f64) -> u16 {
    let number = strict_integer(value, "Expected integer for native u16 parameter");
    if number < 0.0 || number > u16::MAX as f64 {
        throw_type_error("Native u16 parameter is out of range");
    }
    number as u16
}

/// Validate and lower a manifest `u64` parameter: a safe integer or a `bigint`.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_u64(value: f64) -> u64 {
    if JSValue::from_bits(value.to_bits()).is_bigint() {
        return js_native_abi_check_bigint_u64(value);
    }
    let number = strict_safe_integer(value, "Expected safe integer for native u64 parameter");
    if number < 0.0 {
        throw_type_error("Native u64 parameter is out of range");
    }
    number as u64
}

/// The limbs of a `bigint` parameter; any other value throws.
fn strict_bigint<'a>(value: f64, message: &str) -> &'a [u64] {
    let js_value = JSValue::from_bits(value.to_bits());
    if !js_value.is_bigint() {
        throw_type_error(message);
    }
    // The caller reads the limbs at once, before anything can collect.
    unsafe { crate::bigint::BigIntHeader::all_limbs(js_value.as_bigint_ptr()) }
}

/// Validate and lower a `u64` parameter of a native file.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_bigint_u64(value: f64) -> u64 {
    let limbs = strict_bigint(value, "Expected a bigint for a native u64 parameter");
    match u64_from_limbs(limbs) {
        Some(value) => value,
        None => throw_type_error("Native u64 parameter is out of range"),
    }
}

/// The value of a `bigint` that fits in a `u64`.
pub(crate) fn u64_from_limbs(limbs: &[u64]) -> Option<u64> {
    // The highest limb carries the sign, so 2^63 and up needs a zero limb.
    match limbs.split_first() {
        None => Some(0),
        Some((&low, [])) if low >> 63 == 0 => Some(low),
        Some((&low, rest)) if !rest.is_empty() && rest.iter().all(|limb| *limb == 0) => Some(low),
        _ => None,
    }
}

/// The value of a `bigint` that fits in an `i64`.
pub(crate) fn i64_from_limbs(limbs: &[u64]) -> Option<i64> {
    let Some((&low, rest)) = limbs.split_first() else {
        return Some(0);
    };
    let sign = ((low as i64) >> 63) as u64;
    rest.iter().all(|limb| *limb == sign).then_some(low as i64)
}

/// Validate and lower an `i64` parameter of a native file.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_bigint_i64(value: f64) -> i64 {
    let limbs = strict_bigint(value, "Expected a bigint for a native i64 parameter");
    match i64_from_limbs(limbs) {
        Some(value) => value,
        None => throw_type_error("Native i64 parameter is out of range"),
    }
}

/// `BigInt(value)` for a native `i64` parameter: an integral Number in range
/// is its own answer, and everything else takes the two steps.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_to_bigint_i64(value: f64) -> i64 {
    match small_integer(value) {
        Some(integer) => integer,
        None => js_native_abi_check_bigint_i64(to_bigint(value)),
    }
}

/// `BigInt(value)` for a native `u64` parameter.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_to_bigint_u64(value: f64) -> u64 {
    match small_integer(value) {
        Some(integer) if integer >= 0 => integer as u64,
        _ => js_native_abi_check_bigint_u64(to_bigint(value)),
    }
}

/// The integer a Number is, up to 2^53 in magnitude. Every other kind of
/// value is a NaN pattern, which is in no range.
#[inline]
fn small_integer(value: f64) -> Option<i64> {
    const LIMIT: f64 = (1u64 << 53) as f64;
    let integer = value as i64;
    ((-LIMIT..=LIMIT).contains(&value) && integer as f64 == value).then_some(integer)
}

fn to_bigint(value: f64) -> f64 {
    let bigint = crate::bigint::js_bigint_from_f64(value);
    f64::from_bits(JSValue::bigint_ptr(bigint).bits())
}

/// Validate and lower a manifest `usize` parameter on 64-bit native targets.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_usize(value: f64) -> usize {
    let number = strict_safe_integer(value, "Expected safe integer for native usize parameter");
    if number < 0.0 {
        throw_type_error("Native usize parameter is out of range");
    }
    number as usize
}

/// Validate and lower a manifest `isize` parameter on 64-bit native targets.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_isize(value: f64) -> isize {
    strict_safe_integer(value, "Expected safe integer for native isize parameter") as isize
}

/// Materialize a signed 64-bit native value without silently rounding it.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_materialize_i64(value: i64) -> f64 {
    if value < MIN_SAFE_INTEGER as i64 || value > MAX_SAFE_INTEGER as i64 {
        throw_range_error("Native i64/isize value cannot be represented exactly as a number");
    }
    value as f64
}

/// Materialize an unsigned 64-bit native value without silently rounding it.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_materialize_u64(value: u64) -> f64 {
    if value > MAX_SAFE_INTEGER as u64 {
        throw_range_error("Native u64/usize value cannot be represented exactly as a number");
    }
    value as f64
}

/// Validate a manifest `string` parameter and return a raw StringHeader pointer.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_string_ptr(value: f64) -> i64 {
    let js_value = JSValue::from_bits(value.to_bits());
    if js_value.is_string() || js_value.is_short_string() {
        let ptr = crate::value::js_get_string_pointer_unified(value);
        if ptr != 0 {
            return ptr;
        }
    }
    throw_type_error("Expected string for native string parameter")
}

/// Validate a manifest `ptr` parameter and return the raw payload.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_ptr(value: f64) -> i64 {
    let bits = crate::value::flat_string_bits(value.to_bits());
    let js_value = JSValue::from_bits(bits);
    if js_value.is_pointer() || js_value.is_string() {
        return (bits & POINTER_MASK) as i64;
    }
    if !value.is_nan() && (0x10000..0x0001_0000_0000_0000).contains(&bits) && (bits & 0x7) == 0 {
        return bits as i64;
    }
    throw_type_error("Expected pointer-compatible value for native ptr parameter")
}

/// Validate and lower the data pointer half of a manifest `buffer+len` span.
///
/// Resolves a view (`new Uint8Array(arrayBuffer)`, `new Float32Array(ab, 16)`,
/// `slice`, `subarray`) to `backing_data + byteOffset` — the same storage JS
/// reads and writes go through — so a native callee that writes `len` bytes
/// touches the bytes the script observes, not the view's stale local copy
/// (#6515).
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_buffer_data_ptr(value: f64) -> *const u8 {
    strict_byte_span(value).0
}

/// Validate and lower the byte-length half of a manifest `buffer+len` span.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_buffer_byte_len(value: f64) -> usize {
    strict_byte_span(value).1
}

/// Data pointer half of a nullable `buffer+len` span: NULL for null/undefined.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_nullable_buffer_data_ptr(value: f64) -> *const u8 {
    nullable_byte_span(value).0
}

/// Byte-length half of a nullable `buffer+len` span: 0 for null/undefined.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_nullable_buffer_byte_len(value: f64) -> usize {
    nullable_byte_span(value).1
}

/// The array or typed array that a declared native function takes, as the
/// address of its header; 0 for `null` and `undefined`. A lazy JSON array gets
/// its elements here, which collects: the caller roots the result and takes
/// the elements with [`js_native_declared_array_data`] after its last such step.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_declared_array(value: f64) -> i64 {
    let js_value = JSValue::from_bits(value.to_bits());
    if js_value.is_null() || js_value.is_undefined() {
        return 0;
    }
    if js_value.is_pointer() {
        let addr = (value.to_bits() & POINTER_MASK) as usize;
        if crate::buffer::header::byte_cell_type(addr).is_some() {
            if crate::buffer::bytes::span(value, false).is_ok() {
                return addr as i64;
            }
        } else {
            let array = crate::array::clean_arr_ptr(value.to_bits() as *const _);
            if !array.is_null() {
                return array as i64;
            }
        }
    }
    throw_type_error("Expected an array for a native array parameter")
}

/// The first element of what [`js_native_declared_array`] answered. The
/// address holds until the next collection.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_declared_array_data(array: i64) -> *const u8 {
    if array == 0 {
        return std::ptr::null();
    }
    if crate::buffer::header::byte_cell_type(array as usize).is_some() {
        let value = crate::value::js_nanbox_pointer(array);
        return crate::buffer::bytes::span(value, false)
            .map_or(std::ptr::null(), |span| span.ptr.cast_const());
    }
    unsafe { crate::array::array_elements_ptr(array as *const crate::array::ArrayHeader) as _ }
}

/// Validate and unwrap a manifest `promise` parameter.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_promise(value: f64) -> i64 {
    if crate::promise::js_value_is_promise(value) == 0 {
        throw_type_error("Expected Promise for native promise parameter");
    }
    let ptr = JSValue::from_bits(value.to_bits()).as_pointer::<Promise>();
    ptr as i64
}

/// Validate a manifest `pod` fallback object and return its ObjectHeader pointer.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_abi_check_pod_object(value: f64) -> i64 {
    let js_value = JSValue::from_bits(value.to_bits());
    if !js_value.is_pointer() {
        throw_type_error("Expected object for native pod parameter");
    }
    let obj = js_value.as_pointer::<ObjectHeader>();
    if obj.is_null() || (obj as usize) < crate::gc::GC_HEADER_SIZE + 0x1000 {
        throw_type_error("Expected object for native pod parameter");
    }
    unsafe {
        let gc_header =
            (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let is_gc_object = crate::gc_type_is_object!((*gc_header).obj_type);
        let is_regular = crate::object::object_is_regular(obj);
        if !is_gc_object || !is_regular {
            throw_type_error("Expected object for native pod parameter");
        }
    }
    obj as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catch_runtime_throw(f: impl FnOnce()) -> bool {
        crate::exception::catch_js_throw(f).is_err()
    }

    fn boxed_ptr<T>(ptr: *const T) -> f64 {
        crate::value::js_nanbox_pointer(ptr as i64)
    }

    #[test]
    fn guards_for_32_bits_accept_exactly_their_whole_numbers() {
        for value in [0, 1, -1, i32::MIN, i32::MAX] {
            assert_eq!(js_native_abi_check_i32(f64::from(value)), value);
        }
        for value in [0, 1, 1 << 31, u32::MAX] {
            assert_eq!(js_native_abi_check_u32(f64::from(value)), value);
        }
        assert_eq!(js_native_abi_check_i32(-0.0), 0);
        assert_eq!(js_native_abi_check_u32(-0.0), 0);
        let strange = [0.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
        let others = [TAG_TRUE, TAG_FALSE, crate::value::TAG_UNDEFINED].map(f64::from_bits);
        for value in strange.into_iter().chain(others) {
            assert!(catch_runtime_throw(|| {
                js_native_abi_check_i32(value);
            }));
            assert!(catch_runtime_throw(|| {
                js_native_abi_check_u32(value);
            }));
        }
        for value in [-2_147_483_649.0, 2_147_483_648.0] {
            assert!(catch_runtime_throw(|| {
                js_native_abi_check_i32(value);
            }));
        }
        for value in [-1.0, 4_294_967_296.0] {
            assert!(catch_runtime_throw(|| {
                js_native_abi_check_u32(value);
            }));
        }
    }

    #[test]
    fn bigint_guards_accept_exactly_the_64_bit_values() {
        let bigint = |text: &str| {
            let big = crate::bigint::js_bigint_from_string(text.as_ptr(), text.len() as u32);
            crate::value::js_nanbox_bigint(big as i64)
        };
        for value in [0, 1, i64::MAX as u64, 1 << 63, u64::MAX] {
            let boxed = bigint(&value.to_string());
            assert_eq!(js_native_abi_check_bigint_u64(boxed), value);
        }
        for value in [0, -1, i64::MIN, i64::MAX] {
            let boxed = bigint(&value.to_string());
            assert_eq!(js_native_abi_check_bigint_i64(boxed), value);
        }
        for value in ["-1", "18446744073709551616", "-18446744073709551616"] {
            let boxed = bigint(value);
            assert!(catch_runtime_throw(|| {
                js_native_abi_check_bigint_u64(boxed);
            }));
        }
        for value in ["9223372036854775808", "-9223372036854775809"] {
            let boxed = bigint(value);
            assert!(catch_runtime_throw(|| {
                js_native_abi_check_bigint_i64(boxed);
            }));
        }
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_bigint_u64(1.0);
        }));
    }

    #[test]
    fn scalar_guards_reject_incompatible_js_values() {
        assert_eq!(js_native_abi_check_i8(-128.0), -128);
        assert_eq!(js_native_abi_check_i16(32_767.0), 32_767);
        assert_eq!(js_native_abi_check_i32(12.0), 12);
        assert_eq!(js_native_abi_check_u8(255.0), 255);
        assert_eq!(js_native_abi_check_u16(65_535.0), 65_535);
        assert_eq!(js_native_abi_check_u32(4_000_000_000.0), 4_000_000_000);
        assert_eq!(js_native_abi_check_isize(-42.0), -42);
        assert_eq!(
            js_native_abi_materialize_i64(MIN_SAFE_INTEGER as i64),
            MIN_SAFE_INTEGER
        );
        assert_eq!(
            js_native_abi_materialize_u64(MAX_SAFE_INTEGER as u64),
            MAX_SAFE_INTEGER
        );
        assert_eq!(js_native_abi_check_f32(6.25), 6.25f32);

        assert!(catch_runtime_throw(|| {
            js_native_abi_check_i32(1.5);
        }));
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_i8(128.0);
        }));
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_u16(-1.0);
        }));
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_u32(-1.0);
        }));
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_i64(MAX_SAFE_INTEGER + 2.0);
        }));
        assert!(catch_runtime_throw(|| {
            js_native_abi_materialize_i64(MAX_SAFE_INTEGER as i64 + 1);
        }));
        assert!(catch_runtime_throw(|| {
            js_native_abi_materialize_u64(MAX_SAFE_INTEGER as u64 + 1);
        }));
        assert!(catch_runtime_throw(|| {
            let s = crate::string::js_string_from_bytes(b"no".as_ptr(), 2);
            js_native_abi_check_f64(f64::from_bits(JSValue::string_ptr(s).bits()));
        }));
    }

    #[test]
    fn typed_f64_arg_guard_is_non_throwing_and_numeric_only() {
        assert_eq!(js_typed_f64_arg_guard(12.5), 1);
        assert_eq!(js_typed_f64_arg_to_raw(12.5), 12.5);

        let int32 = f64::from(-7);
        assert_eq!(js_typed_f64_arg_guard(int32), 1);
        assert_eq!(js_typed_f64_arg_to_raw(int32), -7.0);

        let s = crate::string::js_string_from_bytes(b"no".as_ptr(), 2);
        let string = f64::from_bits(JSValue::string_ptr(s).bits());
        assert_eq!(js_typed_f64_arg_guard(string), 0);
    }

    #[test]
    fn typed_i32_arg_guard_is_non_throwing_and_int32_only() {
        let tagged = f64::from(-7);
        assert_eq!(js_typed_i32_arg_guard(tagged), 1);
        assert_eq!(js_typed_i32_arg_to_raw(tagged), -7);

        assert_eq!(js_typed_i32_arg_guard(12.0), 1);
        assert_eq!(js_typed_i32_arg_to_raw(12.0), 12);
        assert_eq!(js_typed_i32_arg_guard(12.5), 0);
        assert_eq!(js_typed_i32_arg_guard(f64::NAN), 0);
        assert_eq!(js_typed_i32_arg_guard(f64::INFINITY), 0);
        assert_eq!(js_typed_i32_arg_guard(f64::NEG_INFINITY), 0);
        assert_eq!(js_typed_i32_arg_guard(i32::MAX as f64 + 1.0), 0);
        assert_eq!(js_typed_i32_arg_guard(i32::MIN as f64 - 1.0), 0);
        assert_eq!(js_typed_i32_arg_guard(i32::MAX as f64), 1);
        assert_eq!(js_typed_i32_arg_guard(i32::MIN as f64), 1);
        assert_eq!(js_typed_i32_arg_guard(f64::from_bits(TAG_TRUE)), 0);

        // `-0` must NOT reach a raw i32 slot: it is finite, integral and in
        // range, but there is no `-0` in the i32 domain, so a body that
        // returns its parameter unchanged would turn `-0` into `+0` on the
        // fast arm only. `+0` still passes.
        assert_eq!(js_typed_i32_arg_guard(-0.0), 0);
        assert_eq!(js_typed_i32_arg_guard(0.0), 1);
        assert_eq!(js_typed_i32_arg_to_raw(0.0), 0);

        let s = crate::string::js_string_from_bytes(b"no".as_ptr(), 2);
        let string = f64::from_bits(JSValue::string_ptr(s).bits());
        assert_eq!(js_typed_i32_arg_guard(string), 0);
    }

    #[test]
    fn typed_i1_arg_guard_is_non_throwing_and_boolean_only() {
        let t = f64::from_bits(TAG_TRUE);
        let f = f64::from_bits(TAG_FALSE);
        assert_eq!(js_typed_i1_arg_guard(t), 1);
        assert_eq!(js_typed_i1_arg_to_raw(t), 1);
        assert_eq!(js_typed_i1_arg_guard(f), 1);
        assert_eq!(js_typed_i1_arg_to_raw(f), 0);

        assert_eq!(js_typed_i1_arg_guard(1.0), 0);
        assert_eq!(js_typed_i1_arg_guard(f64::from(1)), 0);
        let s = crate::string::js_string_from_bytes(b"yes".as_ptr(), 3);
        let string = f64::from_bits(JSValue::string_ptr(s).bits());
        assert_eq!(js_typed_i1_arg_guard(string), 0);
    }

    #[test]
    fn typed_string_arg_guard_is_non_throwing_and_string_only() {
        let heap = crate::string::js_string_from_bytes(b"heap".as_ptr(), 4);
        let heap_boxed = f64::from_bits(JSValue::string_ptr(heap).bits());
        assert_eq!(js_typed_string_arg_guard(heap_boxed), 1);
        assert_eq!(js_typed_string_arg_to_raw(heap_boxed), heap as i64);

        let short = f64::from_bits(JSValue::try_short_string(b"id").unwrap().bits());
        assert_eq!(js_typed_string_arg_guard(short), 1);
        assert_ne!(js_typed_string_arg_to_raw(short), 0);

        assert_eq!(js_typed_string_arg_guard(42.0), 0);
        assert_eq!(js_typed_string_arg_guard(f64::from(7)), 0);
        assert_eq!(js_typed_string_arg_guard(f64::from_bits(TAG_TRUE)), 0);
    }

    #[test]
    fn string_guard_requires_actual_js_string() {
        let s = crate::string::js_string_from_bytes(b"ok".as_ptr(), 2);
        let boxed = f64::from_bits(JSValue::string_ptr(s).bits());
        assert_eq!(js_native_abi_check_string_ptr(boxed), s as i64);

        let short = f64::from_bits(JSValue::try_short_string(b"id").unwrap().bits());
        assert_ne!(js_native_abi_check_string_ptr(short), 0);

        assert!(catch_runtime_throw(|| {
            js_native_abi_check_string_ptr(42.0);
        }));
    }

    #[test]
    fn buffer_span_guards_require_registered_buffer() {
        let buf = crate::buffer::js_buffer_alloc(3, 0);
        let boxed = boxed_ptr(buf);
        assert_eq!(
            js_native_abi_check_buffer_data_ptr(boxed),
            crate::buffer::bytes::no_gc(
                |_| crate::buffer::bytes::span(boxed, false).unwrap().ptr as *const u8
            )
        );
        assert_eq!(js_native_abi_check_buffer_byte_len(boxed), 3);

        let object = crate::object::js_object_alloc(0, 0);
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_buffer_data_ptr(boxed_ptr(object));
        }));
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_buffer_byte_len(42.0);
        }));
    }

    // #6515: a `Uint8Array` view over an `ArrayBuffer` is a registered view
    // with a distinct header; the backing ArrayBuffer owns the shared bytes.
    // The `buffer+len` data pointer must resolve to the same backing window
    // as every runtime accessor.
    #[test]
    fn buffer_data_ptr_resolves_view_over_arraybuffer_to_backing() {
        let ab = crate::buffer::js_array_buffer_new(64);
        let view = crate::buffer::js_uint8array_new(boxed_ptr(ab));
        assert_ne!(view as usize, ab as usize, "view must be a distinct header");

        // Both access paths resolve to the same shared storage.
        let resolved = js_native_abi_check_buffer_data_ptr(boxed_ptr(view));
        crate::buffer::bytes::no_gc(|_| {
            assert_eq!(
                resolved,
                crate::buffer::bytes::span(boxed_ptr(ab), false)
                    .unwrap()
                    .ptr as *const u8
            );
            assert_eq!(
                resolved,
                crate::buffer::bytes::span(boxed_ptr(view), false)
                    .unwrap()
                    .ptr as *const u8
            );
        });
        assert_ne!(resolved, unsafe {
            (view as *const u8).add(crate::codegen_abi::BYTES_STORE)
        });
        assert_eq!(js_native_abi_check_buffer_byte_len(boxed_ptr(view)), 64);

        // End-to-end: a native write through the resolved pointer is observed
        // by a JS-value index read of the view. Before the fix this read 0 —
        // the byte landed in the view's copy while the read came from `ab`.
        unsafe {
            *(resolved as *mut u8) = 0xAB;
        }
        assert_eq!(
            crate::buffer::js_buffer_index_get_value(view, 0),
            0xAB as f64
        );

        // Offset views (`new Uint8Array(ab, 16, 8)`) resolve to
        // `backing_data + byteOffset`, and the write is visible at the
        // absolute backing offset too.
        let with_offset = crate::buffer::js_uint8array_view(boxed_ptr(ab), 16.0, 8.0);
        let resolved_off = js_native_abi_check_buffer_data_ptr(boxed_ptr(with_offset));
        assert_eq!(resolved_off, unsafe {
            crate::buffer::bytes::no_gc(|_| {
                crate::buffer::bytes::span(boxed_ptr(ab), false)
                    .unwrap()
                    .ptr
                    .add(16) as *const u8
            })
        });
        assert_eq!(
            js_native_abi_check_buffer_byte_len(boxed_ptr(with_offset)),
            8
        );
        unsafe {
            *(resolved_off as *mut u8) = 0xCD;
        }
        assert_eq!(
            crate::buffer::js_buffer_index_get_value(with_offset, 0),
            0xCD as f64
        );
        assert_eq!(
            crate::buffer::js_buffer_index_get_value(ab, 16),
            0xCD as f64
        );

        // A standalone `new Uint8Array(64)` is not a view: it keeps resolving
        // to its own storage (the working case in the report).
        let standalone = crate::buffer::js_uint8array_alloc(64);
        assert_eq!(
            js_native_abi_check_buffer_data_ptr(boxed_ptr(standalone)),
            crate::buffer::bytes::no_gc(
                |_| crate::buffer::bytes::span(boxed_ptr(standalone), false)
                    .unwrap()
                    .ptr as *const u8
            )
        );

        // Detach invalidates every view's span before releasing backing pages;
        // there is no private snapshot to fall back to in a header-only view.
        crate::buffer::detach_array_buffer(ab as usize);
        assert_eq!(js_native_abi_check_buffer_byte_len(boxed_ptr(view)), 0);
        assert_eq!(
            js_native_abi_check_buffer_byte_len(boxed_ptr(with_offset)),
            0
        );
        assert_eq!(
            js_native_abi_check_buffer_data_ptr(boxed_ptr(view)),
            std::ptr::null()
        );
    }

    // `buffer+len` takes every byte-bearing value: the span is the view's own
    // first byte and its BYTE length (elements x BYTES_PER_ELEMENT).
    #[test]
    fn buffer_span_accepts_every_typed_array_kind_by_byte_length() {
        use crate::typedarray::*;
        for (kind, size) in [
            (KIND_INT8, 1),
            (KIND_UINT8, 1),
            (KIND_UINT8_CLAMPED, 1),
            (KIND_INT16, 2),
            (KIND_UINT16, 2),
            (KIND_FLOAT16, 2),
            (KIND_INT32, 4),
            (KIND_UINT32, 4),
            (KIND_FLOAT32, 4),
            (KIND_FLOAT64, 8),
            (KIND_BIGINT64, 8),
            (KIND_BIGUINT64, 8),
        ] {
            let ta = js_typed_array_new_empty(kind as i32, 3);
            let boxed = boxed_ptr(ta);
            let expected = crate::buffer::bytes::no_gc(|_| {
                crate::buffer::bytes::span(boxed, false).unwrap().ptr as *const u8
            });
            assert_eq!(
                js_native_abi_check_buffer_data_ptr(boxed),
                expected,
                "kind {kind}"
            );
            assert_eq!(
                js_native_abi_check_buffer_byte_len(boxed),
                3 * size,
                "kind {kind}"
            );
            assert_eq!(
                js_native_abi_check_nullable_buffer_byte_len(boxed),
                3 * size,
                "kind {kind}"
            );
        }

        // A DataView over an offset window of an ArrayBuffer.
        let ab = crate::buffer::js_array_buffer_new(32);
        let dv = crate::buffer::js_data_view_new(boxed_ptr(ab), 8.0, 12.0);
        let base = js_native_abi_check_buffer_data_ptr(boxed_ptr(ab));
        assert_eq!(js_native_abi_check_buffer_byte_len(boxed_ptr(ab)), 32);
        assert_eq!(
            js_native_abi_check_buffer_data_ptr(dv),
            base.wrapping_add(8)
        );
        assert_eq!(js_native_abi_check_buffer_byte_len(dv), 12);
    }

    #[test]
    fn buffer_span_nullability_is_the_descriptors_choice() {
        let null = f64::from_bits(crate::value::TAG_NULL);
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        for absent in [null, undefined] {
            assert_eq!(
                js_native_abi_check_nullable_buffer_data_ptr(absent),
                std::ptr::null()
            );
            assert_eq!(js_native_abi_check_nullable_buffer_byte_len(absent), 0);
            assert!(catch_runtime_throw(|| {
                js_native_abi_check_buffer_data_ptr(absent);
            }));
            assert!(catch_runtime_throw(|| {
                js_native_abi_check_buffer_byte_len(absent);
            }));
        }
        // Nullable admits null and undefined only, not other non-buffers.
        let object = crate::object::js_object_alloc(0, 0);
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_nullable_buffer_data_ptr(boxed_ptr(object));
        }));
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_nullable_buffer_byte_len(0.0);
        }));
    }

    #[test]
    fn a_declared_array_is_its_elements_whatever_holds_them() {
        let data = |value| js_native_declared_array_data(js_native_declared_array(value));
        for absent in [crate::value::TAG_NULL, crate::value::TAG_UNDEFINED] {
            assert!(data(f64::from_bits(absent)).is_null());
        }
        let mut array = crate::array::js_array_alloc(2);
        for i in 0..40 {
            array = crate::array::js_array_push_f64(array, f64::from(i) + 0.5);
        }
        let elements = data(boxed_ptr(array)) as *const f64;
        for i in 0..40u32 {
            assert_eq!(unsafe { *elements.add(i as usize) }, f64::from(i) + 0.5);
        }
        let bytes = crate::buffer::js_array_buffer_new(32);
        let view = crate::buffer::js_data_view_new(boxed_ptr(bytes), 8.0, 12.0);
        assert_eq!(data(view), js_native_abi_check_buffer_data_ptr(view));
        for wrong in [1.0, boxed_ptr(crate::object::js_object_alloc(0, 0))] {
            assert!(catch_runtime_throw(|| {
                js_native_declared_array(wrong);
            }));
        }
    }

    #[test]
    fn promise_guard_rejects_non_promises() {
        let promise = crate::promise::js_promise_new();
        let boxed = boxed_ptr(promise);
        assert_eq!(js_native_abi_check_promise(boxed), promise as i64);

        let object = crate::object::js_object_alloc(0, 0);
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_promise(boxed_ptr(object));
        }));
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_promise(0.0);
        }));
    }

    #[test]
    fn pod_object_guard_rejects_non_objects() {
        let object = crate::object::js_object_alloc(0, 1);
        let boxed = boxed_ptr(object);
        assert_eq!(js_native_abi_check_pod_object(boxed), object as i64);

        let buffer = crate::buffer::js_buffer_alloc(3, 0);
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_pod_object(boxed_ptr(buffer));
        }));
        assert!(catch_runtime_throw(|| {
            js_native_abi_check_pod_object(42.0);
        }));
    }
}
