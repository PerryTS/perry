//! `%TypedArray%.prototype` method thunks with `this` brand checks.
//!
//! Every `%TypedArray%.prototype` method begins (spec step 1) with
//! `ValidateTypedArray(this)` — it must throw a `TypeError` when invoked on a
//! receiver that is not a TypedArray. The receiver-typed fast path
//! (`new Int8Array([…]).map(…)`) is lowered straight to the element-typed
//! `js_typed_array_*` helpers by codegen and never touches these thunks. They
//! fire only on the *value* path:
//!
//!   const m = Int8Array.prototype.map;
//!   m.call(plainArray, fn);   // must throw — plainArray is NOT a TypedArray
//!
//! Pre-fix the per-kind prototypes installed the shared
//! `global_this_builtin_noop_thunk` for these methods. A `.call`/`.apply` on
//! that no-op routed through `try_dispatch_value_called_proto_method`, which
//! re-dispatched by *method name* against the new receiver — landing on the
//! regular Array helper, which (after the array-like-receiver change) silently
//! accepted a plain array and returned a wrong-but-non-throwing result.
//!
//! These thunks instead take the receiver as their `this` argument (set by the
//! `.call`/`.apply` dispatch), brand-check it via `lookup_typed_array_kind`,
//! throw a `TypeError` on a non-TypedArray receiver, and otherwise delegate to
//! the existing `dispatch_typed_array_method` tower (the same code the fast
//! path's runtime sibling uses) — so reflective TypedArray-prototype calls now
//! also *work* on a real TypedArray receiver.
//!
//! Installed onto each per-kind typed-array `.prototype` by
//! `global_this::populate_builtin_prototype_methods`.

// CTEVAL: filling the receiver view is a value of its operands.
crate::cteval!(pure: %TypedArray%.prototype.fill);

use super::*;

enum TypedArrayProtoReceiver {
    TypedArray(*mut crate::typedarray_hook_slots::TypedArrayHeader),
    Uint8Buffer(usize),
}

/// The TypedArray prototype methods whose receiver must be brand-checked. The
/// `u32` is the spec `.length` (own-property arity), matching what Node reports
/// for `Int8Array.prototype.<m>.length`. Iterator/data methods that don't take
/// a callback are included too — they all share the same brand requirement.
///
/// Mutators (`set`/`fill`/`copyWithin`/`sort`) are intentionally included: the
/// brand check is the only behavioral change for them, and on a real TypedArray
/// receiver they still reach the existing mutator impls via the dispatch tower.
#[rustfmt::skip] pub(super) const TYPED_ARRAY_PROTO_METHODS: &[(&str, u32)] = &[
    ("entries", realm_typedarray_prototype_entries_metadata!(length)),
    ("keys", realm_typedarray_prototype_keys_metadata!(length)),
    ("values", realm_typedarray_prototype_values_metadata!(length)),
    ("at", realm_typedarray_prototype_at_metadata!(length)),
    ("copyWithin", realm_typedarray_prototype_copywithin_metadata!(length)),
    ("every", realm_typedarray_prototype_every_metadata!(length)),
    ("fill", realm_typedarray_prototype_fill_metadata!(length)),
    ("filter", realm_typedarray_prototype_filter_metadata!(length)),
    ("find", realm_typedarray_prototype_find_metadata!(length)),
    ("findIndex", realm_typedarray_prototype_findindex_metadata!(length)),
    ("findLast", realm_typedarray_prototype_findlast_metadata!(length)),
    ("findLastIndex", realm_typedarray_prototype_findlastindex_metadata!(length)),
    ("forEach", realm_typedarray_prototype_foreach_metadata!(length)),
    ("includes", realm_typedarray_prototype_includes_metadata!(length)),
    ("indexOf", realm_typedarray_prototype_indexof_metadata!(length)),
    ("join", realm_typedarray_prototype_join_metadata!(length)),
    ("lastIndexOf", 1),
    ("map", realm_typedarray_prototype_map_metadata!(length)),
    ("reverse", realm_typedarray_prototype_reverse_metadata!(length)),
    ("reduce", 1),
    ("reduceRight", 1),
    ("set", realm_typedarray_prototype_set_metadata!(length)),
    ("slice", realm_typedarray_prototype_slice_metadata!(length)),
    ("some", realm_typedarray_prototype_some_metadata!(length)),
    ("sort", realm_typedarray_prototype_sort_metadata!(length)),
    ("subarray", realm_typedarray_prototype_subarray_metadata!(length)),
    ("toReversed", realm_typedarray_prototype_toreversed_metadata!(length)),
    ("toSorted", realm_typedarray_prototype_tosorted_metadata!(length)),
    ("with", realm_typedarray_prototype_with_metadata!(length)),
    ("toLocaleString", realm_typedarray_prototype_tolocalestring_metadata!(length)),
];

/// Install the brand-checking `%TypedArray%.prototype` methods onto a per-kind
/// typed-array prototype object. Each method gets a DISTINCT thunk so the
/// no-op-thunk filter in `try_dispatch_value_called_proto_method` can tell
/// them apart — and, because
/// these are not the shared no-op thunk, a `.call`/`.apply` on the value flows
/// through the normal closure-dispatch path straight into the thunk, where the
/// brand check runs.
/// R-DECL-FILL: [`install_typed_array_proto_methods`] for a
/// `%TypedArray%.prototype` born on its declared layout: the same function
/// objects, each filled into its declared slot (the methods are the layout's
/// keys from `ta_proto_pos::FIRST_METHOD`, in this list's order; checked
/// against the declaration by test). Returns the `values` function, which
/// `@@iterator` is (ECMA-262 23.2.3.37).
pub(crate) fn fill_typed_array_proto_methods(fill: super::layout_desc::DeclFill) -> f64 {
    use crate::object::runtime_layouts::ta_proto_pos as p;
    let mut values = f64::from_bits(crate::value::TAG_UNDEFINED);
    for (i, &(name, arity)) in TYPED_ARRAY_PROTO_METHODS.iter().enumerate() {
        let pos = p::FIRST_METHOD + i as u32;
        let value = super::decl_fill_members::method(fill, pos, name, thunk_for(name), arity);
        if pos == p::VALUES {
            values = value;
        }
    }
    values
}

pub(crate) fn install_typed_array_proto_methods(proto_obj: *mut ObjectHeader) {
    // `TYPED_ARRAY_PROTO_METHODS` is in node's own-key order (`Reflect.ownKeys`).
    use super::global_this::install_proto_method as ipm;
    for &(name, arity) in TYPED_ARRAY_PROTO_METHODS {
        // The visible spec `.length` is `arity`; the body's info declares the
        // uniform 3-argument ABI width, so omitted trailing arguments are
        // padded with `undefined` — except `lastIndexOf` and the reducers,
        // which tell omitted optional arguments from an explicit `undefined`
        // and so take one fixed argument plus a rest array (`thunk_for`).
        ipm(proto_obj, name, thunk_for(name), arity);
    }
}

/// Map a method name to its dedicated brand-checking thunk. Unknown names fall
/// back to a generic dispatcher keyed off the closure's recorded `.name` — but
/// every entry in `TYPED_ARRAY_PROTO_METHODS` has a concrete thunk so the lookup
/// is exhaustive in practice.
fn thunk_for(name: &str) -> *const crate::closure::JsFunctionInfo {
    match name {
        "at" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.at", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_at_metadata))] export crate::object::typed_array_proto_thunks::ta_at_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "copyWithin" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.copyWithin", spec = {length = 2}, emit = metadata(realm_typedarray_prototype_copywithin_metadata))] export crate::object::typed_array_proto_thunks::ta_copy_within_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "entries" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.entries", spec = {length = 0}, emit = metadata(realm_typedarray_prototype_entries_metadata))] export crate::object::typed_array_proto_thunks::ta_entries_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "every" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.every", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_every_metadata))] export crate::object::typed_array_proto_thunks::ta_every_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "fill" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.fill", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_fill_metadata))] export crate::object::typed_array_proto_thunks::ta_fill_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "filter" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.filter", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_filter_metadata))] export crate::object::typed_array_proto_thunks::ta_filter_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "find" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.find", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_find_metadata))] export crate::object::typed_array_proto_thunks::ta_find_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "findIndex" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.findIndex", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_findindex_metadata))] export crate::object::typed_array_proto_thunks::ta_find_index_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "findLast" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.findLast", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_findlast_metadata))] export crate::object::typed_array_proto_thunks::ta_find_last_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "findLastIndex" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.findLastIndex", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_findlastindex_metadata))] export crate::object::typed_array_proto_thunks::ta_find_last_index_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "forEach" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.forEach", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_foreach_metadata))] export crate::object::typed_array_proto_thunks::ta_for_each_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "includes" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.includes", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_includes_metadata))] export crate::object::typed_array_proto_thunks::ta_includes_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "indexOf" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.indexOf", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_indexof_metadata))] export crate::object::typed_array_proto_thunks::ta_index_of_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "join" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.join", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_join_metadata))] export crate::object::typed_array_proto_thunks::ta_join_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "keys" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.keys", spec = {length = 0}, emit = metadata(realm_typedarray_prototype_keys_metadata))] export crate::object::typed_array_proto_thunks::ta_keys_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "lastIndexOf" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.lastIndexOf")] export crate::object::typed_array_proto_thunks::ta_last_index_of_thunk, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN))
        }
        "map" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.map", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_map_metadata))] export crate::object::typed_array_proto_thunks::ta_map_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "reduce" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.reduce")] export crate::object::typed_array_proto_thunks::ta_reduce_thunk, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN))
        }
        "reduceRight" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.reduceRight")] export crate::object::typed_array_proto_thunks::ta_reduce_right_thunk, 2; with_rest(1), with_flags(crate::closure::FN_BUILTIN))
        }
        "reverse" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.reverse", spec = {length = 0}, emit = metadata(realm_typedarray_prototype_reverse_metadata))] export crate::object::typed_array_proto_thunks::ta_reverse_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "set" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.set", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_set_metadata))] export crate::object::typed_array_proto_thunks::ta_set_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "slice" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.slice", spec = {length = 2}, emit = metadata(realm_typedarray_prototype_slice_metadata))] export crate::object::typed_array_proto_thunks::ta_slice_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "some" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.some", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_some_metadata))] export crate::object::typed_array_proto_thunks::ta_some_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "sort" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.sort", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_sort_metadata))] export crate::object::typed_array_proto_thunks::ta_sort_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "subarray" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.subarray", spec = {length = 2}, emit = metadata(realm_typedarray_prototype_subarray_metadata))] export crate::object::typed_array_proto_thunks::ta_subarray_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "toLocaleString" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.toLocaleString", spec = {length = 0}, emit = metadata(realm_typedarray_prototype_tolocalestring_metadata))] export crate::object::typed_array_proto_thunks::ta_to_locale_string_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "toReversed" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.toReversed", spec = {length = 0}, emit = metadata(realm_typedarray_prototype_toreversed_metadata))] export crate::object::typed_array_proto_thunks::ta_to_reversed_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "toSorted" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.toSorted", spec = {length = 1}, emit = metadata(realm_typedarray_prototype_tosorted_metadata))] export crate::object::typed_array_proto_thunks::ta_to_sorted_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "values" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.values", spec = {length = 0}, emit = metadata(realm_typedarray_prototype_values_metadata))] export crate::object::typed_array_proto_thunks::ta_values_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        "with" => {
            crate::fn_info!(#[realm("%TypedArray%.prototype.with", spec = {length = 2}, emit = metadata(realm_typedarray_prototype_with_metadata))] export crate::object::typed_array_proto_thunks::ta_with_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
        _ => {
            crate::fn_info!(ta_generic_thunk, 3; with_declared(3), with_flags(crate::closure::FN_BUILTIN))
        }
    }
}

