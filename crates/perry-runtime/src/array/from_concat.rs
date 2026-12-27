//! `Array.from` API-level validation + mapped-call semantics (#2773) and the
//! spec-complete variadic, non-mutating `Array.prototype.concat` (#2805).
//!
//! These are the JS-API entry points. The low-level materialization helpers
//! (`js_array_clone`, `js_array_from_arraylike`, ...) stay in their own
//! modules; this module layers the spec validation (`TypeError` for nullish
//! sources, callability checks, `Symbol.isConcatSpreadable`) on top of them.
use super::generic::to_object;
use super::{
    clean_arr_ptr, js_array_alloc, js_array_clone, js_array_is_array, js_array_push_f64,
    js_array_set_f64_extend, ArrayHeader,
};
use crate::closure::ClosureHeader;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::value::JSValue;

mod proxy_from;

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;

/// Throw `TypeError: <receiver> is not iterable` (matches Node's wording for
/// nullish `Array.from` / `Uint8Array.from` sources).
#[cold]
fn throw_not_iterable(receiver: &str) -> ! {
    let msg = format!(
        "{} is not iterable (cannot read property Symbol(Symbol.iterator))",
        receiver
    );
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str));
}

/// Throw `TypeError: <value> is not a function` for a non-callable mapFn,
/// matching Node's `Array.from([1], 1)` → "number 1 is not a function".
#[cold]
fn throw_map_fn_not_callable(map_fn: f64) -> ! {
    let value_str = {
        let sp = crate::value::js_jsvalue_to_string(map_fn);
        if sp.is_null() {
            String::new()
        } else {
            unsafe {
                let header = &*(sp as *const crate::string::StringHeader);
                let bytes_ptr =
                    (sp as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
                let slice = std::slice::from_raw_parts(bytes_ptr, header.byte_len as usize);
                std::str::from_utf8(slice).unwrap_or("").to_string()
            }
        }
    };
    let jv = JSValue::from_bits(map_fn.to_bits());
    let type_name = if jv.is_null() || jv.is_pointer() {
        "object"
    } else if jv.is_any_string() {
        // Both string representations, not just the heap one: a short (SSO)
        // mapper used to report `number x is not a function`. `is_any_string`
        // covers STRING_TAG and SHORT_STRING_TAG, so the message matches Node
        // for every length.
        "string"
    } else {
        "number"
    };
    let msg = format!("{} {} is not a function", type_name, value_str);
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str));
}

/// `Array.from(source)` — the non-mapped form. Per ECMA-262 §23.1.2.1,
/// `null`/`undefined` sources throw `TypeError` (they have no
/// `Symbol.iterator`), while numbers/booleans/symbols are non-iterable
/// non-objects that materialize to an empty array. All valid object/iterable
/// sources delegate to the existing `js_array_clone` materialization (which
/// covers arrays, sets, maps, strings, typed arrays, buffers, iterators, and
/// array-likes).
///
/// Takes the raw NaN-boxed f64 value (NOT a pre-unboxed pointer) so it can
/// inspect the tag bits before stripping.
/// #9846: is `value` a String / Set / Map whose `Array.from` element copy is
/// observable: its iterator prototype has escaped to user code, or (a Set /
/// Map) its `@@iterator` may not be the intrinsic one? See the call site in
/// [`js_array_from_value`].
fn array_from_family_not_pristine(value: f64) -> bool {
    let jsv = crate::value::JSValue::from_bits(value.to_bits());
    if jsv.is_any_string() {
        return crate::object::iterator_prototypes::string_iteration_not_pristine();
    }
    collection_iteration_not_pristine(value)
}

/// [`array_from_family_not_pristine`] of a Set or a Map; false for any other
/// value.
fn collection_iteration_not_pristine(value: f64) -> bool {
    let raw = crate::value::js_nanbox_get_pointer(value) as usize;
    if raw == 0 {
        return false;
    }
    let dirty = if crate::set::is_registered_set(raw) {
        crate::object::iterator_prototypes::set_iteration_not_pristine()
    } else if crate::map::is_registered_map(raw) {
        crate::object::iterator_prototypes::map_iteration_not_pristine()
    } else {
        return false;
    };
    dirty || crate::object::map_set_subclass::plain_collection_default_iteration(value).is_none()
}