/// The code of the builtin method `name` of `%TypedArray%.prototype` or, with
/// `uint8`, of `Uint8Array.prototype`, when the by-name dispatcher's body for
/// `name` is that builtin. `toLocaleString` has no by-name body.
pub(super) fn builtin_method_code(name: &str, uint8: bool) -> Option<*const u8> {
    match name {
        "toLocaleString" => return None,
        "toBase64" if uint8 => return Some(u8_to_base64_thunk as *const u8),
        "toHex" if uint8 => return Some(u8_to_hex_thunk as *const u8),
        "setFromBase64" if uint8 => return Some(u8_set_from_base64_thunk as *const u8),
        "setFromHex" if uint8 => return Some(u8_set_from_hex_thunk as *const u8),
        _ => {}
    }
    // SAFETY: `thunk_for` answers a static function info.
    let code = unsafe { (*thunk_for(name)).code };
    (code != ta_generic_thunk as *const u8).then_some(code)
}

/// The key position of the builtin method `name` in `%TypedArray%.prototype`'s
/// declaration; no kind prototype declares a key of these names
/// (`typed_array_method_position` proves both when it is evaluated).
pub(super) fn method_position(name: &str) -> Option<u32> {
    use crate::object::runtime_layouts::{atom_hash, typed_array_method_position};
    macro_rules! positions {
        ($($method:literal)*) => {
            match name {
                $($method => {
                    const POSITION: u32 =
                        typed_array_method_position(atom_hash($method.as_bytes()));
                    Some(POSITION)
                })*
                _ => None,
            }
        };
    }
    positions!("entries" "keys" "values" "at" "copyWithin" "every" "fill" "filter" "find"
        "findIndex" "findLast" "findLastIndex" "forEach" "includes" "indexOf" "join"
        "lastIndexOf" "map" "reverse" "reduce" "reduceRight" "set" "slice" "some" "sort"
        "subarray" "toReversed" "toSorted" "with")
}

/// Throw `TypeError: <fn> called on incompatible receiver` (Test262's brand
/// checks assert only the error *type*; the wording is informational). Never
/// returns.
fn throw_not_typed_array(method: &str) -> ! {
    let msg = format!("Method %TypedArray%.prototype.{method} called on incompatible receiver");
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

/// Brand-check the `this` receiver as a real TypedArray.
/// Returns the cleaned receiver, or throws a `TypeError`.
#[inline]
unsafe fn ta_receiver_or_throw(
    this: crate::closure::JsThis,
    method: &str,
) -> TypedArrayProtoReceiver {
    let bits = this.bits();
    // A TypedArray receiver reaches here in either of two boxings: a NaN-boxed
    // `POINTER_TAG` value (top16 >= 0x7FF8) or a *raw* heap pointer whose top16
    // is 0 (the receiver-typed fast path threads the bare pointer — see the
    // raw-pointer arm in `native_call_method`). Resolve both to a clean address
    // and brand-check it against the typed-array registry.
    // #10694: the brand probes read the cell's header, so only a POINTER
    // payload or an allocator-owned raw word is an address here (any other
    // tag's payload — an inline short string's bytes — is not one).
    let addr = crate::value::addr_class::object_ref_addr(f64::from_bits(bits));
    if addr == 0 {
        throw_not_typed_array(method)
    }
    if crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some() {
        return TypedArrayProtoReceiver::TypedArray(
            addr as *mut crate::typedarray_hook_slots::TypedArrayHeader,
        );
    }
    if is_typed_array_buffer(addr) {
        return TypedArrayProtoReceiver::Uint8Buffer(addr);
    }
    throw_not_typed_array(method)
}

#[cfg(test)]
thread_local! {
/// Every entry into [`is_typed_array_buffer`], i.e. every caller that could not
/// rule a Buffer receiver out more cheaply. Mirrors #8140's
/// `TEST_TA_REGISTRY_PROBES` and exists for the same reason: the
/// `arena_payload_has_gc_type` gate that lets an ordinary array skip this probe
/// is asserted against it, so deleting the gate fails a test even though the
/// ANSWER stays correct. A fast path nobody can prove ran is not a fast path.
///
/// Per THREAD, not per process: `cargo test` runs each case on its own thread.
    static TEST_BUFFER_GATE_PROBES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn test_buffer_gate_probe_count() -> u64 {
    TEST_BUFFER_GATE_PROBES.with(|c| c.get())
}

pub(crate) fn is_typed_array_buffer(addr: usize) -> bool {
    #[cfg(test)]
    TEST_BUFFER_GATE_PROBES.with(|c| c.set(c.get().wrapping_add(1)));
    crate::buffer::is_uint8_view_buffer(addr)
}

#[inline]
fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[inline]
fn pointer_value(addr: usize) -> f64 {
    f64::from_bits(crate::value::JSValue::pointer(addr as *mut u8).bits())
}

#[inline]
fn arg_or_undefined(args: crate::gc::RootedArgs<'_>, index: usize) -> f64 {
    args.at(index)
}

#[inline]
fn is_undefined_arg(value: f64) -> bool {
    crate::value::JSValue::from_bits(value.to_bits()).is_undefined()
}

#[inline]
fn to_integer_or_infinity(value: f64) -> f64 {
    // 7.1.5 ToIntegerOrInfinity( ToNumber( value ) ): an object operand
    // runs its valueOf (the same js_number_coerce as the other index operands); a
    // plain double passes one tag test.
    let number = if (value.to_bits() & 0x7FFF_0000_0000_0000) < 0x7FF9_0000_0000_0000 {
        value
    } else {
        crate::builtins::js_number_coerce(value)
    };
    if number.is_nan() || number == 0.0 {
        0.0
    } else if !number.is_finite() {
        number
    } else {
        number.trunc()
    }
}

#[inline]
fn uint8_relative_index_arg(
    args: crate::gc::RootedArgs<'_>,
    index: usize,
    len: usize,
    default: usize,
) -> usize {
    let Some(value) = args.get(index) else {
        return default;
    };
    if is_undefined_arg(value) {
        return default;
    }
    let n = to_integer_or_infinity(value);
    if n == f64::INFINITY {
        return len;
    }
    if n == f64::NEG_INFINITY {
        return 0;
    }
    let n = n as i64;
    if n < 0 {
        (len as i64 + n).max(0) as usize
    } else {
        (n as usize).min(len)
    }
}

#[inline]
fn to_uint8(value: f64) -> u8 {
    // The shared element conversion: ToNumber (an object's `valueOf` runs, a
    // BigInt or a Symbol throws), then ToUint8. It can run program code, so
    // every caller converts before it reads the receiver's address.
    crate::typedarray_hook_slots::jsvalue_to_uint8(value)
}

#[inline]
unsafe fn uint8_len(addr: usize) -> usize {
    crate::buffer::store::length(addr)
}

#[inline]
unsafe fn uint8_get(addr: usize, index: usize) -> u8 {
    crate::buffer::js_buffer_get(addr as *const crate::buffer::BufferHeader, index as i32) as u8
}

#[inline]
unsafe fn uint8_set(addr: usize, index: usize, value: u8) {
    crate::buffer::js_buffer_set(
        addr as *mut crate::buffer::BufferHeader,
        index as i32,
        value as i32,
    );
}

/// The species default for `map` and `filter`: a `Buffer` stays a `Buffer`.
unsafe fn uint8_alloc_keep_brand(
    source_addr: usize,
    len: usize,
) -> *mut crate::buffer::BufferHeader {
    let brand = if crate::buffer::is_uint8array_buffer(source_addr) {
        crate::buffer::bytes::Brand::Uint8Array
    } else {
        crate::buffer::bytes::Brand::Buffer
    };
    uint8_alloc(brand, len)
}

/// TypedArrayCreateSameType (`with`, `toReversed`, `toSorted`) builds the
/// intrinsic `Uint8Array`, even from a `Buffer` receiver (#16110).
unsafe fn uint8_alloc_same_type(len: usize) -> *mut crate::buffer::BufferHeader {
    uint8_alloc(crate::buffer::bytes::Brand::Uint8Array, len)
}

unsafe fn uint8_alloc(
    brand: crate::buffer::bytes::Brand,
    len: usize,
) -> *mut crate::buffer::BufferHeader {
    let (value, pin) =
        crate::buffer::bytes::new_bytes(brand, len, crate::buffer::bytes::Init::Uninit);
    drop(pin);
    crate::value::JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::buffer::BufferHeader>()
        .cast_mut()
}

/// `TypedArraySpeciesCreate` for a `Uint8Array`-branded buffer: `Some(C)` when
/// the instance's `constructor[@@species]` names something other than the
/// intrinsic `Uint8Array` (a subclass or a species override). Node `Buffer`s keep
/// their same-brand allocation.
unsafe fn uint8_custom_species(addr: usize) -> Option<f64> {
    if !crate::buffer::is_uint8array_buffer(addr) {
        return None;
    }
    match crate::typedarray::species::species_constructor(addr, crate::typedarray::KIND_UINT8) {
        crate::typedarray::species::SpeciesChoice::Custom(c) => Some(c),
        crate::typedarray::species::SpeciesChoice::Default => None,
    }
}

/// `slice` / `subarray` of a Uint8Array whose species constructor `c` is not
/// the default: `A = TypedArraySpeciesCreate(O, « count »)` filled element by
/// element (`Get(O, k)`, `Set(A, n)`: `c` may make any kind), or
/// `TypedArraySpeciesCreate(O, « buffer, beginByteOffset[, newLength] »)`, the
/// new view over the receiver's buffer (no length for a length-tracking
/// receiver without an `end`).
unsafe fn uint8_species_slice(
    scope: &crate::gc::RuntimeHandleScope,
    recv: &RootedUint8Buffer<'_>,
    c: f64,
    method: &str,
    start: usize,
    end: usize,
    end_absent: bool,
) -> f64 {
    use crate::typedarray::species;
    let count = end.saturating_sub(start);
    let kind = crate::typedarray::KIND_UINT8;
    if method == "slice" {
        let made = species::species_create_length(&species::SpeciesChoice::Custom(c), kind, count);
        let made = scope.root_nanbox_f64(made);
        if count == 0 {
            return made.get_nanbox_f64();
        }
        let live = crate::buffer::store::validated_length(recv.live().0);
        for n in 0..count.min(live.saturating_sub(start)) {
            let (addr, _) = recv.live();
            let value = uint8_get(addr, start + n) as f64;
            let out = crate::typedarray_props::typed_array_addr_from_value(made.get_nanbox_f64())
                .unwrap_or(0);
            crate::typedarray_props::species_result_store(out, n, value);
        }
        return made.get_nanbox_f64();
    }
    let (addr, _) = recv.live();
    let buffer = crate::buffer::ensure_buffer_ab_alias(addr);
    let offset = crate::buffer::view::lookup(addr).map_or(0, |v| v.offset) as usize + start;
    let length = if end_absent && crate::buffer::view::is_length_tracking(addr) {
        undefined()
    } else {
        count as f64
    };
    species::species_create_args(
        c,
        &[
            crate::value::js_nanbox_pointer(buffer as i64),
            offset as f64,
            length,
        ],
    )
}

unsafe fn uint8_copy_to_new(source_addr: usize) -> *mut crate::buffer::BufferHeader {
    let len = uint8_len(source_addr);
    let out = uint8_alloc_same_type(len);
    for i in 0..len {
        uint8_set(out as usize, i, uint8_get(source_addr, i));
    }
    out
}

#[inline]
fn bool_value(value: bool) -> f64 {
    f64::from_bits(crate::value::JSValue::bool(value).bits())
}

#[inline]
fn string_value(value: *mut crate::string::StringHeader) -> f64 {
    f64::from_bits(crate::value::JSValue::string_ptr(value).bits())
}

/// `values` / `keys` / `entries` of a `Uint8Array` byte cell: an Array
/// Iterator over the cell itself, read live at each step
/// (`array::typed_view_iter`), not over a copy of its bytes.
unsafe fn uint8_iterator(addr: usize, method: &str) -> f64 {
    let cell = crate::value::js_nanbox_pointer(addr as i64);
    let which = match method {
        "keys" => 1,
        "entries" => 2,
        _ => 0,
    };
    crate::array::typed_view_iter(cell, which)
}

fn uint8_at_index(args: crate::gc::RootedArgs<'_>, len: usize) -> Option<usize> {
    let index = to_integer_or_infinity(arg_or_undefined(args, 0));
    if !index.is_finite() {
        return None;
    }
    let index = if index < 0.0 {
        len as i64 + index as i64
    } else {
        index as i64
    };
    (0..len as i64).contains(&index).then_some(index as usize)
}

fn uint8_search_needle(value: f64) -> Option<u8> {
    let js_value = crate::value::JSValue::from_bits(value.to_bits());
    if !js_value.is_number() {
        return None;
    }
    let number = js_value.to_number();
    if number == 0.0 {
        return Some(0);
    }
    if !number.is_finite() || number.fract() != 0.0 || !(0.0..=255.0).contains(&number) {
        return None;
    }
    Some(number as u8)
}

fn uint8_from_index(args: crate::gc::RootedArgs<'_>, len: usize) -> usize {
    let Some(value) = args.get(1) else {
        return 0;
    };
    if is_undefined_arg(value) {
        return 0;
    }
    let n = to_integer_or_infinity(value);
    if n == f64::INFINITY {
        return len;
    }
    if n == f64::NEG_INFINITY {
        return 0;
    }
    let n = n as i64;
    if n < 0 {
        (len as i64 + n).max(0) as usize
    } else {
        (n as usize).min(len)
    }
}

/// `%TypedArray%.prototype.lastIndexOf` steps 5-8: an ABSENT `fromIndex`
/// starts at the last element; a present one is ToIntegerOrInfinity, so an
/// explicit `undefined` or `NaN` is index 0.
fn uint8_last_from_index(args: crate::gc::RootedArgs<'_>, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let Some(value) = args.get(1) else {
        return Some(len - 1);
    };
    let n = to_integer_or_infinity(value);
    if n == f64::NEG_INFINITY {
        return None;
    }
    if n == f64::INFINITY {
        return Some(len - 1);
    }
    let n = n as i64;
    let index = if n < 0 {
        len as i64 + n
    } else {
        n.min(len as i64 - 1)
    };
    (index >= 0).then_some(index as usize)
}

/// `indexOf` / `includes` scan range `(start, end, len)`.
/// ToIntegerOrInfinity(fromIndex) runs before any needle comparison, so a
/// `valueOf` on the offset runs even when no byte can match. That `valueOf`
/// can shrink or detach the buffer: `end` is the length after it, while
/// `len` stays the length read first, which bounds the spec's loop.
unsafe fn uint8_forward_range(
    addr: usize,
    args: crate::gc::RootedArgs<'_>,
) -> Option<(usize, usize, usize)> {
    let len = uint8_len(addr);
    if len == 0 {
        return None;
    }
    let start = uint8_from_index(args, len);
    Some((start, len.min(uint8_len(addr)), len))
}

unsafe fn uint8_index_of(addr: usize, args: crate::gc::RootedArgs<'_>) -> f64 {
    // An index past `end` fails HasProperty, so it never matches.
    let Some((start, end, _)) = uint8_forward_range(addr, args) else {
        return -1.0;
    };
    let Some(needle) = args.first().and_then(uint8_search_needle) else {
        return -1.0;
    };
    (start..end)
        .find(|&i| uint8_get(addr, i) == needle)
        .map_or(-1.0, |i| i as f64)
}

unsafe fn uint8_last_index_of(addr: usize, args: crate::gc::RootedArgs<'_>) -> f64 {
    // `uint8_last_from_index` short-circuits on `len == 0` and converts
    // `fromIndex` before the needle is checked; the scan starts below the
    // length that conversion may have shrunk.
    let Some(start) = uint8_last_from_index(args, uint8_len(addr)) else {
        return -1.0;
    };
    let Some(needle) = args.first().and_then(uint8_search_needle) else {
        return -1.0;
    };
    let Some(last) = uint8_len(addr).checked_sub(1) else {
        return -1.0;
    };
    (0..=start.min(last))
        .rev()
        .find(|&i| uint8_get(addr, i) == needle)
        .map_or(-1.0, |i| i as f64)
}

unsafe fn uint8_includes(addr: usize, args: crate::gc::RootedArgs<'_>) -> f64 {
    let Some((start, end, len)) = uint8_forward_range(addr, args) else {
        return bool_value(false);
    };
    let Some(needle) = args.first().and_then(uint8_search_needle) else {
        // `includes` reads with [[Get]], so an index the buffer lost reads
        // `undefined` and matches an `undefined` needle.
        let undefined_needle = args.first().is_none_or(is_undefined_arg);
        return bool_value(undefined_needle && start.max(end) < len);
    };
    bool_value((start..end).any(|i| uint8_get(addr, i) == needle))
}

/// `%TypedArray%.prototype.toString` of a plain `Uint8Array` (brand
/// `BufferBrand::Uint8Array`): `Array.prototype.join` with `","`. A Node
/// `Buffer` overrides `toString` with the UTF-8 decode; a plain `Uint8Array`
/// does not, so `String(u)`, `` `${u}` `` and `u.toString()` join the bytes.
///
/// # Safety
/// `addr` is a live registered byte-indexed buffer.
pub(crate) unsafe fn uint8_array_to_string(addr: usize) -> f64 {
    uint8_join(
        addr,
        undefined(),
        crate::buffer::store::validated_length(addr),
    )
}

unsafe fn uint8_join(addr: usize, separator_value: f64, len: usize) -> f64 {
    let separator = if is_undefined_arg(separator_value) {
        b",".to_vec()
    } else {
        // `ToString(separator)`: a Symbol is a TypeError, not "Symbol(…)".
        if crate::symbol::js_is_symbol(separator_value) != 0 {
            crate::collection_iter::throw_type_error("Cannot convert a Symbol value to a string");
        }
        let separator = crate::value::js_jsvalue_to_string(separator_value);
        crate::string::string_as_bytes(separator as *const crate::string::StringHeader).to_vec()
    };
    let present = len.min(uint8_len(addr));
    let mut result = Vec::new();
    for i in 0..present {
        if i > 0 {
            result.extend_from_slice(&separator);
        }
        result.extend_from_slice(uint8_get(addr, i).to_string().as_bytes());
    }
    for _ in present.max(1)..len {
        result.extend_from_slice(&separator);
    }
    let out = crate::string::js_string_from_bytes(result.as_ptr(), result.len() as u32);
    std::hint::black_box(&result);
    string_value(out)
}

unsafe fn rest_values(rest_value: f64) -> crate::gc::HeldValues {
    let rest = crate::value::JSValue::from_bits(rest_value.to_bits());
    if !rest.is_pointer() {
        return crate::gc::HeldValues::new();
    }
    let arr = rest.as_pointer::<crate::array::ArrayHeader>();
    if arr.is_null() {
        return crate::gc::HeldValues::new();
    }
    let len = crate::array::js_array_length(arr) as usize;
    let mut values = crate::gc::HeldValues::with_capacity(len);
    for i in 0..len {
        values.push(crate::array::js_array_get_f64(arr, i as u32));
    }
    values
}

unsafe fn first_arg_with_rest(first: f64, rest: f64) -> crate::gc::HeldValues {
    let mut args = crate::gc::HeldValues::with_capacity(2);
    args.push(first);
    args.extend(rest_values(rest));
    args
}

fn validate_callback(args: crate::gc::RootedArgs<'_>) -> *const crate::closure::ClosureHeader {
    crate::array::js_validate_array_callback(arg_or_undefined(args, 0))
        as *const crate::closure::ClosureHeader
}

fn validate_comparator(args: crate::gc::RootedArgs<'_>) -> *const crate::closure::ClosureHeader {
    if args.is_empty() {
        std::ptr::null()
    } else {
        crate::array::js_validate_array_comparator(args.at(0))
            as *const crate::closure::ClosureHeader
    }
}

/// A Buffer-backed `Uint8Array` receiver (or `map`/`toSorted` result) kept
/// LIVE for the duration of a user-callback loop.
///
/// `dispatch_uint8_buffer_method` runs user code with the receiver reachable
/// only through a raw `usize` parameter and the native stack, which an
/// evacuating minor does not scan. `array::buffer_receiver_dispatch` roots it
/// at the boundary; the `%TypedArray%.prototype` thunk and
/// `dispatch_buffer_method`'s catch-all — the other two entries — do not, so
/// the root belongs here, where all three get it.
///
/// # Why the ADDRESS is read once per dispatch, not once per element
///
/// A raw address held across a call is normally a stale copy
/// (`docs/src/internals/gc-rooting-invariant.md`). A Buffer is the documented
/// exception: `buffer_alloc` allocates it with `arena_alloc_gc_old` and sets
/// `GC_FLAG_TENURED` (`buffer/header.rs`) — the same old-arena space
/// `typed_array_alloc` describes as "non-movable space: raw data pointers are
/// handed out". Non-moving is not the same as LIVE, though — a full
/// mark-sweep reclaims an unmarked old-arena object — which is why the
/// receiver is still rooted here, and why the `%TypedArray%` siblings in
/// `typedarray/iterate.rs` root theirs (`CallbackLoop`) while keeping the raw
/// address for element access.
///
/// The one collector arm that relocates an old-arena page is old-page defrag,
/// and it is opt-in (`PERRY_GC_OLD_DEFRAG=1`, `gc/oldgen_defrag.rs`,
/// deliberately default-off until a fragmentation workload exists that can
/// exercise it). Making that arm safe is a TREE-WIDE property of every holder
/// of an old-arena raw address, not something one dispatcher can establish —
/// so this type buys liveness plus a single post-validation read, and the
/// invariant is named rather than re-checked 2.6M times per `forEach`.
/// Re-reading it per element measured **+19 %** on a `Uint8Array`
/// forEach/map/reduce benchmark, for a knob that is off.
///
/// The callback closure below is the opposite case and IS re-read per element:
/// it genuinely moves.
struct RootedUint8Buffer<'s> {
    handle: crate::gc::RuntimeHandle<'s>,
}