/// A source value `ToObject` boxes into a `Number` / `Boolean` / `Symbol` /
/// `BigInt` wrapper: not a string (its own paths), not a pointer-shaped
/// reference, and not a registered class ref (which shares the INT32 tag with
/// small integers, #6454). #13486: `Array.from` must GetMethod these through
/// the wrapper's prototype chain instead of reinterpreting the primitive's
/// raw bits as a heap address.
pub(crate) fn boxed_primitive_source(value: f64, bits: u64) -> bool {
    let jsv = JSValue::from_bits(bits);
    if unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        return true;
    }
    if jsv.is_any_string() || jsv.is_reference() {
        return false;
    }
    if jsv.is_bool() || jsv.is_bigint() {
        return true;
    }
    // Numbers: real doubles and INT32-tagged small integers — the latter are
    // bit-identical to a registered class ref, so the registry decides.
    (jsv.is_number()) && crate::object::class_ref_id(value).is_none()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_from_value(boxed: f64) -> *mut ArrayHeader {
    let bits = boxed.to_bits();
    if bits == TAG_UNDEFINED {
        throw_not_iterable("undefined");
    }
    if bits == TAG_NULL {
        throw_not_iterable("object null");
    }
    // An inline SHORT_STRING_TAG (SSO) value's payload is the characters
    // themselves, not an address, but it passes the `>= 0x7FF8` test below and
    // the mask then yields a bogus pointer — `Array.from("ab" + "c")`
    // segfaulted. Materialize to a heap StringHeader so every pointer
    // extraction downstream is valid; the per-codepoint path in
    // `js_array_clone` then behaves exactly as it does for a literal.
    // Array.from uses GetMethod: null/undefined iterator members mean the
    // indexed array-like operation, while other methods drive their protocol.
    // The layout-proven intrinsic dense walk shares spread's bulk element copy.
    if crate::value::addr_class::pointer_value_header(bits)
        .is_some_and(|header| crate::gc_type_is_array!(header.obj_type))
    {
        if super::flat_clone::dense_spread_source(boxed).is_some() {
            return super::flat_clone::dense_spread_copy(boxed);
        }
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let result = array_from_full(undefined, boxed, undefined, undefined);
        return crate::value::js_nanbox_get_pointer(result) as *mut ArrayHeader;
    }
    // #9846: the Map / Set / String families have the same hole. Their arms end
    // in `js_array_clone`'s element copies (the Set backing, the Map entry
    // pairs, the string's codepoint cut), none of which calls `.next()`, so a
    // patched `%SetIteratorPrototype%.next` was invisible to `Array.from(set)`
    // exactly as it was to `[...set]`. `array_from_spread_value` is the one
    // implementation that declines those copies on the escape signal; delegate
    // to it rather than restate the decision here. A Map or a Set whose
    // `@@iterator` is nullish is array-like here and an error there, so it
    // takes the complete algorithm.
    if collection_iteration_not_pristine(boxed) {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let result = array_from_full(undefined, boxed, undefined, undefined);
        return crate::value::js_nanbox_get_pointer(result) as *mut ArrayHeader;
    }
    if array_from_family_not_pristine(boxed) {
        return crate::array::js_array_clone_for_spread(boxed);
    }

    let jsval = crate::value::JSValue::from_bits(bits);
    if jsval.is_short_string() {
        let hdr = crate::string::js_string_materialize_to_heap(boxed);
        if !hdr.is_null() {
            return js_array_from_value(crate::value::js_nanbox_string(hdr as i64));
        }
    }
    // #6454: `Array.from(SomeClass)` where the class DECLARATION (an
    // INT32-tagged ClassRef) carries a — possibly inherited, #36/#321 —
    // `[Symbol.iterator]`: drive it. A class WITHOUT one falls through to the
    // non-iterable branch below (node: `Array.from(class C {})` → `[]` via the
    // array-like path, not a throw — unlike spread/for-of).
    if crate::object::class_ref_id(boxed).is_some()
        && crate::symbol::class_ref_resolves_iterator(boxed)
    {
        let iter = crate::symbol::js_get_iterator(boxed);
        return crate::array::js_iterator_to_array(iter);
    }
    // #13486: a primitive source (number / boolean / symbol / bigint) is not a
    // pointer: GetMethod must consult its wrapper's prototype chain — a patched
    // `Number.prototype[Symbol.iterator]` drives iteration, an unpatched one
    // answers undefined and the array-like branch yields `[]` — and the raw
    // bits must never reach the pointer tail below. The spec-complete
    // algorithm already implements every case.
    if boxed_primitive_source(boxed, bits) {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let result = array_from_full(undefined, boxed, undefined, undefined);
        return crate::value::js_nanbox_get_pointer(result) as *mut ArrayHeader;
    }
    // Strings handled inside js_array_clone:
    //  - strings → per-codepoint materialization.
    // Pointers (objects/arrays/iterables) materialize via js_array_clone.
    // Primitives were routed to the spec-complete algorithm above (#13486).
    let ptr_bits = if (bits >> 48) >= 0x7FF8 {
        (bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else {
        bits as usize
    };
    let obj = ptr_bits as *const crate::object::ObjectHeader;
    if crate::object::is_arguments_object(obj) {
        if unsafe { super::iterator::arguments_walk_is_intrinsic(obj) }
            && let Some(arr) = unsafe { crate::object::arguments_object_to_array(obj) }
        {
            return arr;
        }
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let result = array_from_full(undefined, boxed, undefined, undefined);
        return crate::value::js_nanbox_get_pointer(result) as *mut ArrayHeader;
    }
    // A raw ArrayBuffer / SharedArrayBuffer / DataView is NOT array-like: it
    // has no `length` property and no [[Symbol.iterator]], so
    // `Array.from(arrayBuffer)` takes the array-like branch with length 0 and
    // yields an empty array, rather than materializing its bytes (test262
    // Array/from/items-is-arraybuffer). Node Buffers and typed arrays ARE
    // array-like / iterable and still materialize their elements via
    // js_array_clone below — only the backing ArrayBuffer is registered here,
    // and Array.from receives the typed-array/Buffer pointer, not the backing
    // buffer. (Spread `[...arrayBuffer]` goes through js_array_clone_for_spread,
    // not this path, so its separate semantics are unaffected.)
    if ptr_bits != 0 && crate::buffer::is_non_indexed_buffer_view(ptr_bits) {
        return js_array_alloc(0);
    }
    js_array_clone(ptr_bits as *const ArrayHeader)
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAY_FROM_VALUE: extern "C" fn(f64) -> *mut ArrayHeader = js_array_from_value;

/// `Array.from(source, mapFn, thisArg)` — the mapped form. Throws for nullish
/// sources (like the non-mapped form), validates that `mapFn` is callable,
/// then materializes the source and calls `mapFn(value, index)` for each
/// element with `thisArg` bound as the function's `this`.
///
/// All three arguments are raw NaN-boxed f64 values. `this_arg` may be
/// `undefined` (no binding).
#[unsafe(no_mangle)]
pub extern "C" fn js_array_from_mapped(
    src_boxed: f64,
    map_fn: f64,
    this_arg: f64,
) -> *mut ArrayHeader {
    // The `this` value for a direct `Array.from(items, mapFn)` call is the
    // `%Array%` intrinsic, so the result is always a plain Array — drive the
    // spec algorithm with no constructor and unbox the array pointer.
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let result = array_from_full(undefined, src_boxed, map_fn, this_arg);
    clean_arr_ptr(crate::value::js_nanbox_get_pointer(result) as *const ArrayHeader)
        as *mut ArrayHeader
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAY_FROM_MAPPED: extern "C" fn(f64, f64, f64) -> *mut ArrayHeader =
    js_array_from_mapped;

/// Validate a mapFn argument is callable, returning its `ClosureHeader*`.
/// Throws `TypeError` for any non-callable value.
fn resolve_callable(map_fn: f64) -> *const ClosureHeader {
    let jv = JSValue::from_bits(map_fn.to_bits());
    if jv.is_pointer() {
        let ptr = jv.as_pointer::<ClosureHeader>();
        if !ptr.is_null() && crate::closure::is_closure_ptr(ptr as usize) {
            return ptr;
        }
    }
    throw_map_fn_not_callable(map_fn);
}

/// `Array.prototype.concat(...args)` — spec-complete, non-mutating.
///
/// Returns a NEW array; the receiver is never mutated. Each argument is
/// appended in order, spreading per ECMA-262 §23.1.3.1 / IsConcatSpreadable:
///   - the receiver and array arguments spread by default,
///   - an array with `Symbol.isConcatSpreadable === false` is a single element,
///   - a non-array object with `Symbol.isConcatSpreadable === true` is spread
///     as an array-like (`length` + indexed reads),
///   - every other value (primitives, plain objects) is a single element.
///
/// `args_ptr` points at `count` raw NaN-boxed f64 argument values (alloca buffer
/// built by codegen / passed straight from the dynamic dispatcher).
#[unsafe(no_mangle)]
pub extern "C" fn js_array_concat_variadic(
    recv: *const ArrayHeader,
    args_ptr: *const f64,
    count: i32,
) -> *mut ArrayHeader {
    // Defensive receiver re-dispatch: a variable whose STATIC type was
    // inferred `Array` but was reassigned to a plain object at runtime
    // (`var x = [0]; … x = {0: 0}; x.concat()`, test262 S15.4.4.4_A3_T1)
    // reaches this dense entry with an ObjectHeader — reading it as an
    // ArrayHeader spreads garbage. Route plain objects/closures through the
    // generic array-like engine instead.
    {
        let raw = recv as usize;
        if raw >= crate::gc::GC_HEADER_SIZE + 0x1000 {
            let obj_type = unsafe {
                let hdr =
                    (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
                (*hdr).obj_type
            };
            if crate::gc_type_is_object!(obj_type) || obj_type == crate::gc::GC_TYPE_CLOSURE {
                let recv_value = f64::from_bits(JSValue::pointer(recv as *const u8).bits());
                let result = crate::array::js_arraylike_concat(recv_value, args_ptr, count);
                return crate::value::js_nanbox_get_pointer(result) as *mut ArrayHeader;
            }
        }
    }
    // ECMA-262 §23.1.3.5 step 2: ArraySpeciesCreate(O, 0) runs BEFORE any
    // element is read — it fires the receiver's `constructor` / `@@species`
    // accessors (propagating a poisoned-getter throw) and throws TypeError on
    // a non-constructor species (test262 concat/create-ctor-poisoned,
    // create-ctor-non-object, create-non-array).
    let recv_value = f64::from_bits(JSValue::pointer(recv as *const u8).bits());
    // #6386: size the result once. The hint is pure header peeks
    // (unobservable), so it runs before the observable species resolution
    // without reordering anything the spec sequences.
    let cap_hint = unsafe { concat_capacity_hint(recv, args_ptr, count) };
    if !unsafe { crate::array::species::default_species_is_certain(recv_value) } {
        // The full resolution can run user code (a `constructor` getter, the
        // species constructor): the receiver and the arguments are rooted
        // there, and the result may be any object.
        return unsafe { concat_with_species(recv, args_ptr, count, cap_hint) };
    }
    // The default species: ArrayCreate(0), sized once (#6386).
    let result = unsafe { crate::array::species::default_species_array(0, cap_hint) };
    // #6386 all-dense bulk path: the DEFAULT species ran (so the result is
    // fresh, empty, and unfrozen — a custom `@@species` ctor can return a
    // plain-typed array that is none of those; that is `concat_with_species`).
    // When the spreadable gate is closed, and every source is a plain dense
    // hole-free array (or a non-pointer single value), fill the pre-sized
    // result with one copy pass and ONE layout/barrier rebuild — no
    // per-source rebuild, no spreadable reads, no growth. Falls through
    // (result still empty) when anything exotic shows up.
    if !crate::symbol::concat_spreadable_symbol_ever_set() {
        if let Some(out) = unsafe { try_concat_all_dense(result, recv, args_ptr, count) } {
            return out;
        }
    }
    // Spreading can run getters that collect: root the arguments before the
    // first append and read them back from the roots.
    let scope = crate::gc::RuntimeHandleScope::new();
    let arg_handles = if args_ptr.is_null() || count <= 0 {
        Vec::new()
    } else {
        scope.root_nanbox_f64_slice(unsafe { std::slice::from_raw_parts(args_ptr, count as usize) })
    };
    // The receiver itself is always spread (it's the array on which `.concat`
    // was invoked). Materialize a clone to read its elements safely.
    let mut result = append_spread_array(result, recv as *const ArrayHeader);
    for handle in &arg_handles {
        result = append_concat_arg(result, handle.get_nanbox_f64());
    }
    result
}

/// `concat` for a receiver whose species needs the full resolution
/// (ECMA-262 §23.1.3.2): `ArraySpeciesCreate(O, 0)` first, then the elements,
/// then `Set(A, "length", n, true)`. The default species (an own
/// `constructor` that is `Array`, an undefined or null `@@species`) fills its
/// plain array directly. For a species constructor's result the elements are
/// gathered in a plain staging array and then defined on the result with
/// CreateDataPropertyOrThrow, a hole staying absent.
#[cold]
#[inline(never)]
unsafe fn concat_with_species(
    recv: *const ArrayHeader,
    args_ptr: *const f64,
    count: i32,
    cap_hint: u32,
) -> *mut ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_handle = scope.root_raw_const_ptr(recv);
    // `args_ptr` is caller-owned raw storage a moving collection cannot
    // rewrite: root every argument before the species constructor runs.
    let arg_handles = if args_ptr.is_null() || count <= 0 {
        Vec::new()
    } else {
        scope.root_nanbox_f64_slice(std::slice::from_raw_parts(args_ptr, count as usize))
    };
    let recv_value =
        recv_handle.with_const_ptr::<u8, _>(|recv| f64::from_bits(JSValue::pointer(recv).bits()));
    let (result_box, species_was_default) =
        crate::array::species::array_species_create_with_capacity(recv_value, 0, cap_hint);
    let result_handle = scope.root_nanbox_f64(result_box);
    let staging = if species_was_default {
        crate::value::js_nanbox_get_pointer(result_box) as *mut ArrayHeader
    } else {
        js_array_alloc(cap_hint)
    };
    let staging_handle = scope.root_raw_mut_ptr(staging);
    let grown = staging_handle.with_mut_ptr::<ArrayHeader, _>(|staging| {
        recv_handle.with_const_ptr::<ArrayHeader, _>(|recv| append_spread_array(staging, recv))
    });
    staging_handle.set_raw_mut_ptr(grown);
    for handle in &arg_handles {
        let grown = staging_handle.with_mut_ptr::<ArrayHeader, _>(|staging| {
            append_concat_arg(staging, handle.get_nanbox_f64())
        });
        staging_handle.set_raw_mut_ptr(grown);
    }
    if species_was_default {
        return staging_handle.with_mut_ptr::<ArrayHeader, _>(|staging| staging);
    }
    let len = staging_handle.with_mut_ptr::<ArrayHeader, _>(|staging| (*staging).length) as usize;
    let value_handle = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    for i in 0..len {
        // The element is read out before species_result_define can run user code.
        let Some(v) = staging_handle.with_mut_ptr::<ArrayHeader, _>(|staging| {
            (i < (*staging).capacity as usize).then(|| {
                *(crate::array::array_elements_ptr(staging as *const ArrayHeader) as *const f64)
                    .add(i)
            })
        }) else {
            break; // past the backing store: holes
        };
        if v.to_bits() == crate::value::TAG_HOLE {
            continue;
        }
        value_handle.set_nanbox_f64(v);
        crate::array::species::species_result_define(
            result_handle.get_nanbox_f64(),
            i,
            value_handle.get_nanbox_f64(),
        );
    }
    crate::array::species::species_result_set_length(result_handle.get_nanbox_f64(), len);
    crate::value::js_nanbox_get_pointer(result_handle.get_nanbox_f64()) as *mut ArrayHeader
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAY_CONCAT_VARIADIC: extern "C" fn(
    *const ArrayHeader,
    *const f64,
    i32,
) -> *mut ArrayHeader = js_array_concat_variadic;

/// Append a single concat argument to `result`, applying spreadability rules.
pub(crate) fn append_concat_arg(result: *mut ArrayHeader, value: f64) -> *mut ArrayHeader {
    let bits = value.to_bits();
    let jv = JSValue::from_bits(bits);
    if !jv.is_pointer() {
        // Primitive (number / bool / undefined / null / string-by-tag): one element.
        return js_array_push_f64(result, value);
    }
    // The `@@isConcatSpreadable` getter and the array-like reads below run
    // user code that can collect: the result and the value live in handles.
    let scope = crate::gc::RuntimeHandleScope::new();
    let result_h = scope.root_raw_mut_ptr(result);
    let value_h = scope.root_nanbox_f64(value);
    let (spreadable, result) =
        result_h.across_mut::<ArrayHeader, _>(|| read_concat_spreadable(value));
    let value = value_h.get_nanbox_f64();
    let raw_addr = (value.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;

    // `class X extends Array` — the instance is object-backed, so the dense
    // `ArrayHeader` spread below would misread it. `js_array_is_array` reports
    // true for it, so intercept before that branch and spread a dense snapshot
    // of its elements (honoring an explicit `@@isConcatSpreadable === false`).
    if crate::array::is_array_subclass_instance(value) {
        if spreadable == Some(false) {
            return js_array_push_f64(result, value);
        }
        let (snap, result) = result_h
            .across_mut::<ArrayHeader, _>(|| crate::array::array_subclass_dense_snapshot(value));
        let snap_ptr = (snap.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *const ArrayHeader;
        return append_spread_array(result, snap_ptr);
    }

    // #2879: a typed array is NOT concat-spreadable. `IsConcatSpreadable`
    // (ECMA-262 §23.1.3.1 step 2) falls back to `IsArray`, and `IsArray` is
    // FALSE for a TypedArray — node appends `new Uint8Array([3,4])` as one
    // element, giving `[1,2,Uint8Array(2)]`.
    //
    // Checked before the `is_array` branch because this runtime's
    // `js_array_is_array` answers true for a typed array, so it took the spread
    // path — and that spread runs through `js_array_concat`, whose
    // `clean_arr_ptr` nulls a tracked typed array. The argument contributed
    // nothing and vanished: `[1,2].concat(u8)` returned `[1,2]`. An explicit
    // `@@isConcatSpreadable === true` still opts in below, which is the one way
    // the spec does spread one.
    if spreadable != Some(true)
        && (crate::typedarray_hook_slots::lookup_typed_array_kind(raw_addr).is_some()
            || crate::buffer::is_registered_buffer(raw_addr))
    {
        return js_array_push_f64(result, value);
    }

    // Arrays (and set/map/buffer that concat treats array-like via
    // js_array_concat) spread by default, unless @@isConcatSpreadable === false.
    let is_array = js_array_is_array(value).to_bits() == 0x7FFC_0000_0000_0004;
    if is_array {
        if spreadable == Some(false) {
            return js_array_push_f64(result, value);
        }
        return append_spread_array(result, raw_addr as *const ArrayHeader);
    }
    // Non-array object explicitly marked spreadable → spread as array-like.
    if spreadable == Some(true) {
        let (arr, result) = result_h.across_mut::<ArrayHeader, _>(|| unsafe {
            super::js_array_from_arraylike(raw_addr as *const crate::object::ObjectHeader)
        });
        return append_spread_array(result, arr as *const ArrayHeader);
    }
    // Everything else (plain object, function, etc.) is a single element.
    js_array_push_f64(result, value)
}

/// Read `value[Symbol.isConcatSpreadable]`. Returns `Some(true)`/`Some(false)`
/// when the property is a defined boolean (using JS truthiness), or `None` when
/// the property is absent/undefined (→ default behavior).
fn read_concat_spreadable(value: f64) -> Option<bool> {
    // #6386 fast path: while no `Symbol.isConcatSpreadable` property has
    // ever been installed process-wide (monotonic gate over every symbol
    // install funnel), the lookup below is guaranteed to produce undefined
    // for any non-proxy value — and to run no user code — so skip the
    // symbol-table ladder (a mutex acquisition per argument). Proxies are
    // excluded: their `get` trap can materialize the property without any
    // install having happened.
    if !crate::symbol::concat_spreadable_symbol_ever_set()
        && crate::proxy_hooks::proxy_is_proxy(value) == 0
    {
        return None;
    }
    let sym = crate::symbol::well_known_symbol("isConcatSpreadable");
    if sym.is_null() {
        return None;
    }
    let sym_f64 = f64::from_bits(JSValue::pointer(sym as *const u8).bits());
    let flag = unsafe { crate::symbol::js_object_get_symbol_property(value, sym_f64) };
    let fbits = flag.to_bits();
    if fbits == TAG_UNDEFINED {
        return None;
    }
    Some(crate::value::js_is_truthy(flag) != 0)
}

const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;

#[inline]
fn jsv_is_array(value: f64) -> bool {
    js_array_is_array(value).to_bits() == TAG_TRUE
}

/// `IsConstructor(value)` — true for any callable that is not a built-in
/// non-constructable function (arrow/method semantics are not tracked for
/// user closures, so a plain `function` declaration reads as a constructor,
/// matching how Perry models user functions).
fn is_constructor_value(value: f64) -> bool {
    crate::object::js_value_is_constructor(value)
}

/// `CreateDataPropertyOrThrow(A, index, value)` on the ROOTED result `A`;
/// `false` when the define is refused (the caller throws, after closing an
/// open iterator). Every step here can allocate — growing a plain result,
/// the descriptor object, its four keys, the index key — so the result, the
/// value and the descriptor live in handles and are re-read after each
/// allocation: a raw copy held across one of them names from-space after an
/// evacuating minor, and the store then lands in whatever the nursery has
/// placed there since.
///
/// `array_result`: the result is a plain Array (a fresh `ArrayCreate`, or a
/// constructor that returned one), so the define is an indexed store that
/// cannot fail. Growth may hand back a new header; the handle is updated.
pub(super) fn define_index(
    result: &RuntimeHandle<'_>,
    index: usize,
    value: f64,
    array_result: bool,
) -> bool {
    if array_result {
        let raw = crate::value::js_nanbox_get_pointer(result.get_nanbox_f64());
        let grown = js_array_set_f64_extend(raw as *mut ArrayHeader, index as u32, value);
        result.set_nanbox_f64(crate::value::js_nanbox_pointer(grown as i64));
        return true;
    }
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let name = index.to_string();
    // `CreateDataProperty` installs a *fresh* fully-defaulted data property,
    // fully replacing a configurable existing one (even a non-writable one).
    // Perry's ordinary `[[DefineOwnProperty]]` merges rather than replaces, so
    // drop a configurable-but-non-writable existing descriptor first; the new
    // definition then lands writable. A non-configurable existing property is
    // left in place so the define correctly reports failure.
    let obj_addr = crate::value::js_nanbox_get_pointer(result.get_nanbox_f64()) as usize;
    if let Some(attrs) = crate::object::get_property_attrs(obj_addr, &name) {
        if !attrs.writable() && attrs.configurable() {
            crate::object::set_property_attrs(
                obj_addr,
                name.clone(),
                crate::object::PropertyAttrs::new(true, true, true),
            );
        }
    }
    let desc = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 4));
    for field_name in [
        b"value".as_slice(),
        b"writable",
        b"enumerable",
        b"configurable",
    ] {
        let key = crate::string::js_string_from_bytes(field_name.as_ptr(), field_name.len() as u32);
        let field = if field_name == b"value" {
            value.get_nanbox_f64()
        } else {
            f64::from_bits(TAG_TRUE)
        };
        desc.with_mut_ptr(|ptr| crate::object::js_object_set_field_by_name(ptr, key, field));
    }
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
    let descriptor = desc.with_const_ptr::<crate::ObjectHeader, _>(|ptr| {
        crate::value::js_nanbox_pointer(ptr as i64)
    });
    crate::proxy::js_reflect_define_property(
        result.get_nanbox_f64(),
        key.get_nanbox_f64(),
        descriptor,
    )
    .to_bits()
        == TAG_TRUE
}

/// `Set(A, "length", len, true)` on the rooted result. Arrays take the fast
/// length set; a `Construct`-produced object goes through `OrdinarySet`
/// (honoring an inherited `length` accessor — a poisoned setter throws and
/// propagates, a failed write throws in the strict path). Returns the result.
pub(super) fn finish_length(result: &RuntimeHandle<'_>, len: usize, array_result: bool) -> f64 {
    if array_result {
        let raw = crate::value::js_nanbox_get_pointer(result.get_nanbox_f64());
        crate::array::js_array_set_length(raw as *mut ArrayHeader, len as f64);
    } else {
        let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
        let key = crate::value::js_nanbox_string(key as i64);
        let current = result.get_nanbox_f64();
        crate::proxy::js_put_value_set(current, key, len as f64, current, 1);
    }
    result.get_nanbox_f64()
}

#[cold]
/// `CreateDataPropertyOrThrow(A, index, value)` on the `Array.fromAsync`
/// result `Construct(C)` built. Even an array result takes the descriptor
/// path: `C` may hand back a non-extensible array, whose plain store would
/// drop the value without failing.
pub(crate) fn define_constructed_index(result: f64, index: usize, value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(result);
    if !define_index(&result, index, value, false) {
        throw_cannot_define_property(index);
    }
    result.get_nanbox_f64()
}

/// `Set(A, "length", len, true)` closing the `Array.fromAsync` result
/// `Construct(C)` built, through the throwing `OrdinarySet` even for an
/// array result: its `length` may be non-writable.
pub(crate) fn finish_constructed_length(result: f64, len: usize) -> f64 {
    let scope = RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(result);
    finish_length(&result, len, false)
}

fn throw_cannot_define_property(index: usize) -> ! {
    let msg = format!("Cannot define property {}, object is not extensible", index);
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str));
}

/// Call `mapfn(value, index)` with `this_arg` bound. Restores the implicit
/// `this` even on a thrown completion (then re-throws). Used by the
/// array-like / snapshot branches where there is no live iterator to close.
fn call_map_fn(mapfn: f64, this_arg: f64, value: f64, index: usize) -> f64 {
    match crate::collection_iter::call_with_this_capturing_throw(
        mapfn,
        this_arg,
        &[value, index as f64],
    ) {
        Ok(v) => v,
        Err(e) => crate::exception::rethrow_caught(e),
    }
}

/// `ToLength(? Get(arrayLike, "length"))` for the array-like branch.
pub(crate) fn array_like_length(items: f64) -> usize {
    // usize can't represent 2^53 - 1 on 32-bit targets (arm64_32 watchOS,
    // wasm32), so it saturates to usize::MAX there.
    let n = array_like_length_f64(items);
    usize::try_from(n as u64).unwrap_or(usize::MAX)
}

/// [`array_like_length`] before the `usize` conversion, for a caller that
/// must compare it against a limit above `u32::MAX`.
pub(crate) fn array_like_length_f64(items: f64) -> f64 {
    if crate::value::js_nanbox_get_pointer(items) == 0 {
        return 0.0;
    }
    // The key allocation can collect: derive the receiver address after it.
    let scope = RuntimeHandleScope::new();
    let items = scope.root_nanbox_f64(items);
    let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
    let raw = crate::value::js_nanbox_get_pointer(items.get_nanbox_f64());
    let length_val = crate::object::js_object_get_field_by_name_f64(
        raw as *const crate::object::ObjectHeader,
        key,
    );
    let n = crate::builtins::js_number_coerce(length_val);
    if n.is_nan() || n <= 0.0 {
        return 0.0;
    }
    n.floor().min((1u64 << 53) as f64 - 1.0)
}

enum IterSourceKind {
    /// A plain Array — iterate by live index read so a `mapfn` that mutates
    /// the source mid-iteration observes the updated elements (spec array
    /// iterator semantics).
    LiveArray,
    /// Strings / Sets / Maps / typed-arrays / buffers / `arguments` — no
    /// abrupt-close or live-mutation test exercises these, so materialize a
    /// snapshot (matches the pre-existing `js_array_clone` behavior).
    Snapshot,
    /// A generic object iterator — drive the iterator protocol element by
    /// element so a `mapfn` throw (or a failed `CreateDataProperty`) triggers
    /// `IteratorClose`.
    Generic,
}

/// `GetMethod(items, @@iterator) is not undefined` — the branch test for
/// ECMA-262 §23.1.2.1 step 5. Beyond `collection_iter::is_iterable` (which
/// keys on a side-table `@@iterator`), this also catches built-in iterator
/// objects and bare iterators/generators, whose `@@iterator` dispatches via
/// class id (so a direct symbol read returns `undefined`) but which still
/// drive `.next()`. Mirrors the iterable detection in `js_array_clone`.
fn items_is_iterable(items: f64) -> bool {
    if crate::collection_iter::is_iterable(items) {
        return true;
    }
    let raw = crate::value::js_nanbox_get_pointer(items) as usize;
    if raw == 0 {
        return false;
    }
    if crate::array::is_builtin_iterator_class_id(raw) {
        return true;
    }
    // A bare iterator / generator object exposes a callable `next`. The key
    // allocation can collect: derive the receiver address after it.
    let scope = RuntimeHandleScope::new();
    let items = scope.root_nanbox_f64(items);
    let next_key = crate::string::js_string_from_bytes(b"next".as_ptr(), 4);
    let raw = crate::value::js_nanbox_get_pointer(items.get_nanbox_f64()) as usize;
    let next_val = crate::object::js_object_get_field_by_name(
        raw as *const crate::object::ObjectHeader,
        next_key,
    );
    if next_val.is_undefined() {
        return false;
    }
    let next_ptr = crate::value::js_nanbox_get_pointer(f64::from_bits(next_val.bits())) as usize;
    crate::closure::is_closure_ptr(next_ptr)
}

fn classify_iter_source(items: f64) -> IterSourceKind {
    // The live walk and the snapshots stand in for `%...IteratorPrototype%.next`
    // calls; a source whose `next` or `@@iterator` may be user code drives
    // the protocol instead.
    if jsv_is_array(items) {
        let arr = clean_arr_ptr(crate::value::js_nanbox_get_pointer(items) as *const ArrayHeader);
        if arr.is_null() || !unsafe { super::iterator_step::array_iteration_is_intrinsic(arr) } {
            return IterSourceKind::Generic;
        }
        return IterSourceKind::LiveArray;
    }
    if array_from_family_not_pristine(items) {
        return IterSourceKind::Generic;
    }
    let jv = JSValue::from_bits(items.to_bits());
    if jv.is_any_string() {
        return IterSourceKind::Snapshot;
    }
    let raw = crate::value::js_nanbox_get_pointer(items) as usize;
    if raw != 0 {
        if crate::set::is_registered_set(raw)
            || crate::map::is_registered_map(raw)
            || crate::typedarray_hook_slots::lookup_typed_array_kind(raw).is_some()
            || crate::buffer::is_registered_buffer(raw)
        {
            return IterSourceKind::Snapshot;
        }
        let obj = raw as *const crate::object::ObjectHeader;
        if crate::object::is_arguments_object(obj)
            && unsafe { super::iterator::arguments_walk_is_intrinsic(obj) }
        {
            return IterSourceKind::Snapshot;
        }
    }
    IterSourceKind::Generic
}

/// Populate the rooted `result` from an iterable `items`, applying `mapfn`
/// when `mapping`. Implements the iterator branch of ECMA-262 §23.1.2.1
/// step 6 (including `IteratorClose` on an abrupt `mapfn` /
/// `CreateDataProperty`). `mapfn` and the iterator run user code that can
/// collect, so every GC-managed operand — result, source, snapshot, iterator,
/// callback, `thisArg` — is a handle re-read after each call.
unsafe fn populate_from_iterable(
    result: &RuntimeHandle<'_>,
    items: &RuntimeHandle<'_>,
    mapping: bool,
    mapfn: &RuntimeHandle<'_>,
    this_arg: &RuntimeHandle<'_>,
    array_result: bool,
    method: Option<&RuntimeHandle<'_>>,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let map = |value: f64, k: usize| {
        if mapping {
            call_map_fn(mapfn.get_nanbox_f64(), this_arg.get_nanbox_f64(), value, k)
        } else {
            value
        }
    };
    let source = if method.is_some() {
        IterSourceKind::Generic
    } else {
        classify_iter_source(items.get_nanbox_f64())
    };
    match source {
        IterSourceKind::LiveArray => {
            let mut k = 0usize;
            loop {
                let live =
                    clean_arr_ptr(crate::value::js_nanbox_get_pointer(items.get_nanbox_f64())
                        as *const ArrayHeader);
                if live.is_null() || k >= (*live).length as usize {
                    break;
                }
                let value = crate::array::js_array_get_f64(live, k as u32);
                let mapped = map(value, k);
                if !define_index(result, k, mapped, array_result) {
                    throw_cannot_define_property(k);
                }
                k += 1;
            }
            finish_length(result, k, array_result)
        }
        IterSourceKind::Snapshot => {
            let snapshot = scope.root_raw_mut_ptr(js_array_clone(
                crate::value::js_nanbox_get_pointer(items.get_nanbox_f64()) as *const ArrayHeader,
            ));
            let len = snapshot.with_const_ptr::<ArrayHeader, _>(|array| {
                let array = clean_arr_ptr(array);
                if array.is_null() {
                    0
                } else {
                    (*array).length as usize
                }
            });
            for k in 0..len {
                let value = snapshot.with_const_ptr::<ArrayHeader, _>(|array| {
                    crate::array::js_array_get_f64(clean_arr_ptr(array), k as u32)
                });
                let mapped = map(value, k);
                if !define_index(result, k, mapped, array_result) {
                    throw_cannot_define_property(k);
                }
            }
            finish_length(result, len, array_result)
        }
        IterSourceKind::Generic => {
            let iter = scope.root_nanbox_f64(match method {
                Some(method) => super::iterator_method::iterator_from_method(
                    items.get_nanbox_f64(),
                    super::iterator_method::IteratorMethod::Data(method.get_nanbox_f64()),
                ),
                None => crate::symbol::js_get_iterator(items.get_nanbox_f64()),
            });
            let next = scope.root_nanbox_f64(crate::collection_iter::iterator_next_method(
                iter.get_nanbox_f64(),
            ));
            let mut k = 0usize;
            loop {
                match crate::collection_iter::iterator_next_value(
                    iter.get_nanbox_f64(),
                    next.get_nanbox_f64(),
                ) {
                    None => return finish_length(result, k, array_result),
                    Some(value) => {
                        let mapped = if mapping {
                            match crate::collection_iter::call_with_this_capturing_throw(
                                mapfn.get_nanbox_f64(),
                                this_arg.get_nanbox_f64(),
                                &[value, k as f64],
                            ) {
                                Ok(v) => v,
                                Err(e) => {
                                    let e = e.root(&scope);
                                    crate::collection_iter::iterator_close(iter.get_nanbox_f64());
                                    crate::exception::rethrow_caught(e.caught());
                                }
                            }
                        } else {
                            value
                        };
                        if !define_index(result, k, mapped, array_result) {
                            crate::collection_iter::iterator_close(iter.get_nanbox_f64());
                            throw_cannot_define_property(k);
                        }
                        k += 1;
                    }
                }
            }
        }
    }
}

/// Spec-complete `Array.from ( items [ , mapfn [ , thisArg ] ] )`
/// (ECMA-262 §23.1.2.1), returning a NaN-boxed result value. `c` is the
/// `this` value: when it `IsConstructor`, the result is `Construct(C)` (the
/// iterator branch) or `Construct(C, «len»)` (the array-like branch);
/// otherwise a plain Array is created. Abrupt completions everywhere
/// propagate, and the iterator branch closes the iterator on an abrupt
/// `mapfn` / `CreateDataProperty`.
///
/// `mapfn`, getters, iterators and a custom constructor all run user code
/// that can collect, so the operands and the result are rooted for the whole
/// algorithm and re-read after every call.
pub fn array_from_full(c: f64, items: f64, mapfn: f64, this_arg: f64) -> f64 {
    // Steps 1-3: validate `mapfn`.
    // Only `undefined` means "no mapfn"; any other value (including `null`)
    // must be callable or it is a TypeError.
    let mapping = if mapfn.to_bits() == TAG_UNDEFINED {
        false
    } else {
        resolve_callable(mapfn);
        true
    };

    // Nullish sources have no `@@iterator` and throw before anything else.
    let item_bits = items.to_bits();
    if item_bits == TAG_UNDEFINED {
        throw_not_iterable("undefined");
    }
    if item_bits == TAG_NULL {
        throw_not_iterable("object null");
    }
    let scope = RuntimeHandleScope::new();
    let c = scope.root_nanbox_f64(c);
    let mapfn = scope.root_nanbox_f64(mapfn);
    let this_arg = scope.root_nanbox_f64(this_arg);
    // An inline SSO string has no header for the iterable / array-like probes
    // below to read (`js_nanbox_get_pointer` answers 0 and the result came out
    // empty: `Array.from("ab" + "c", f)`, #11519). Materialize it, as
    // `js_array_from_value` does.
    let items = if JSValue::from_bits(item_bits).is_short_string() {
        let hdr = crate::string::js_string_materialize_to_heap(items);
        scope.root_nanbox_f64(crate::value::js_nanbox_string(hdr as i64))
    } else {
        scope.root_nanbox_f64(items)
    };
    // #13486: GetMethod on a primitive consults its wrapper's prototype chain.
    // Box number / boolean / symbol / bigint sources so the iterable probes
    // and array-like reads below see an object; an unpatched wrapper answers
    // undefined and the array-like branch yields `LengthOfArrayLike` 0 (`[]`).
    let items = if boxed_primitive_source(items.get_nanbox_f64(), item_bits) {
        scope.root_nanbox_f64(to_object(items.get_nanbox_f64()))
    } else {
        items
    };

    // Proxy GetMethod is observable. Resolve it once, retain it across
    // construction, and root iterator state across callbacks that can collect.
    if let Some(proxy) = crate::array::array_ptr_as_proxy(crate::value::js_nanbox_get_pointer(
        items.get_nanbox_f64(),
    ) as *const ArrayHeader)
    {
        return proxy_from::array_from_proxy(
            c.get_nanbox_f64(),
            proxy,
            mapfn.get_nanbox_f64(),
            this_arg.get_nanbox_f64(),
            mapping,
        );
    }
    let is_ctor = is_constructor_value(c.get_nanbox_f64());

    // Array GetMethod reads the fixed member once, before Construct. Retain
    // a custom method across that call; nullish methods choose array-like
    // access, and only the intrinsic permits the live element walk. The member
    // of an arguments object, a Map or a Set is read the same way.
    let read_once = |value: f64| {
        let value = scope.root_nanbox_f64(value);
        let nullish = matches!(value.get_nanbox_u64(), TAG_UNDEFINED | TAG_NULL);
        if !nullish && !crate::proxy::is_callable_function(value.get_nanbox_f64()) {
            throw_not_iterable("object");
        }
        (!nullish, Some(value))
    };
    let arguments = crate::value::js_nanbox_get_pointer(items.get_nanbox_f64())
        as *const crate::object::ObjectHeader;
    let (iterable, method) =
        if crate::value::addr_class::pointer_value_header(items.get_nanbox_u64())
            .is_some_and(|header| crate::gc_type_is_array!(header.obj_type))
        {
            let proto = crate::array::array_prototype_addr();
            let arr =
                clean_arr_ptr(crate::value::js_nanbox_get_pointer(items.get_nanbox_f64())
                    as *const ArrayHeader);
            let method = unsafe { super::iterator_method::array_iterator_method(arr, proto) };
            if matches!(method, super::iterator_method::IteratorMethod::Intrinsic) {
                (true, None)
            } else {
                read_once(unsafe { super::iterator_method::read_method(&items, method) })
            }
        } else if collection_iteration_not_pristine(items.get_nanbox_f64())
            || (crate::object::is_arguments_object(arguments)
                && !unsafe { crate::object::arguments_iterate_as_born(arguments) })
        {
            let symbol = crate::symbol::well_known_symbol("iterator");
            read_once(unsafe {
                crate::symbol::js_object_get_symbol_property(
                    items.get_nanbox_f64(),
                    crate::value::js_nanbox_pointer(symbol as i64),
                )
            })
        } else {
            (items_is_iterable(items.get_nanbox_f64()), None)
        };

    if iterable {
        // Step 5: iterable. Construct the result BEFORE creating the iterator
        // (Construct can throw, e.g. a custom constructor) so the throw
        // propagates without a dangling open iterator.
        let result = if is_ctor {
            unsafe {
                crate::object::js_new_function_construct(c.get_nanbox_f64(), std::ptr::null(), 0)
            }
        } else {
            let arr = js_array_alloc(0);
            f64::from_bits(JSValue::pointer(arr as *const u8).bits())
        };
        let result = scope.root_nanbox_f64(result);
        let array_result = jsv_is_array(result.get_nanbox_f64());
        unsafe {
            populate_from_iterable(
                &result,
                &items,
                mapping,
                &mapfn,
                &this_arg,
                array_result,
                method.as_ref(),
            )
        }
    } else {
        // Step 6+: array-like.
        let len = array_like_length(items.get_nanbox_f64());
        let result = if is_ctor {
            let len_arg = [len as f64];
            unsafe {
                crate::object::js_new_function_construct(c.get_nanbox_f64(), len_arg.as_ptr(), 1)
            }
        } else {
            let arr = js_array_alloc(len as u32);
            unsafe {
                (*arr).length = 0;
            }
            f64::from_bits(JSValue::pointer(arr as *const u8).bits())
        };
        let result = scope.root_nanbox_f64(result);
        let array_result = jsv_is_array(result.get_nanbox_f64());
        for k in 0..len {
            let kvalue = crate::object::js_object_get_index_polymorphic(
                items.get_nanbox_f64().to_bits() as i64,
                k as f64,
            );
            let mapped = if mapping {
                call_map_fn(mapfn.get_nanbox_f64(), this_arg.get_nanbox_f64(), kvalue, k)
            } else {
                kvalue
            };
            if !define_index(&result, k, mapped, array_result) {
                throw_cannot_define_property(k);
            }
        }
        finish_length(&result, len, array_result)
    }
}

/// Spec-complete `Array.of ( ...items )` (ECMA-262 §23.1.2.3), returning a
/// NaN-boxed result value. `c` is the `this` value: when it `IsConstructor`,
/// the result is `Construct(C, «len»)`; otherwise a plain Array is created.
/// Each element is installed via `CreateDataPropertyOrThrow` and the final
/// `Set(A, "length", len, true)` runs — every abrupt completion (a throwing
/// constructor, a failed define, a poisoned length setter) propagates. The
/// items, the constructor and the result are rooted across the constructor
/// call and every define, all of which can collect.
pub fn array_of_full(c: f64, vals: &[f64]) -> f64 {
    let len = vals.len();
    let scope = RuntimeHandleScope::new();
    let c = scope.root_nanbox_f64(c);
    let vals = scope.root_nanbox_f64_slice(vals);
    let is_ctor = is_constructor_value(c.get_nanbox_f64());
    let result = if is_ctor {
        let len_arg = [len as f64];
        unsafe { crate::object::js_new_function_construct(c.get_nanbox_f64(), len_arg.as_ptr(), 1) }
    } else {
        let arr = js_array_alloc(len as u32);
        unsafe {
            (*arr).length = 0;
        }
        f64::from_bits(JSValue::pointer(arr as *const u8).bits())
    };
    let result = scope.root_nanbox_f64(result);
    let array_result = jsv_is_array(result.get_nanbox_f64());
    for (k, v) in vals.iter().enumerate() {
        if !define_index(&result, k, v.get_nanbox_f64(), array_result) {
            throw_cannot_define_property(k);
        }
    }
    finish_length(&result, len, array_result)
}

/// Peek a source's dense length for the concat capacity estimate: `Some(len)`
/// for a genuine plain `ArrayHeader`, `Some(0)` for null, `None` for anything
/// whose element count this can't cheaply know (proxy, lazy array, set/map/
/// typed-array/buffer reading as array-typed). Pure header reads — never runs
/// user code.
unsafe fn peek_plain_array_len(arr: *const ArrayHeader) -> Option<u32> {
    if crate::array::array_ptr_as_proxy(arr).is_some() {
        return None;
    }
    // #7574: `clean_arr_ptr` REFUSES a `GC_TYPE_OBJECT` allocation, so an array-like object (a
    // `class X extends Array` instance among them) would fall into the null arm below and be
    // mis-sized as an EMPTY array. It must answer `None` ("un-peekable, size it as 1 and take
    // the spec-shaped per-source flow"): classify BEFORE the null shortcut.
    if crate::array::subclass::raw_receiver_is_heap_object(arr) {
        return None;
    }
    let arr = clean_arr_ptr(arr);
    if arr.is_null() {
        return Some(0);
    }
    let raw = arr as usize;
    if raw < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    let hdr = (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_array!((*hdr).obj_type) {
        return None;
    }
    Some((*arr).length)
}

/// Capacity hint for the concat result (#6386): sum of the receiver's and the
/// array arguments' dense lengths (1 slot for anything un-peekable). Purely
/// a hint — under-estimates are backstopped by `js_array_grow`, so exotic
/// cases (array-likes, species mutation from a poisoned getter) stay correct,
/// merely unpre-sized.
unsafe fn concat_capacity_hint(recv: *const ArrayHeader, args_ptr: *const f64, count: i32) -> u32 {
    let mut total: u64 = peek_plain_array_len(recv).unwrap_or(0) as u64;
    if !args_ptr.is_null() && count > 0 {
        for i in 0..count as usize {
            let bits = (*args_ptr.add(i)).to_bits();
            if JSValue::from_bits(bits).is_pointer() {
                let ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as *const ArrayHeader;
                total += peek_plain_array_len(ptr).unwrap_or(1) as u64;
            } else {
                total += 1;
            }
        }
    }
    total.min(16_000_000) as u32
}

/// Validate one concat source for the all-dense bulk path: a genuine plain
/// dense `ArrayHeader` whose holes (if any) are provably absent. `Some((ptr, len))` on success (null →
/// `Some((null, 0))`), `None` for anything the bulk path must not touch.
/// Pure reads — runs no user code, allocates nothing.
unsafe fn dense_concat_array_source(src: *const ArrayHeader) -> Option<(*const ArrayHeader, u32)> {
    if crate::array::array_ptr_as_proxy(src).is_some() {
        return None;
    }
    // #7574: same hazard as `peek_plain_array_len` — but here mis-classifying a
    // `class X extends Array` argument as an empty dense source would SILENTLY
    // DROP its elements, because this bulk path returns `Some(out)` and the
    // spec-shaped `append_concat_arg` flow (which has the subclass snapshot
    // arm) never runs. `[1, 2].concat(sub)` yielded `1,2`. Reject it here so
    // the caller falls through, exactly as it did before `clean_arr_ptr`
    // started refusing object receivers.
    if crate::array::subclass::raw_receiver_is_heap_object(src) {
        return None;
    }
    // #2879: the same silent-drop hazard the comment above describes, for a
    // typed array rather than a subclass. `clean_arr_ptr` nulls every tracked
    // typed array, the `src.is_null()` arm below then reports "empty dense
    // source", and the bulk path returns `Some(out)` — so the spec-shaped
    // `append_concat_arg` flow never runs and the argument disappears.
    // `[1,2].concat(new Uint8Array([3,4]))` yielded `1,2`.
    //
    // The rejection further down covers exactly these registries; it is simply
    // BELOW the clean, which makes it unreachable for the values it names.
    // Asking first is what lets the caller fall through to the spec path, where
    // a typed array is appended as ONE element because `IsArray` is false for
    // it.
    let raw_before_clean = crate::array::array_receiver_addr(src as *mut ArrayHeader);
    // `array_receiver_addr` only strips the NaN-box tag, and neither registry
    // helper validates what it is handed, so filter the handle band with the
    // canonical predicate first rather than open-coding a floor here.
    if crate::value::addr_class::is_plausible_heap_addr(raw_before_clean)
        && (crate::typedarray_hook_slots::lookup_typed_array_kind(raw_before_clean).is_some()
            || crate::buffer::is_registered_buffer(raw_before_clean))
    {
        return None;
    }
    let src = clean_arr_ptr(src);
    if src.is_null() {
        return Some((src, 0));
    }
    let raw = src as usize;
    if raw < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    let hdr = (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_array!((*hdr).obj_type) {
        return None;
    }
    if crate::set::is_registered_set(raw)
        || crate::map::is_registered_map(raw)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(raw).is_some()
        || crate::buffer::is_registered_buffer(raw)
    {
        return None;
    }
    let len = (*src).length;
    if len > (*src).capacity {
        return None;
    }
    if !crate::array::array_holes_are_absent(src) {
        if super::header::array_has_element_accessors_resolved(src) {
            return None;
        }
        let elems = crate::array::array_elements_ptr(src as *const ArrayHeader) as *const f64;
        for i in 0..len as usize {
            if (*elems.add(i)).to_bits() == crate::value::TAG_HOLE {
                return None;
            }
        }
    }
    Some((src, len))
}

/// #6386 all-dense bulk concat. Preconditions established by the caller: the
/// result is a freshly allocated plain array (length 0) and the
/// `isConcatSpreadable` gate is closed (so skipping the per-argument
/// spreadable reads is unobservable). Validates every source in a first
/// pass (pure reads), then — only if the pre-sized result can hold the total
/// WITHOUT growing, so no allocation and hence no GC can occur mid-copy —
/// copies everything and performs a single exact layout/barrier rebuild.
/// Returns `None` with the result untouched (length still 0) when any
/// precondition fails; the caller's spec-shaped per-source flow takes over.
unsafe fn try_concat_all_dense(
    array: *mut ArrayHeader,
    recv: *const ArrayHeader,
    args_ptr: *const f64,
    count: i32,
) -> Option<*mut ArrayHeader> {
    // Small fixed classification buffer: pass 1's validated (ptr, len) pairs
    // feed pass 2 directly, so pass 2 has NO bail-out point — no side effect
    // (string shared-demote) can be applied and then re-applied by the
    // fallback path. Wider argument lists take the per-source flow.
    const MAX_DENSE_ARGS: usize = 8;
    let count = count.max(0) as usize;
    if count > MAX_DENSE_ARGS {
        return None;
    }
    let args: &[f64] = if args_ptr.is_null() || count == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(args_ptr, count)
    };
    // Pass 1: validate every source and total the lengths. `None` in a slot
    // marks a single-value (non-pointer) argument occupying one result slot.
    let (recv_src, recv_len) = dense_concat_array_source(recv)?;
    let mut arg_sources: [Option<(*const ArrayHeader, u32)>; MAX_DENSE_ARGS] =
        [None; MAX_DENSE_ARGS];
    let mut total: u64 = recv_len as u64;
    for (i, &arg) in args.iter().enumerate() {
        let bits = arg.to_bits();
        if bits >> 48 == 0x7FFD {
            let (src, len) =
                dense_concat_array_source((bits & 0x0000_FFFF_FFFF_FFFF) as *const ArrayHeader)?;
            arg_sources[i] = Some((src, len));
            total += len as u64;
        } else {
            // Non-pointer value (number / string-by-tag / bool / undefined /
            // null / bigint): exactly one result slot.
            total += 1;
        }
    }
    if total > 16_000_000 {
        return None;
    }
    let total = total as u32;
    if total > (*array).capacity {
        return None;
    }
    // Pass 2: copy. Nothing below allocates or bails, so no GC can move a
    // source or the result mid-copy and no shared-demote runs twice — which
    // is what makes the single deferred rebuild sound.
    let dst = crate::array::array_elements_ptr(array as *const ArrayHeader) as *mut f64;
    let mut off: usize = 0;
    let copy_array = |src: *const ArrayHeader, len: u32, off: &mut usize| {
        if len == 0 {
            return;
        }
        let elems = crate::array::array_elements_ptr(src as *const ArrayHeader) as *const f64;
        // GC_STORE_AUDIT(BARRIERED): all-dense concat bulk copy; one exact
        // layout/barrier rebuild follows after all sources are copied.
        std::ptr::copy_nonoverlapping(elems, dst.add(*off), len as usize);
        *off += len as usize;
    };
    copy_array(recv_src, recv_len, &mut off);
    for (i, &arg) in args.iter().enumerate() {
        if let Some((src, len)) = arg_sources[i] {
            copy_array(src, len, &mut off);
        } else {
            // GC_STORE_AUDIT(BARRIERED): scalar concat arg into the result;
            // same single exact layout/barrier rebuild as the bulk copy above
            // runs after all elements are in place.
            std::ptr::write(dst.add(off), arg);
            off += 1;
        }
    }
    (*array).length = total;
    crate::array::rebuild_array_layout_exact(array);
    Some(array)
}

/// Bulk fast path for `append_spread_array` (#6386): a plain, dense,
/// hole-free `ArrayHeader` source appended onto a plain result with one
/// pre-grow + bulk element copy, mirroring `js_array_concat`'s audited
/// bulk-copy pattern (`concat_reverse.rs`). Replaces a full `js_array_clone`
/// of the source plus per-element `js_array_push_f64` (each doing proxy /
/// frozen / capacity / barrier work) — the dominant cost of `a.concat(b)` on
/// dense arrays. Returns `None` when any precondition fails so the caller
/// falls back to the spec-shaped loop below.
unsafe fn try_append_spread_array_dense(
    array: *mut ArrayHeader,
    src: *const ArrayHeader,
) -> Option<*mut ArrayHeader> {
    // A masked proxy id is not a dereferenceable ArrayHeader.
    if let Some(proxy) = crate::array::array_ptr_as_proxy(src) {
        // Concat uses HasProperty/Get, never @@iterator. Resolve this inside
        // the existing proxy guard so the ordinary bulk-copy path is unchanged.
        return Some(append_concat_proxy(array, proxy));
    }
    let src = clean_arr_ptr(src);
    if src.is_null() {
        return Some(array);
    }
    let raw = src as usize;
    if raw < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    // Only a genuine dense array: sets/maps/typed-arrays/buffers/lazy arrays
    // materialize element values through `js_array_clone` on the slow path.
    let hdr = (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_array!((*hdr).obj_type) {
        return None;
    }
    if crate::set::is_registered_set(raw)
        || crate::map::is_registered_map(raw)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(raw).is_some()
        || crate::buffer::is_registered_buffer(raw)
    {
        return None;
    }
    let src_len = (*src).length;
    if src_len == 0 {
        return Some(array);
    }
    if src_len > (*src).capacity {
        return None;
    }
    let array = crate::array::clean_arr_ptr_mut(array);
    if array.is_null() || std::ptr::eq(array as *const ArrayHeader, src) {
        return None;
    }
    // The result is freshly allocated by the concat entry points, but a
    // sealed/frozen dest would make `js_array_grow` return it un-grown and
    // the bulk copy would overflow its capacity — keep the guard explicit.
    if crate::array::array_is_frozen(array) || crate::array::array_is_sealed_or_no_extend(array) {
        return None;
    }
    // Validation pass, no side effects: holes need the spec
    // `HasProperty`/`Get` reads (inherited elements, side-table entries) —
    // punt those to the slow path. String addrefs happen only after the copy
    // has committed below, so a mid-scan bail can't leave the fallback path
    // double-retaining an already-addref'd string.
    // When every hole is provably absent (no descriptors, custom prototype or
    // indexed property on the chain) the spec read finds nothing at a hole, and
    // the hole is carried over verbatim.
    if !crate::array::array_holes_are_absent(src) {
        if super::header::array_has_element_accessors_resolved(src) {
            return None;
        }
        let src_elems = crate::array::array_elements_ptr(src as *const ArrayHeader) as *const f64;
        for i in 0..src_len as usize {
            if (*src_elems.add(i)).to_bits() == crate::value::TAG_HOLE {
                return None;
            }
        }
    }
    let dest_len = (*array).length;
    let new_len = dest_len.checked_add(src_len)?;
    let (array, src) = if new_len > (*array).capacity {
        // Growing can allocate → GC can run. `result` is rooted inside
        // `js_array_grow`; root `src` too (it may be an unrooted snapshot,
        // e.g. from `array_subclass_dense_snapshot`) and re-resolve both.
        let scope = crate::gc::RuntimeHandleScope::new();
        let src_handle = scope.root_raw_const_ptr(src);
        // `js_array_grow` allocates and can move `src`; `across_const` runs it
        // and hands back the post-collection address (#7341).
        let (grown, src_after) = src_handle
            .across_const::<ArrayHeader, _>(|| crate::array::js_array_grow(array, new_len));
        (grown, clean_arr_ptr(src_after))
    } else {
        (array, src)
    };
    if array.is_null() || src.is_null() {
        return None;
    }
    let src_elems = crate::array::array_elements_ptr(src as *const ArrayHeader) as *const f64;
    let dst_elems = crate::array::array_elements_ptr(array as *const ArrayHeader) as *mut f64;
    // GC_STORE_AUDIT(BARRIERED): concat bulk copy is followed by exact layout/barrier rebuild.
    std::ptr::copy_nonoverlapping(
        src_elems,
        dst_elems.add(dest_len as usize),
        src_len as usize,
    );
    (*array).length = new_len;
    crate::array::rebuild_array_layout_exact(array);
    Some(array)
}

/// Indexed concat of a proxy, preserving holes and observing its traps.
unsafe fn append_concat_proxy(result: *mut ArrayHeader, proxy: f64) -> *mut ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_raw_mut_ptr(result);
    let proxy = scope.root_nanbox_f64(proxy);
    let (_, result) = result.across_mut(|| {
        let len = array_like_length(proxy.get_nanbox_f64());
        for index in 0..len {
            let entry_scope = crate::gc::RuntimeHandleScope::new();
            let name = index.to_string();
            let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            let key = entry_scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
            let present =
                crate::object::js_object_has_property(proxy.get_nanbox_f64(), key.get_nanbox_f64());
            let value = if crate::value::js_is_truthy(present) != 0 {
                crate::proxy_hooks::proxy_get(proxy.get_nanbox_f64(), key.get_nanbox_f64())
            } else {
                f64::from_bits(crate::value::TAG_HOLE)
            };
            let grown = result.with_mut_ptr(|ptr| js_array_push_f64(ptr, value));
            result.set_raw_mut_ptr(grown);
        }
    });
    result
}

/// `src` itself when it is a genuine `GC_TYPE_ARRAY` (not a set, map, typed
/// array or buffer), the array whose own elements a clone of it lines up with.
unsafe fn real_array_source(src: *const ArrayHeader) -> Option<*const ArrayHeader> {
    let src = clean_arr_ptr(src);
    let raw = src as usize;
    if src.is_null() || raw < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    let hdr = (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_array!((*hdr).obj_type)
        || crate::set::is_registered_set(raw)
        || crate::map::is_registered_map(raw)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(raw).is_some()
        || crate::buffer::is_registered_buffer(raw)
    {
        return None;
    }
    Some(src)
}

/// Append every element of the (already-materializable) source array `src`
/// into `result`, returning the (possibly reallocated) result. `src` is
/// materialized via `js_array_clone` so sets/maps/typed-arrays/buffers spread
/// to their element values, matching `[...x]`.
fn append_spread_array(result: *mut ArrayHeader, src: *const ArrayHeader) -> *mut ArrayHeader {
    if let Some(out) = unsafe { try_append_spread_array_dense(result, src) } {
        return out;
    }
    // The clone allocates, a push can grow the result, and a hole's inherited
    // getter runs user code that may collect: the result, the real source and
    // the clone live in roots, and every read and push goes through their
    // live addresses, never through an address held across one of those calls.
    let scope = RuntimeHandleScope::new();
    let out = scope.root_raw_mut_ptr(result);
    let real_src = unsafe { real_array_source(src) }.map(|real| scope.root_raw_const_ptr(real));
    // A getter runs once per index, in order, and leaves its value in the copy.
    let accessors = real_src.as_ref().is_some_and(|real| {
        real.with_const_ptr(|r| unsafe { super::header::array_has_element_accessors_resolved(r) })
    });
    let materialized = match &real_src {
        Some(real) if accessors => {
            real.with_const_ptr(|r| unsafe { super::exotic_snapshot::exotic_snapshot(r, true) })
        }
        _ => clean_arr_ptr(js_array_clone(src)),
    };
    if materialized.is_null() {
        return out.with_mut_ptr(|p| p);
    }
    let clone = scope.root_raw_const_ptr(materialized);
    unsafe {
        let len = (*materialized).length;
        // The clone has the default prototype, so a hole's inherited element
        // must be read from the SOURCE when that is a real array (its own
        // `setPrototypeOf` link, or a subclass prototype, is not the clone's)
        // whose indices line up with the clone.
        let spec_src = match &real_src {
            Some(real) if real.with_const_ptr::<ArrayHeader, _>(|r| (*r).length) == len => real,
            _ => &clone,
        };
        // ECMA-262 §23.1.3.5 step 5.c.iii: each index goes through
        // `HasProperty(E, k)` / `Get(E, k)` — a hole filled by an inherited
        // `Array.prototype[k]` element lands as an OWN property of the result
        // (test262 concat/S15.4.4.4_A3_T1); a genuinely absent index stays a
        // hole. The dense raw read only differs when the clone has holes, so
        // gate the spec reads on the per-element hole check.
        for i in 0..len as usize {
            let elems = clone
                .with_const_ptr::<ArrayHeader, _>(|c| crate::array::array_elements_ptr(c))
                as *const f64;
            let mut v = *elems.add(i);
            if v.to_bits() == crate::value::TAG_HOLE
                && !accessors
                && spec_src.with_const_ptr(|s| crate::array::array_spec_has_index(s, i as u32))
            {
                v = spec_src.with_const_ptr(|s| crate::array::array_spec_get(s, i as u32));
            }
            let grown = out.with_mut_ptr(|o| js_array_push_f64(o, v));
            out.set_raw_mut_ptr(grown);
        }
        out.with_mut_ptr(|p| p)
    }
}

#[cfg(test)]
mod mapper_error_tests {
    use super::*;

    /// Drive the real `Array.from(array, mapFn)` rejection path and return the
    /// TypeError message it produced.
    fn rejection(map_fn: f64) -> String {
        let roots = RuntimeHandleScope::new();
        let map_fn = roots.root_nanbox_f64(map_fn);
        let source =
            roots.root_nanbox_f64(crate::value::js_nanbox_pointer(js_array_alloc(0) as i64));
        let thrown = crate::exception::catch_js_throw(|| {
            js_array_from_mapped(
                source.get_nanbox_f64(),
                map_fn.get_nanbox_f64(),
                f64::from_bits(TAG_UNDEFINED),
            ) as usize
        })
        .expect_err("a string mapper must throw");
        let thrown = roots.root_nanbox_f64(thrown);
        let err = JSValue::from_bits(thrown.get_nanbox_f64().to_bits())
            .as_pointer::<crate::error::ErrorHeader>()
            as *mut crate::error::ErrorHeader;
        let message = crate::error::js_error_get_message(err);
        unsafe { crate::object::has_own_helpers::str_from_string_header(message) }
            .expect("error message is UTF-8")
            .to_string()
    }

    /// `Array.from([], "x")` is `TypeError: string x is not a function` in Node.
    /// An inline (SSO) string and its heap counterpart must report the same
    /// type, and that type must be `string` — the tag check this asserts used to
    /// only recognise heap strings, so every short mapper said `number`.
    #[test]
    fn short_string_mappers_keep_the_heap_string_error_type() {
        for bytes in [b"".as_slice(), b"x".as_slice(), b"abcde".as_slice()] {
            let inline = JSValue::short_string_unchecked(bytes);
            assert!(inline.is_short_string());
            let inline_message = rejection(f64::from_bits(inline.bits()));
            let header = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
            let heap = JSValue::string_ptr(header);
            assert!(heap.is_string() && !heap.is_short_string());
            let heap_message = rejection(f64::from_bits(heap.bits()));
            assert!(heap_message.starts_with("string "));
            assert_eq!(inline_message, heap_message);
        }
    }
}