impl<'s> RootedUint8Buffer<'s> {
    #[inline]
    fn new(scope: &'s crate::gc::RuntimeHandleScope, addr: usize) -> Self {
        Self {
            handle: scope.root_nanbox_f64(pointer_value(addr)),
        }
    }

    /// The address and the receiver value from ONE handle read.
    ///
    /// Taken after `validate_callback` (which allocates on its throw path) and
    /// before the loop, so it is a post-allocation read. On Darwin a
    /// `perry_thread_local!` access is a `tlv_get_addr` CALL, which is why
    /// this is one read and not two.
    #[inline]
    fn live(&self) -> (usize, f64) {
        let value = self.handle.get_nanbox_f64();
        (
            (value.to_bits() & crate::value::POINTER_MASK) as usize,
            value,
        )
    }
}

/// A callback closure rooted for the duration of a loop that invokes it once
/// per element, with its address RE-READ from the root before every call.
///
/// **This is the live half of #8179.** A closure is an ordinary nursery
/// allocation (`GC_TYPE_CLOSURE`),
/// and a callback handed in by a frameless caller — the arrow in
/// `Uint8Array.prototype.map.call(u, v => v + 1)` — is reachable ONLY through
/// a raw parameter plus the native stack, which an evacuating minor does not
/// scan. `js_array_map` has carried the same root since gh #6206 / #6081; this
/// dispatcher had it on one of its three entries.
///
/// `tests/parity/language/typed-array/gc/uint8-buffer-callback-rooting.ts` reproduces it on
/// the SHIPPED DEFAULT (`TypeError: value is not a function`, exit 1) and,
/// under `PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_SEED=7
/// PERRY_GC_PROTECT_FROMSPACE=1`, faults precisely — on the FIRST scheduled
/// collection:
///
/// ```text
/// [gc-fromspace-protect] FAULT: signal 10 at 0x2454161058c
///   last-known object: user_ptr=0x24541610580 obj_type=4 size=24
/// [gc-schedule] FAILURE (signal 10) under seed=7
/// [gc-schedule]   safepoints=1 scheduled_collections=1
/// ```
///
/// `obj_type=4` is `GC_TYPE_CLOSURE`, and the faulting address is
/// `user_ptr + 12` — `CLOSURE_TYPE_TAG_OFFSET`, i.e. `get_valid_func_ptr`'s
/// `CLOSURE_MAGIC` probe reading a retired from-space closure header. After
/// the fix the same seed runs to completion with the instrument's own liveness
/// verdict showing the subject was live: `safepoints=5306
/// scheduled_collections=5306 copying_minors=5306 moved_objects=25760`.
///
/// #8180: each type also carries the closure's dispatch strategy, resolved
/// ONCE for the whole loop (`closure/dispatch/direct.rs`) instead of
/// re-derived per element by `js_closure_callN`.
macro_rules! rooted_callback {
    ($name:ident, $site:ident, $($arg:ident),+) => {
        struct $name<'s> {
            handle: crate::gc::RuntimeHandle<'s>,
            /// The callback's `this`: the method's `thisArg` argument, rooted
            /// because the callback can collect and the value can move.
            this_arg: crate::gc::RuntimeHandle<'s>,
            site: crate::closure::$site,
        }

        impl<'s> $name<'s> {
            // Not every instantiation of this macro is built through `new`.
            #[allow(dead_code)]
            #[inline]
            fn new(
                scope: &'s crate::gc::RuntimeHandleScope,
                callback: *const crate::closure::ClosureHeader,
            ) -> Self {
                Self::with_this(scope, callback, undefined())
            }

            #[inline]
            fn with_this(
                scope: &'s crate::gc::RuntimeHandleScope,
                callback: *const crate::closure::ClosureHeader,
                this_arg: f64,
            ) -> Self {
                Self {
                    handle: scope.root_raw_const_ptr(callback),
                    this_arg: scope.root_nanbox_f64(this_arg),
                    site: crate::closure::$site::resolve(callback),
                }
            }

            /// `with_const_ptr`, not a bare `get_raw_const_ptr`: the pointer is
            /// an ARGUMENT to a C-ABI call, a position `across_*` cannot
            /// express (it hands the address back only AFTER the call returns).
            ///
            /// The pre-call address is never bound across a call either way —
            /// the handle is re-read on EVERY iteration, immediately before the
            /// pointer is consumed, and the root is a `RawTagged` slot that
            /// `scan_runtime_handle_roots_mut` both marks and REWRITES. So a
            /// collection during call `i` is reflected in the address call
            /// `i + 1` uses, which is precisely the ordering `across_*` exists
            /// to enforce. The resolved `site` needs no such treatment: it is a
            /// static CODE address, which relocation does not change.
            #[inline]
            fn call(&self, $($arg: f64),+) -> f64 {
                self.handle
                    .with_const_ptr::<crate::closure::ClosureHeader, _>(|cb| {
                        self.site.call(cb, crate::closure::JsThis::from_f64(self.this_arg.get_nanbox_f64()), $($arg),+)
                    })
            }
        }
    };
}

rooted_callback!(RootedCallback3, DirectCall3, arg0, arg1, arg2);
rooted_callback!(RootedCallback4, DirectCall4, arg0, arg1, arg2, arg3);

/// `slice` / `subarray` of a Uint8Array byte cell (23.2.3.27, 23.2.3.30):
/// ToIntegerOrInfinity operands, then TypedArraySpeciesCreate. `cell_plain`:
/// the caller's walk of the cell's own keys found neither `constructor` nor a
/// [[Prototype]] link ([`crate::typedarray::species::cell_plain`]).
///
/// # Safety
/// `addr` is a live byte cell of the Uint8Array brand (the caller read it).
pub(crate) unsafe fn uint8_slice_method(
    addr: usize,
    method: &str,
    args: crate::gc::RootedArgs<'_>,
    cell_plain: bool,
) -> f64 {
    uint8_slice_body(addr, method, args, true, Some(cell_plain))
}

/// Is each index operand of a `slice` / `subarray` a number or undefined,
/// whose conversion runs no program code?
#[inline(always)]
pub(super) fn indices_ran_no_code(args: crate::gc::RootedArgs<'_>) -> bool {
    (0..args.len().min(2)).all(|i| {
        let v = crate::value::JSValue::from_bits(args.at(i).to_bits());
        v.is_number() || v.is_undefined()
    })
}

/// The cell's half of the species proof after the operand conversions: the
/// caller's own-key answer while neither operand could have run program code
/// (each is a number or undefined), else a fresh walk of the cell's keys.
#[inline(always)]
unsafe fn uint8_cell_plain_after(
    addr: usize,
    args: crate::gc::RootedArgs<'_>,
    cell_plain: Option<bool>,
) -> bool {
    match cell_plain {
        Some(plain) if indices_ran_no_code(args) => plain,
        _ => crate::typedarray::species::cell_plain(addr),
    }
}

/// The one `slice` / `subarray` body of a byte cell. `uint8_brand`: the cell
/// is a `Uint8Array` (TypedArraySpeciesCreate); a Node `Buffer` keeps its
/// same-brand result. `cell_plain`: the caller's own-key answer, if it has one
/// ([`uint8_slice_method`]).
#[inline(always)]
unsafe fn uint8_slice_body(
    addr: usize,
    method: &str,
    args: crate::gc::RootedArgs<'_>,
    uint8_brand: bool,
    cell_plain: Option<bool>,
) -> f64 {
    // subarray defers the detached check to the species constructor.
    let len = if method == "slice" {
        crate::buffer::store::validated_length(addr)
    } else {
        uint8_len(addr)
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = RootedUint8Buffer::new(&scope, addr);
    let start = uint8_relative_index_arg(args, 0, len, 0);
    let end_absent = args.get(1).is_none_or(is_undefined_arg);
    let end = uint8_relative_index_arg(args, 1, len, len);
    if uint8_brand
        && !(uint8_cell_plain_after(recv.live().0, args, cell_plain)
            && crate::typedarray::species::realm_default(crate::typedarray::KIND_UINT8))
        && let crate::typedarray::species::SpeciesChoice::Custom(c) =
            crate::typedarray::species::species_constructor(
                recv.live().0,
                crate::typedarray::KIND_UINT8,
            )
    {
        return uint8_species_slice(&scope, &recv, c, method, start, end, end_absent);
    }
    let (addr, _) = recv.live();
    let source = addr as *const crate::buffer::BufferHeader;
    let result = if method == "slice" && end <= start {
        uint8_alloc_same_type(0)
    } else if method == "slice" {
        crate::buffer::copy_byte_range(source, start as u32, (end - start) as u32)
    } else if indices_ran_no_code(args) {
        crate::buffer::js_buffer_slice(source, start as i32, end as i32)
    } else {
        let tracks = end_absent && crate::buffer::view::is_length_tracking(addr);
        let len = len as u32;
        crate::buffer::subarray_after_conversions(source, len, start as i32, end as i32, tracks)
    };
    // #10873 (ES2024): a subarray of a length-tracking view taken WITHOUT an
    // `end` is itself length-tracking.
    if method == "subarray" && end_absent && crate::buffer::view::is_length_tracking(addr) {
        crate::buffer::view::mark_length_tracking(result as usize);
    }
    pointer_value(result as usize)
}

pub(crate) unsafe fn dispatch_uint8_buffer_method(
    addr: usize,
    method: &str,
    args: crate::gc::RootedArgs<'_>,
) -> Option<f64> {
    crate::typedarray_hook_slots::uint8_dispatch()(addr, method, args)
}

/// The body of [`dispatch_uint8_buffer_method`], reached through its install.
pub(crate) unsafe fn dispatch_installed_uint8_method(
    addr: usize,
    method: &str,
    args: crate::gc::RootedArgs<'_>,
) -> Option<f64> {
    // These methods validate at their own spec steps.
    match method {
        "slice" | "subarray" => {
            let uint8_brand = crate::buffer::is_uint8array_buffer(addr);
            return Some(uint8_slice_body(addr, method, args, uint8_brand, None));
        }
        "set" => {
            // The body itself: a lookup of `set` on the receiver would find
            // this very function when the receiver owns a copy of it.
            return super::buffer_dispatch::dispatch_builtin_buffer_body(addr, method, args, false);
        }
        "entries" | "keys" | "values" => return Some(uint8_iterator(addr, method)),
        _ => {}
    }
    let len = crate::buffer::store::validated_length(addr);
    // Root the receiver for the whole dispatch. Its ADDRESS is then taken from
    // the root once per arm — after the callback validation, before the loop —
    // rather than being carried in from the parameter; see `RootedUint8Buffer`
    // for why once-per-arm and not once-per-element.
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = RootedUint8Buffer::new(&scope, addr);
    // Shadow the raw parameter: nothing below may reach the receiver except
    // through the rooted handle.
    #[allow(unused_variables, clippy::let_unit_value)]
    let addr = ();

    let result = match method {
        "at" => match uint8_at_index(args, len) {
            Some(index) => {
                crate::buffer::js_buffer_index_get_value(recv.live().0 as *const _, index as i32)
            }
            None => undefined(),
        },
        "copyWithin" => {
            let to = uint8_relative_index_arg(args, 0, len, 0);
            let from = uint8_relative_index_arg(args, 1, len, 0);
            let final_ = uint8_relative_index_arg(args, 2, len, len);
            let count = final_.saturating_sub(from).min(len.saturating_sub(to));
            let (addr, receiver) = recv.live();
            if count > 0 {
                let live = crate::buffer::store::validated_length(addr);
                let count = count.min(live.saturating_sub(from.max(to)));
                let block: Vec<u8> = (0..count).map(|i| uint8_get(addr, from + i)).collect();
                for (i, value) in block.into_iter().enumerate() {
                    uint8_set(addr, to + i, value);
                }
            }
            receiver
        }
        "fill" => {
            // `to_uint8` runs ToNumber, which fires a user `valueOf` on an
            // object argument — so it is a collection point, and it is
            // sequenced BEFORE the `recv.live()` read on purpose.
            let value = to_uint8(arg_or_undefined(args, 0));
            let start = uint8_relative_index_arg(args, 1, len, 0);
            let end = uint8_relative_index_arg(args, 2, len, len);
            let (addr, receiver) = recv.live();
            let live = crate::buffer::store::validated_length(addr);
            for i in start..end.min(live) {
                uint8_set(addr, i, value);
            }
            receiver
        }
        "map" => {
            let cb = RootedCallback3::with_this(
                &scope,
                validate_callback(args),
                arg_or_undefined(args, 1),
            );
            if let Some(c) = uint8_custom_species(recv.live().0) {
                let made = crate::typedarray::species::species_create_length(
                    &crate::typedarray::species::SpeciesChoice::Custom(c),
                    crate::typedarray::KIND_UINT8,
                    len,
                );
                let made = scope.root_nanbox_f64(made);
                for i in 0..len {
                    let (addr, receiver) = recv.live();
                    let mapped = cb.call(
                        crate::buffer::js_buffer_index_get_value(addr as *const _, i as i32),
                        i as f64,
                        receiver,
                    );
                    let out =
                        crate::typedarray_props::typed_array_addr_from_value(made.get_nanbox_f64())
                            .unwrap_or(0);
                    crate::typedarray_props::species_result_store(out, i, mapped);
                }
                return Some(made.get_nanbox_f64());
            }
            // `uint8_alloc_keep_brand` allocates, so the receiver read is
            // sequenced AFTER it.
            // Keep the fresh output live while the callback can run a full
            // mark-sweep. Unlike a copying minor, the full collector can
            // reclaim an old-arena Buffer that exists only in a Rust local.
            let out =
                RootedUint8Buffer::new(&scope, uint8_alloc_keep_brand(recv.live().0, len) as usize);
            let (addr, receiver) = recv.live();
            let out_addr = out.live().0;
            for i in 0..len {
                let value = crate::buffer::js_buffer_index_get_value(addr as *const _, i as i32);
                let mapped = cb.call(value, i as f64, receiver);
                uint8_set(out_addr, i, to_uint8(mapped));
            }
            out.live().1
        }
        "filter" => {
            let cb = RootedCallback3::with_this(
                &scope,
                validate_callback(args),
                arg_or_undefined(args, 1),
            );
            let (addr, receiver) = recv.live();
            let mut kept = Vec::new();
            for i in 0..len {
                let value = crate::buffer::js_buffer_index_get_value(addr as *const _, i as i32);
                let keep = cb.call(value, i as f64, receiver);
                if crate::value::js_is_truthy(keep) != 0 {
                    kept.push(value);
                }
            }
            if let Some(c) = uint8_custom_species(recv.live().0) {
                let made = crate::typedarray::species::species_create_length(
                    &crate::typedarray::species::SpeciesChoice::Custom(c),
                    crate::typedarray::KIND_UINT8,
                    kept.len(),
                );
                let made = scope.root_nanbox_f64(made);
                for (i, value) in kept.into_iter().enumerate() {
                    let out =
                        crate::typedarray_props::typed_array_addr_from_value(made.get_nanbox_f64())
                            .unwrap_or(0);
                    crate::typedarray_props::species_result_store(out, i, value);
                }
                return Some(made.get_nanbox_f64());
            }
            let out = uint8_alloc_keep_brand(recv.live().0, kept.len());
            for (i, value) in kept.into_iter().enumerate() {
                uint8_set(out as usize, i, value as u8);
            }
            pointer_value(out as usize)
        }
        "every" => {
            let cb = RootedCallback3::with_this(
                &scope,
                validate_callback(args),
                arg_or_undefined(args, 1),
            );
            let (addr, receiver) = recv.live();
            for i in 0..len {
                let value = crate::buffer::js_buffer_index_get_value(addr as *const _, i as i32);
                let keep = cb.call(value, i as f64, receiver);
                if crate::value::js_is_truthy(keep) == 0 {
                    return Some(bool_value(false));
                }
            }
            bool_value(true)
        }
        "some" => {
            let cb = RootedCallback3::with_this(
                &scope,
                validate_callback(args),
                arg_or_undefined(args, 1),
            );
            let (addr, receiver) = recv.live();
            for i in 0..len {
                let value = crate::buffer::js_buffer_index_get_value(addr as *const _, i as i32);
                let keep = cb.call(value, i as f64, receiver);
                if crate::value::js_is_truthy(keep) != 0 {
                    return Some(bool_value(true));
                }
            }
            bool_value(false)
        }
        // #8137: `findLast` had NO arm, so it fell through to the catch-all
        // and threw `TypeError: (Buffer).findLast is not a function` — on the
        // STATIC receiver too (`new Uint8Array([3,1,2]).findLast(x => x < 3)`,
        // node: `2`). Its sibling `findLastIndex` was already served below,
        // which is why the hole survived: the two are always cited together.
        "find" | "findLast" => {
            let cb = RootedCallback3::with_this(
                &scope,
                validate_callback(args),
                arg_or_undefined(args, 1),
            );
            let (addr, receiver) = recv.live();
            let indexes: Box<dyn Iterator<Item = usize>> = if method == "find" {
                Box::new(0..len)
            } else {
                Box::new((0..len).rev())
            };
            for i in indexes {
                let value = crate::buffer::js_buffer_index_get_value(addr as *const _, i as i32);
                let keep = cb.call(value, i as f64, receiver);
                if crate::value::js_is_truthy(keep) != 0 {
                    return Some(value);
                }
            }
            undefined()
        }
        "findIndex" | "findLastIndex" => {
            let cb = RootedCallback3::with_this(
                &scope,
                validate_callback(args),
                arg_or_undefined(args, 1),
            );
            let (addr, receiver) = recv.live();
            let indexes: Box<dyn Iterator<Item = usize>> = if method == "findIndex" {
                Box::new(0..len)
            } else {
                Box::new((0..len).rev())
            };
            for i in indexes {
                let value = crate::buffer::js_buffer_index_get_value(addr as *const _, i as i32);
                let keep = cb.call(value, i as f64, receiver);
                if crate::value::js_is_truthy(keep) != 0 {
                    return Some(i as f64);
                }
            }
            -1.0
        }
        "forEach" => {
            let cb = RootedCallback3::with_this(
                &scope,
                validate_callback(args),
                arg_or_undefined(args, 1),
            );
            let (addr, receiver) = recv.live();
            for i in 0..len {
                let value = crate::buffer::js_buffer_index_get_value(addr as *const _, i as i32);
                let _ = cb.call(value, i as f64, receiver);
            }
            undefined()
        }
        "includes" => uint8_includes(recv.live().0, args),
        "indexOf" => uint8_index_of(recv.live().0, args),
        "lastIndexOf" => uint8_last_index_of(recv.live().0, args),
        "join" => uint8_join(recv.live().0, arg_or_undefined(args, 0), len),
        "toLocaleString" => uint8_join(recv.live().0, undefined(), len),
        "reduce" | "reduceRight" => {
            let cb = RootedCallback4::new(&scope, validate_callback(args));
            if len == 0 && args.len() < 2 {
                crate::array::throw_reduce_of_empty();
            }
            let reverse = method == "reduceRight";
            let (addr, receiver) = recv.live();
            let (accumulator, indexes): (f64, Box<dyn Iterator<Item = usize>>) = if args.len() >= 2
            {
                let iter: Box<dyn Iterator<Item = usize>> = if reverse {
                    Box::new((0..len).rev())
                } else {
                    Box::new(0..len)
                };
                (args.at(1), iter)
            } else if reverse {
                (
                    uint8_get(addr, len - 1) as f64,
                    Box::new((0..len - 1).rev()),
                )
            } else {
                (uint8_get(addr, 0) as f64, Box::new(1..len))
            };
            // The accumulator is the one value in this dispatcher that is
            // routinely a NURSERY object: a string/object/array seed, or a
            // fresh one returned by every callback. Held in a Rust local it is
            // a pre-move NaN-boxed address that an evacuating minor rewrites
            // nowhere.
            let acc = scope.root_nanbox_f64(accumulator);
            for i in indexes {
                let value = crate::buffer::js_buffer_index_get_value(addr as *const _, i as i32);
                let next = cb.call(acc.get_nanbox_f64(), value, i as f64, receiver);
                acc.set_nanbox_f64(next);
            }
            acc.get_nanbox_f64()
        }
        "reverse" => {
            let (addr, receiver) = recv.live();
            if len > 1 {
                let mut i = 0usize;
                let mut j = len - 1;
                while i < j {
                    let left = uint8_get(addr, i);
                    let right = uint8_get(addr, j);
                    uint8_set(addr, i, right);
                    uint8_set(addr, j, left);
                    i += 1;
                    j -= 1;
                }
            }
            receiver
        }
        "sort" | "toSorted" => {
            let cmp = validate_comparator(args);
            let (addr, receiver) = recv.live();
            // `toSorted`'s fresh Buffer must remain a GC root while the user
            // comparator runs. The receiver root covers in-place `sort`.
            let out = (method == "toSorted")
                .then(|| RootedUint8Buffer::new(&scope, uint8_copy_to_new(addr) as usize));
            // Read and written through the roots: the sort's buffers and the
            // comparator can trigger a GC.
            let at = || {
                out.as_ref()
                    .map_or_else(|| recv.live().0, |root| root.live().0)
            };
            if cmp.is_null() {
                let mut values: Vec<u8> = (0..len).map(|i| uint8_get(at(), i)).collect();
                values.sort_unstable();
                for (i, value) in values.into_iter().enumerate() {
                    uint8_set(at(), i, value);
                }
            } else {
                crate::array::sort_numbers(
                    cmp,
                    len,
                    &mut |values| {
                        for (i, value) in values.iter_mut().enumerate() {
                            *value = f64::from(uint8_get(at(), i));
                        }
                    },
                    &mut |sorted| {
                        for (i, &value) in sorted.iter().enumerate() {
                            uint8_set(at(), i, value as u8);
                        }
                    },
                );
            }
            if method == "sort" {
                receiver
            } else {
                out.as_ref().expect("toSorted output root").live().1
            }
        }
        "toReversed" => {
            let out = uint8_alloc_same_type(len);
            let (addr, _) = recv.live();
            for i in 0..len {
                uint8_set(out as usize, i, uint8_get(addr, len - 1 - i));
            }
            pointer_value(out as usize)
        }
        "with" => {
            // ToIntegerOrInfinity(index), then ToNumber(value) (program code),
            // then IsValidIntegerIndex on the live view, then the copy of the
            // original length; the address is read after the allocation.
            let index = uint8_at_index(args, len);
            let value = to_uint8(arg_or_undefined(args, 1));
            let Some(index) = index.filter(|&i| i < uint8_len(recv.live().0)) else {
                crate::typedarray_hook_slots::throw_range_error(b"Invalid typed array index");
            };
            let out = uint8_alloc_same_type(len);
            let (addr, _) = recv.live();
            let live_len = uint8_len(addr);
            for i in 0..len {
                let stored = if i == index {
                    value
                } else if i < live_len {
                    uint8_get(addr, i)
                } else {
                    0
                };
                uint8_set(out as usize, i, stored);
            }
            pointer_value(out as usize)
        }
        _ => return None,
    };
    Some(result)
}

/// Brand-check, then delegate to the shared dispatch tower with the supplied
/// argument slice. `dispatch_typed_array_method` handles every method name in
/// `TYPED_ARRAY_PROTO_METHODS`; the `unwrap_or(undefined)` guard never fires in
/// practice (the name set is kept in sync) but avoids a panic on drift.
///
/// One copy for all thunks: the check of the byte-cell births
/// (`scripts/gc_call_effects/byte_cell_births.txt`) knows it by this name as the caller that
/// tests the receiver.
#[inline(never)]
unsafe fn brand_then_dispatch(this: crate::closure::JsThis, method: &str, args: &[f64]) -> f64 {
    let receiver = ta_receiver_or_throw(this, method);
    // The thunk's arguments are register values: the entry roots them, and the
    // receiver with them (a temporary has no other root).
    let scope = crate::gc::RuntimeHandleScope::new();
    let _buffer = unsafe { scope.hold_buffer(args.as_ptr(), args.len()) };
    let args = scope.root_args(args);
    let _kept = scope.root_nanbox_f64(pointer_value(match receiver {
        TypedArrayProtoReceiver::TypedArray(ta) => ta as usize,
        TypedArrayProtoReceiver::Uint8Buffer(addr) => addr,
    }));
    match receiver {
        TypedArrayProtoReceiver::TypedArray(ta) => {
            match super::native_call_method::dispatch_typed_array_method(ta, method, args) {
                // Brand check passed and the tower handled the method.
                Some(r) => r,
                // The only `TYPED_ARRAY_PROTO_METHODS` entry the tower doesn't yet
                // resolve is `toLocaleString` (a separate formatting gap, out of scope
                // for this brand-check fix). The brand check already ran, so a
                // non-TypedArray receiver has thrown; a real receiver simply gets
                // `undefined` here rather than a wrong value.
                None => undefined(),
            }
        }
        TypedArrayProtoReceiver::Uint8Buffer(addr) => {
            dispatch_uint8_buffer_method(addr, method, args).unwrap_or_else(undefined)
        }
    }
}

// Every thunk takes a uniform `(closure, f64, f64, f64)` signature — the
// closure-dispatch path (`js_native_call_value`) transmutes the func_ptr to a
// per-arity signature using `max(registered_arity, supplied_args)`; a 3-arg
// signature safely covers all real TypedArray-method call shapes (the widest
// real methods — `copyWithin`/`fill` — take 3). Extra supplied args beyond the
// 3 we declare are dropped, which is fine: the brand check (the point of these
// thunks) runs before any argument is read, and no spec TypedArray method
// consumes more than 3 positional arguments. Each method slices off only the
// args it needs before delegating.

macro_rules! ta_thunk {
    ($name:ident, $method:literal, $argc:literal) => {
        pub(super) extern "C" fn $name(
            _c: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
            a: f64,
            b: f64,
            d: f64,
        ) -> f64 {
            let all = [a, b, d];
            #[cfg(feature = "native-host-objects")]
            if crate::gc::host_active() {
                if let Some(value) =
                    super::global_this::host_binary_intrinsics::dispatch_typed_method(
                        _c, this, $method, &all,
                    )
                {
                    return value;
                }
            }
            unsafe { brand_then_dispatch(this, $method, &all[..$argc]) }
        }
    };
}

ta_thunk!(ta_at_thunk, "at", 1);
ta_thunk!(ta_copy_within_thunk, "copyWithin", 3);
ta_thunk!(ta_entries_thunk, "entries", 0);
ta_thunk!(ta_every_thunk, "every", 2);
ta_thunk!(ta_fill_thunk, "fill", 3);
ta_thunk!(ta_filter_thunk, "filter", 2);
ta_thunk!(ta_find_thunk, "find", 2);
ta_thunk!(ta_find_index_thunk, "findIndex", 2);
ta_thunk!(ta_find_last_thunk, "findLast", 2);
ta_thunk!(ta_find_last_index_thunk, "findLastIndex", 2);
ta_thunk!(ta_for_each_thunk, "forEach", 2);
ta_thunk!(ta_includes_thunk, "includes", 2);
ta_thunk!(ta_index_of_thunk, "indexOf", 2);
ta_thunk!(ta_join_thunk, "join", 1);
ta_thunk!(ta_keys_thunk, "keys", 0);
ta_thunk!(ta_map_thunk, "map", 2);
ta_thunk!(ta_reverse_thunk, "reverse", 0);
ta_thunk!(ta_set_thunk, "set", 2);
ta_thunk!(ta_slice_thunk, "slice", 2);
ta_thunk!(ta_some_thunk, "some", 2);
ta_thunk!(ta_sort_thunk, "sort", 1);
ta_thunk!(ta_subarray_thunk, "subarray", 2);
ta_thunk!(ta_to_locale_string_thunk, "toLocaleString", 0);
ta_thunk!(ta_to_reversed_thunk, "toReversed", 0);
ta_thunk!(ta_to_sorted_thunk, "toSorted", 1);
ta_thunk!(ta_values_thunk, "values", 0);
ta_thunk!(ta_with_thunk, "with", 2);

pub(super) extern "C" fn ta_last_index_of_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    search_element: f64,
    rest: f64,
) -> f64 {
    unsafe {
        let args = first_arg_with_rest(search_element, rest);
        #[cfg(feature = "native-host-objects")]
        if crate::gc::host_active()
            && let Some(value) = super::global_this::host_binary_intrinsics::dispatch_typed_method(
                _c,
                this,
                "lastIndexOf",
                &args,
            )
        {
            return value;
        }
        brand_then_dispatch(this, "lastIndexOf", &args)
    }
}

pub(super) extern "C" fn ta_reduce_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    callback: f64,
    rest: f64,
) -> f64 {
    unsafe {
        let args = first_arg_with_rest(callback, rest);
        #[cfg(feature = "native-host-objects")]
        if crate::gc::host_active()
            && let Some(value) = super::global_this::host_binary_intrinsics::dispatch_typed_method(
                _c, this, "reduce", &args,
            )
        {
            return value;
        }
        brand_then_dispatch(this, "reduce", &args)
    }
}

pub(super) extern "C" fn ta_reduce_right_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    callback: f64,
    rest: f64,
) -> f64 {
    unsafe {
        let args = first_arg_with_rest(callback, rest);
        #[cfg(feature = "native-host-objects")]
        if crate::gc::host_active()
            && let Some(value) = super::global_this::host_binary_intrinsics::dispatch_typed_method(
                _c,
                this,
                "reduceRight",
                &args,
            )
        {
            return value;
        }
        brand_then_dispatch(this, "reduceRight", &args)
    }
}

/// Fallback thunk for any method name not given a dedicated thunk above.
/// Recovers the method name from the closure's recorded `.name`, brand-checks,
/// then dispatches. Never reached for the names in `TYPED_ARRAY_PROTO_METHODS`,
/// but keeps the install path total.
pub(super) extern "C" fn ta_generic_thunk(
    c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    a: f64,
    b: f64,
    d: f64,
) -> f64 {
    unsafe {
        let name_val = crate::closure::closure_get_dynamic_prop(c as usize, "name");
        let name_hdr = crate::builtins::js_string_coerce(name_val);
        let name =
            super::has_own_helpers::str_from_string_header(name_hdr).unwrap_or("TypedArray method");
        let all = [a, b, d];
        brand_then_dispatch(this, name, &all)
    }
}

// ---------------------------------------------------------------------------
// #6674: `Uint8Array.prototype` base64/hex conversion methods.
//
// `toBase64`/`toHex`/`setFromBase64`/`setFromHex` are Uint8Array-ONLY in the
// spec (they do not exist on `Int8Array.prototype` etc.), so they are installed
// as own methods on the Uint8Array per-kind prototype via
// `install_uint8array_base64_hex_proto_methods`, NOT on the shared
// `%TypedArray%.prototype` intrinsic (`TYPED_ARRAY_PROTO_METHODS`).
//
// Pre-fix these methods dispatched on CALL (`b.toBase64(…)` reaches
// `dispatch_buffer_method` because Uint8Array instances are Buffer-backed) but
// were not materialized as readable property VALUES on the prototype, so
// `typeof Uint8Array.prototype.toBase64` read `"undefined"` and feature
// detection (`Uint8Array.prototype.toBase64 ? native : fallback`, as jose /
// Auth.js do) took the fallback path. These thunks make the value read report a
// function and route a reflective `.call`/`.apply` through the same
// `dispatch_buffer_method` base64/hex arms the instance fast path already uses.
// ---------------------------------------------------------------------------

/// Throw `TypeError: Method Uint8Array.prototype.<m> called on incompatible
/// receiver` (Test262 brand checks assert only the error *type*; the wording is
/// informational). Never returns.
fn throw_not_uint8_array(method: &str) -> ! {
    let msg = format!("Method Uint8Array.prototype.{method} called on incompatible receiver");
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

/// Resolve the `this` receiver to a Uint8Array-backed buffer address.
/// The base64/hex methods only exist on Uint8Array, so a multi-byte typed-array
/// receiver (`Uint8Array.prototype.toBase64.call(new Int8Array())`) is rejected
/// with a `TypeError` just like Node's `ValidateUint8Array`.
#[inline]
unsafe fn uint8_receiver_or_throw(this: crate::closure::JsThis, method: &str) -> usize {
    match ta_receiver_or_throw(this, method) {
        TypedArrayProtoReceiver::Uint8Buffer(addr) => addr,
        TypedArrayProtoReceiver::TypedArray(ta)
            if crate::typedarray_hook_slots::lookup_typed_array_kind(ta as usize)
                == Some(crate::typedarray::KIND_UINT8) =>
        {
            ta as usize
        }
        TypedArrayProtoReceiver::TypedArray(_) => throw_not_uint8_array(method),
    }
}

/// The body of a base64/hex method, on the receiver and arguments rooted at
/// the entry: reading an option can run program code and collect.
unsafe fn uint8_codec_body(
    this: crate::closure::JsThis,
    method: &'static str,
    args: &[f64],
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let _receiver = scope.root_nanbox_f64(f64::from_bits(this.bits()));
    let _buffer = unsafe { scope.hold_buffer(args.as_ptr(), args.len()) };
    let args = scope.root_args(args);
    let addr = uint8_receiver_or_throw(this, method);
    crate::typedarray_hook_slots::uint8_codec()(addr, method, args, false)
        .unwrap_or_else(|| super::buffer_dispatch::throw_missing(method))
}

pub(super) extern "C" fn u8_to_base64_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    opts: f64,
    _b: f64,
    _d: f64,
) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return super::global_this::host_binary_intrinsics::dispatch_uint8_codec(
            this,
            "toBase64",
            &[opts],
        );
    }

    unsafe { uint8_codec_body(this, "toBase64", &[opts]) }
}

pub(super) extern "C" fn u8_to_hex_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _a: f64,
    _b: f64,
    _d: f64,
) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return super::global_this::host_binary_intrinsics::dispatch_uint8_codec(
            this,
            "toHex",
            &[],
        );
    }

    unsafe { uint8_codec_body(this, "toHex", &[]) }
}

pub(super) extern "C" fn u8_set_from_base64_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    str_arg: f64,
    opts: f64,
    _d: f64,
) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return super::global_this::host_binary_intrinsics::dispatch_uint8_codec(
            this,
            "setFromBase64",
            &[str_arg, opts],
        );
    }

    unsafe { uint8_codec_body(this, "setFromBase64", &[str_arg, opts]) }
}

pub(super) extern "C" fn u8_set_from_hex_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    str_arg: f64,
    _b: f64,
    _d: f64,
) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return super::global_this::host_binary_intrinsics::dispatch_uint8_codec(
            this,
            "setFromHex",
            &[str_arg],
        );
    }

    unsafe { uint8_codec_body(this, "setFromHex", &[str_arg]) }
}

/// Install the Uint8Array-only base64/hex methods as readable own methods on the
/// `Uint8Array.prototype` object (#6674). Each `(name, thunk, spec_length)` pair
/// gets the spec `.length` recorded by `install_proto_method`, then the ABI call
/// arity is widened to 3 (the uniform native thunk signature) so omitted trailing
/// arguments are padded with `undefined` instead of reading unset register slots
/// — the same convention `install_typed_array_proto_methods` uses.
/// The rows: an option is a [[Get]] (a getter runs) whose value is compared or
/// tested for truth, never converted; the text argument is a string or a
/// TypeError.
/// `fill`: the prototype is born on `UINT8_ARRAY_PROTOTYPE` (R-DECL-FILL), and
/// each method is filled into its declared slot (`ta_kind_pos`) instead.
pub(super) fn install_uint8array_base64_hex_proto_methods(
    proto_obj: *mut ObjectHeader,
    fill: Option<super::layout_desc::DeclFill>,
) {
    use super::global_this::install_proto_method as ipm;
    use crate::closure::FN_BUILTIN;
    use crate::fn_info;
    let methods: &[(&str, *const crate::closure::JsFunctionInfo, u32)] = &[
        (
            "toBase64",
            fn_info!(#[realm(Uint8Array.prototype.toBase64, effects = { reads(field(arg(0), alphabet)); reads(field(arg(0), omitPadding)); returns(prim(str)) }, spec = {length = 0}, emit = metadata(realm_uint8array_prototype_tobase64_metadata))] export crate::object::typed_array_proto_thunks::u8_to_base64_thunk, 3; with_declared(3), with_flags(FN_BUILTIN)),
            realm_uint8array_prototype_tobase64_metadata!(length),
        ),
        (
            "setFromBase64",
            fn_info!(#[realm(Uint8Array.prototype.setFromBase64, effects = { reads(field(arg(1), alphabet)); reads(field(arg(1), lastChunkHandling)); stores_bytes(this); stores(fresh); returns(fresh(Object.prototype, fields = {read: prim(num), written: prim(num)})) }, spec = {length = 1}, emit = metadata(realm_uint8array_prototype_setfrombase64_metadata))] export crate::object::typed_array_proto_thunks::u8_set_from_base64_thunk, 3; with_declared(3), with_flags(FN_BUILTIN)),
            realm_uint8array_prototype_setfrombase64_metadata!(length),
        ),
        (
            "toHex",
            fn_info!(#[realm(Uint8Array.prototype.toHex, effects = { returns(prim(str)) }, spec = {length = 0}, emit = metadata(realm_uint8array_prototype_tohex_metadata))] export crate::object::typed_array_proto_thunks::u8_to_hex_thunk, 3; with_declared(3), with_flags(FN_BUILTIN)),
            realm_uint8array_prototype_tohex_metadata!(length),
        ),
        (
            "setFromHex",
            fn_info!(#[realm(Uint8Array.prototype.setFromHex, effects = { stores_bytes(this); stores(fresh); returns(fresh(Object.prototype, fields = {read: prim(num), written: prim(num)})) }, spec = {length = 1}, emit = metadata(realm_uint8array_prototype_setfromhex_metadata))] export crate::object::typed_array_proto_thunks::u8_set_from_hex_thunk, 3; with_declared(3), with_flags(FN_BUILTIN)),
            realm_uint8array_prototype_setfromhex_metadata!(length),
        ),
    ];
    for (i, &(name, info, spec_length)) in methods.iter().enumerate() {
        match fill {
            Some(f) => {
                let pos =
                    crate::object::runtime_layouts::ta_kind_pos::FIRST_UINT8_METHOD + i as u32;
                super::decl_fill_members::method(f, pos, name, info, spec_length);
            }
            None => {
                ipm(proto_obj, name, info, spec_length);
            }
        }
    }
}

/// Exact immutable native records reuse the current branded bodies and rest ABI.
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_typed_array_methods()
-> [(&'static str, u32, &'static crate::closure::JsFunctionInfo); 30] {
    const FLAGS: u32 =
        crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT;
    [
        ("at", 1, unsafe {
            &*crate::fn_info!(ta_at_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("copyWithin", 2, unsafe {
            &*crate::fn_info!(ta_copy_within_thunk,3; with_declared(2),with_flags(FLAGS))
        }),
        ("entries", 0, unsafe {
            &*crate::fn_info!(ta_entries_thunk,3; with_declared(0),with_flags(FLAGS))
        }),
        ("every", 1, unsafe {
            &*crate::fn_info!(ta_every_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("fill", 1, unsafe {
            &*crate::fn_info!(ta_fill_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("filter", 1, unsafe {
            &*crate::fn_info!(ta_filter_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("find", 1, unsafe {
            &*crate::fn_info!(ta_find_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("findIndex", 1, unsafe {
            &*crate::fn_info!(ta_find_index_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("findLast", 1, unsafe {
            &*crate::fn_info!(ta_find_last_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("findLastIndex", 1, unsafe {
            &*crate::fn_info!(ta_find_last_index_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("forEach", 1, unsafe {
            &*crate::fn_info!(ta_for_each_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("includes", 1, unsafe {
            &*crate::fn_info!(ta_includes_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("indexOf", 1, unsafe {
            &*crate::fn_info!(ta_index_of_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("join", 1, unsafe {
            &*crate::fn_info!(ta_join_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("keys", 0, unsafe {
            &*crate::fn_info!(ta_keys_thunk,3; with_declared(0),with_flags(FLAGS))
        }),
        ("lastIndexOf", 1, unsafe {
            &*crate::fn_info!(ta_last_index_of_thunk,2; with_rest(1),with_flags(FLAGS))
        }),
        ("map", 1, unsafe {
            &*crate::fn_info!(ta_map_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("reduce", 1, unsafe {
            &*crate::fn_info!(ta_reduce_thunk,2; with_rest(1),with_flags(FLAGS))
        }),
        ("reduceRight", 1, unsafe {
            &*crate::fn_info!(ta_reduce_right_thunk,2; with_rest(1),with_flags(FLAGS))
        }),
        ("reverse", 0, unsafe {
            &*crate::fn_info!(ta_reverse_thunk,3; with_declared(0),with_flags(FLAGS))
        }),
        ("set", 1, unsafe {
            &*crate::fn_info!(ta_set_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("slice", 2, unsafe {
            &*crate::fn_info!(ta_slice_thunk,3; with_declared(2),with_flags(FLAGS))
        }),
        ("some", 1, unsafe {
            &*crate::fn_info!(ta_some_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("sort", 1, unsafe {
            &*crate::fn_info!(ta_sort_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("subarray", 2, unsafe {
            &*crate::fn_info!(ta_subarray_thunk,3; with_declared(2),with_flags(FLAGS))
        }),
        ("toLocaleString", 0, unsafe {
            &*crate::fn_info!(ta_to_locale_string_thunk,3; with_declared(0),with_flags(FLAGS))
        }),
        ("toReversed", 0, unsafe {
            &*crate::fn_info!(ta_to_reversed_thunk,3; with_declared(0),with_flags(FLAGS))
        }),
        ("toSorted", 1, unsafe {
            &*crate::fn_info!(ta_to_sorted_thunk,3; with_declared(1),with_flags(FLAGS))
        }),
        ("values", 0, unsafe {
            &*crate::fn_info!(ta_values_thunk,3; with_declared(0),with_flags(FLAGS))
        }),
        ("with", 2, unsafe {
            &*crate::fn_info!(ta_with_thunk,3; with_declared(2),with_flags(FLAGS))
        }),
    ]
}
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_uint8_codec_methods()
-> [(&'static str, u32, &'static crate::closure::JsFunctionInfo); 4] {
    const FLAGS: u32 =
        crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT;
    [
        ("toBase64", 0, unsafe {
            &*crate::fn_info!(u8_to_base64_thunk,3;with_declared(0),with_flags(FLAGS))
        }),
        ("toHex", 0, unsafe {
            &*crate::fn_info!(u8_to_hex_thunk,3;with_declared(0),with_flags(FLAGS))
        }),
        ("setFromBase64", 1, unsafe {
            &*crate::fn_info!(u8_set_from_base64_thunk,3;with_declared(1),with_flags(FLAGS))
        }),
        ("setFromHex", 1, unsafe {
            &*crate::fn_info!(u8_set_from_hex_thunk,3;with_declared(1),with_flags(FLAGS))
        }),
    ]
}

#[cfg(test)]
mod decl_fill_position_tests {
    use super::TYPED_ARRAY_PROTO_METHODS;
    use crate::object::runtime_layouts::{
        TYPED_ARRAY_PROTOTYPE as L, atom_hash, ta_proto_pos as p,
    };

    /// The fill writes method `i` at `FIRST_METHOD + i` and the last three
    /// keys at their named positions: each must be the declared key there,
    /// or a fill lands in another key's slot.
    #[test]
    fn typed_array_fill_positions_name_their_layout_keys() {
        let atoms = L::ATOMS;
        for (i, &(name, _)) in TYPED_ARRAY_PROTO_METHODS.iter().enumerate() {
            let pos = p::FIRST_METHOD as usize + i;
            assert_eq!(
                atoms[pos].1,
                atom_hash(name.as_bytes()),
                "%TypedArray%.prototype position {pos} ({name})"
            );
        }
        assert_eq!(
            p::FIRST_METHOD as usize + TYPED_ARRAY_PROTO_METHODS.len(),
            p::TO_STRING as usize
        );
        assert_eq!(atoms[p::VALUES as usize].1, atom_hash(b"values"));
        assert_eq!(atoms[p::TO_STRING as usize].1, atom_hash(b"toString"));
        assert_eq!(atoms.len(), p::ITERATOR as usize + 1);
    }
}
